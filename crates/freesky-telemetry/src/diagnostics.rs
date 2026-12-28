//! What the user sees of the measurements on a page of the settings: the last hour, and what was measured
//! since FreeSky was started. Nothing of it is written down or sent.

use std::{
    collections::{BTreeMap, VecDeque},
    time::Duration,
};

use freesky_api::telemetry::{
    ActionKind, Diagnostics, Fault, Held, Incident, IncidentKind, Minute, Part, ProcessUse, Timed, Timing, Who,
};
use tokio::time::Instant;

use crate::{
    monitor::About,
    system::{Own, Process, Related},
    tally::{Span, Task},
};

const HOUR: usize = 60;
const MOST_INCIDENTS: usize = 20;

fn who(is: Related) -> Who {
    match is {
        Related::WindowServer => Who::WindowServer,
        Related::AudioServer => Who::AudioServer,
        Related::ScreenCapture => Who::ScreenCapture,
        Related::Accessibility => Who::Accessibility,
    }
}

/// Processor time, and the time in which it was used.
#[derive(Debug, Clone, Copy, Default)]
struct Used {
    cpu: Duration,
    of: Duration,
}

/// Counts for each process, whatever FreeSky is doing.
#[derive(Default)]
struct Meter {
    last_own: Option<(Instant, Own)>,
    last_related: Option<(Instant, Vec<Process>)>,
    used: BTreeMap<Who, Used>,
}

impl Meter {
    fn read(&mut self, now: Instant, own: Option<Own>, related: Option<&[Process]>) {
        if let Some(own) = own
            && let Some((at, before)) = self.last_own.replace((now, own))
        {
            self.add(Who::FreeSky, own.cpu.saturating_sub(before.cpu), now - at);
        }
        if let Some(all) = related
            && let Some((at, before)) = self.last_related.replace((now, all.to_vec()))
        {
            let mut sums: BTreeMap<Who, Duration> = BTreeMap::new();
            for process in all {
                let earlier = before.iter().find(|earlier| earlier.id == process.id);
                let used = earlier.map_or(Duration::ZERO, |earlier| process.cpu.saturating_sub(earlier.cpu));
                *sums.entry(who(process.is)).or_default() += used;
            }
            sums.into_iter().for_each(|(who, cpu)| self.add(who, cpu, now - at));
        }
    }

    fn add(&mut self, who: Who, cpu: Duration, of: Duration) {
        let used = self.used.entry(who).or_default();
        used.cpu += cpu;
        used.of += of;
    }
}

/// Shares since the last time it was asked.
#[derive(Default)]
struct Since(BTreeMap<Who, Used>);

impl Since {
    fn shares(&mut self, meter: &Meter) -> BTreeMap<Who, f32> {
        let mut shares = BTreeMap::new();
        for (who, now) in &meter.used {
            let before = self.0.get(who).copied().unwrap_or_default();
            let of = now.of.saturating_sub(before.of);
            if !of.is_zero() {
                let share = now.cpu.saturating_sub(before.cpu).as_secs_f64() / of.as_secs_f64();
                shares.insert(*who, share as f32);
                self.0.insert(*who, *now);
            }
        }
        shares
    }
}

#[derive(Default)]
struct Times {
    count: u32,
    failed: u32,
    sum: Duration,
    longest: Duration,
}

#[derive(Clone, Copy, PartialEq)]
struct What {
    kind: IncidentKind,
    held: Option<Held>,
    fault: Option<(Part, Fault)>,
}

struct Happened {
    what: What,
    last_action: Option<ActionKind>,
    count: u32,
    at: Instant,
}

#[derive(Default)]
pub(crate) struct History {
    meter: Meter,
    minute: Since,
    look: Since,
    /// What the last look has shown, for whoever was not read again since.
    now: BTreeMap<Who, f32>,
    minutes: VecDeque<BTreeMap<Who, f32>>,
    memory: BTreeMap<Who, u64>,
    times: BTreeMap<Timed, Times>,
    /// The latest at the end.
    incidents: Vec<Happened>,
}

impl History {
    pub fn read(&mut self, now: Instant, own: Option<Own>, related: Option<&[Process]>) {
        self.meter.read(now, own, related);
        if let Some(own) = own {
            self.memory.insert(Who::FreeSky, own.memory);
        }
        if let Some(all) = related {
            self.memory.retain(|who, _| *who == Who::FreeSky);
            all.iter().for_each(|process| *self.memory.entry(who(process.is)).or_default() += process.memory);
        }
    }

    /// Nobody was looking for a while, so nobody knows what the time since the last reading was like.
    pub fn lose_track(&mut self) {
        (self.meter.last_own, self.meter.last_related) = (None, None);
    }

    /// Once a minute.
    pub fn end_minute(&mut self) {
        self.minutes.push_back(self.minute.shares(&self.meter));
        if self.minutes.len() > HOUR {
            self.minutes.pop_front();
        }
    }

    pub fn took(&mut self, what: Timed, time: Duration, failed: bool) {
        let times = self.times.entry(what).or_default();
        times.count += 1;
        times.failed += u32::from(failed);
        times.sum += time;
        times.longest = times.longest.max(time);
    }

    pub fn finished(&mut self, task: &Task) {
        let failed = task.end == freesky_api::telemetry::TaskEnd::Failed;
        self.took(Timed::Task, task.took, failed);
        for span in task.spans.iter().flat_map(|span| std::iter::once(span).chain(&span.within)) {
            let what = match span.name {
                "look" => Timed::Look,
                "model" => Timed::Model,
                "action" => Timed::Action,
                _ => continue,
            };
            self.took(what, long(span), span.failed);
        }
    }

    pub fn alarm(&mut self, about: About, last_action: Option<ActionKind>) {
        let what = match about {
            About::Busy => What { kind: IncidentKind::BusyWhileIdle, held: None, fault: None },
            About::Holds(held) => What { kind: IncidentKind::HeldWhileIdle, held: Some(held), fault: None },
        };
        self.happened(what, last_action);
    }

    pub fn fault(&mut self, part: Part, fault: Fault) {
        self.happened(What { kind: IncidentKind::Fault, held: None, fault: Some((part, fault)) }, None);
    }

    fn happened(&mut self, what: What, last_action: Option<ActionKind>) {
        let known = self.incidents.iter().position(|known| known.what == what);
        let count = 1 + known.map_or(0, |known| self.incidents.remove(known).count);
        self.incidents.push(Happened { what, last_action, count, at: Instant::now() });
        if self.incidents.len() > MOST_INCIDENTS {
            self.incidents.remove(0);
        }
    }

    pub fn report(&mut self) -> Diagnostics {
        self.now.extend(self.look.shares(&self.meter));
        let hour = |who: Who| self.minutes.iter().filter_map(move |minute| minute.get(&who).copied());
        let process = |who: &Who| {
            let count = hour(*who).count();
            Some(ProcessUse {
                who: *who,
                now: self.now.get(who).copied(),
                average: (count > 0).then(|| hour(*who).sum::<f32>() / count as f32),
                peak: hour(*who).reduce(f32::max),
                memory: *self.memory.get(who)?,
            })
        };
        let minute = |minute: &BTreeMap<Who, f32>| Minute {
            freesky: minute.get(&Who::FreeSky).copied(),
            window_server: minute.get(&Who::WindowServer).copied(),
        };
        let ms = |time: Duration| time.as_millis().min(u32::MAX.into()) as u32;
        let timing = |(what, times): (&Timed, &Times)| Timing {
            what: *what,
            count: times.count,
            failed: times.failed,
            average_ms: ms(times.sum / times.count),
            longest_ms: ms(times.longest),
        };
        let incident = |happened: &Happened| {
            let What { kind, held, fault } = happened.what;
            Incident {
                kind,
                held,
                part: fault.map(|(part, _)| part),
                fault: fault.map(|(_, fault)| fault),
                last_action: happened.last_action,
                count: happened.count,
                minutes_ago: (happened.at.elapsed().as_secs() / 60) as u32,
            }
        };
        Diagnostics {
            processes: Who::ALL.iter().filter_map(process).collect(),
            minutes: self.minutes.iter().map(minute).collect(),
            timings: self.times.iter().map(timing).collect(),
            incidents: self.incidents.iter().rev().map(incident).collect(),
        }
    }
}

fn long(span: &Span) -> Duration {
    span.ended.duration_since(span.begun).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_hour_is_all_that_is_kept() {
        let (mut history, begun) = (History::default(), Instant::now());
        for minute in 0..100u32 {
            let cpu = Duration::from_secs((0..minute).map(u64::from).sum());
            let own = Own { cpu, memory: 1, ..Own::default() };
            history.read(begun + Duration::from_secs(60) * minute, Some(own), None);
            history.end_minute();
        }
        let report = history.report();
        assert_eq!(report.minutes.len(), 60);
        // In the last minute it has used 98 seconds.
        assert_eq!(report.minutes[59].freesky.map(|share| (share * 60.0).round()), Some(98.0));
        assert_eq!(report.processes[0].peak, report.minutes[59].freesky);
    }

    #[test]
    fn what_goes_wrong_again_and_again_is_one_line() {
        let mut history = History::default();
        for _ in 0..50 {
            history.fault(Part::Agent, Fault::Network);
        }
        history.alarm(About::Busy, Some(ActionKind::Drag));
        history.fault(Part::Speech, Fault::Network);
        let incidents = history.report().incidents;
        let seen: Vec<_> = incidents.iter().map(|incident| (incident.kind, incident.part, incident.count)).collect();
        assert_eq!(
            seen,
            [
                (IncidentKind::Fault, Some(Part::Speech), 1),
                (IncidentKind::BusyWhileIdle, None, 1),
                (IncidentKind::Fault, Some(Part::Agent), 50),
            ]
        );
        assert_eq!(incidents[1].last_action, Some(ActionKind::Drag));
    }
}
