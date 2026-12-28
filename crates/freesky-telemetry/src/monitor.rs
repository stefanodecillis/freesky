//! What FreeSky costs the computer, by what it is doing.

use std::{collections::BTreeMap, time::Duration};

use freesky_api::{
    SessionState,
    telemetry::{ActionKind, Held},
};
use tokio::time::Instant;

use crate::system::{Own, Process, Related};

/// Idle time is judged by at least this much of it.
const JUDGED_BY: Duration = Duration::from_secs(45);
/// Of one processor. Idle, FreeSky needs next to nothing, so this is far above it and far below a loop.
const BUSY: f64 = 0.05;
/// One look can fall into the moment in which something is still being put away.
const LOOKS: u32 = 2;

/// What FreeSky is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub(crate) enum Phase {
    /// The bar is closed.
    #[default]
    Idle,
    /// The bar is open, the microphone is off.
    Open,
    Listening,
    Working,
    /// The user has the computer, or has pressed Pause.
    Paused,
    /// A step waits for a yes.
    Asking,
}

impl Phase {
    pub fn of(state: SessionState, microphone: bool) -> Self {
        match state {
            SessionState::Idle => Self::Idle,
            SessionState::Listening if microphone => Self::Listening,
            SessionState::Listening => Self::Open,
            SessionState::Executing => Self::Working,
            SessionState::HumanControl => Self::Paused,
            SessionState::AwaitingConfirmation => Self::Asking,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Open => "open",
            Self::Listening => "listening",
            Self::Working => "working",
            Self::Paused => "paused",
            Self::Asking => "asking",
        }
    }
}

/// In one phase, since FreeSky has started.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Spent {
    pub time: Duration,
    /// In which FreeSky's own use is known.
    pub watched: Duration,
    pub cpu: Duration,
    pub wakeups: u64,
    pub energy: f64,
    /// In which something was recorded.
    pub screen: Duration,
    pub microphone: Duration,
    /// In which the use of the others is known.
    pub related_watched: Duration,
    pub related: BTreeMap<Related, Duration>,
}

fn share(used: Duration, of: Duration) -> Option<f64> {
    (!of.is_zero()).then(|| used.as_secs_f64() / of.as_secs_f64())
}

impl Spent {
    /// Of one processor.
    pub fn cpu_share(&self) -> Option<f64> {
        share(self.cpu, self.watched)
    }

    pub fn related_share(&self, who: Related) -> Option<f64> {
        share(*self.related.get(&who)?, self.related_watched)
    }

    /// What has come since.
    pub fn since(&self, before: &Self) -> Self {
        let related = |(who, cpu): (&Related, &Duration)| {
            (*who, cpu.saturating_sub(before.related.get(who).copied().unwrap_or_default()))
        };
        Self {
            time: self.time - before.time,
            watched: self.watched - before.watched,
            cpu: self.cpu.saturating_sub(before.cpu),
            wakeups: self.wakeups.saturating_sub(before.wakeups),
            energy: (self.energy - before.energy).max(0.0),
            screen: self.screen - before.screen,
            microphone: self.microphone - before.microphone,
            related_watched: self.related_watched - before.related_watched,
            related: self.related.iter().map(related).collect(),
        }
    }
}

/// Something is wrong while FreeSky has nothing to do.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Alarm {
    pub about: About,
    /// Shares of one processor.
    pub own: Option<f64>,
    pub related: BTreeMap<Related, f64>,
    /// What FreeSky last did on the desktop, and how long ago.
    pub last_input: Option<(ActionKind, Duration)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum About {
    /// It takes processor time for nothing.
    Busy,
    /// It holds something that it should have let go of.
    Holds(Held),
}

impl About {
    pub fn name(self) -> &'static str {
        match self {
            Self::Busy => "busy_while_idle",
            Self::Holds(_) => "held_while_idle",
        }
    }
}

struct Reading {
    at: Instant,
    own: Own,
}

struct RelatedReading {
    at: Instant,
    phase: Phase,
    all: Vec<Process>,
}

/// Keeps the accounts. It is told what the system says, and does not ask itself.
#[derive(Default)]
pub(crate) struct Monitor {
    state: SessionState,
    screen: bool,
    microphone: bool,
    since: Option<Instant>,
    last: Option<Reading>,
    last_related: Option<RelatedReading>,
    spent: BTreeMap<Phase, Spent>,
    pub memory: u64,
    pub memory_peak: u64,
    pub related_memory: BTreeMap<Related, u64>,
    /// How often in a row it was so.
    looks: BTreeMap<About, u32>,
}

impl Monitor {
    pub fn phase(&self) -> Phase {
        Phase::of(self.state, self.microphone)
    }

    pub fn state(&self) -> SessionState {
        self.state
    }

    pub fn microphone(&self) -> bool {
        self.microphone
    }

    pub fn spent(&self) -> &BTreeMap<Phase, Spent> {
        &self.spent
    }

    /// Whether the use of the others is known since the last change, or for so long that it is worth asking.
    pub fn wants_related(&self, now: Instant, spacing: Duration) -> bool {
        self.last_related.as_ref().is_none_or(|last| now.saturating_duration_since(last.at) >= spacing)
    }

    /// Before anything changes, and now and then. What was used since the last time belongs to the phase
    /// that has lasted until now.
    pub fn read(&mut self, now: Instant, own: Option<Own>, related: Option<Vec<Process>>) {
        let phase = self.phase();
        let spent = self.spent.entry(phase).or_default();
        let time = self.since.replace(now).map_or(Duration::ZERO, |since| now.saturating_duration_since(since));
        spent.time += time;
        spent.screen += if self.screen { time } else { Duration::ZERO };
        spent.microphone += if self.microphone { time } else { Duration::ZERO };
        if let Some(own) = own {
            if let Some(Reading { at, own: before }) = self.last.replace(Reading { at: now, own }) {
                spent.watched += now.saturating_duration_since(at);
                spent.cpu += own.cpu.saturating_sub(before.cpu);
                spent.wakeups += own.wakeups.saturating_sub(before.wakeups);
                spent.energy += (own.energy.unwrap_or(0.0) - before.energy.unwrap_or(0.0)).max(0.0);
            }
            self.memory = own.memory;
            self.memory_peak = self.memory_peak.max(own.memory);
        }
        if let Some(all) = related {
            self.related_memory.clear();
            for process in &all {
                *self.related_memory.entry(process.is).or_default() += process.memory;
            }
            let before = self.last_related.replace(RelatedReading { at: now, phase, all });
            // Something else was going on in between, so nobody can say to what it belongs.
            if let Some(before) = before.filter(|before| before.phase == phase) {
                spent.related_watched += now.saturating_duration_since(before.at);
                for process in &self.last_related.as_ref().expect("it was just set").all {
                    let earlier = before.all.iter().find(|earlier| earlier.id == process.id);
                    let used = earlier.map_or(Duration::ZERO, |earlier| process.cpu.saturating_sub(earlier.cpu));
                    *spent.related.entry(process.is).or_default() += used;
                }
            }
        }
    }

    /// Nobody was looking for a while. What was used in it belongs to nothing that is known here.
    pub fn lose_track(&mut self) {
        (self.last, self.last_related) = (None, None);
    }

    /// After [`Self::read`].
    pub fn change(&mut self, state: Option<SessionState>, capturing: Option<(bool, bool)>) {
        let before = self.phase();
        self.state = state.unwrap_or(self.state);
        (self.screen, self.microphone) = capturing.unwrap_or((self.screen, self.microphone));
        if self.phase() != before {
            self.looks.clear();
            if let Some(last) = &mut self.last_related {
                // It counts for what follows only if it is of this very moment.
                let fresh = self.last.as_ref().is_some_and(|own| own.at == last.at);
                if fresh {
                    last.phase = Phase::of(self.state, self.microphone);
                } else {
                    self.last_related = None;
                }
            }
        }
    }

    /// `before`: the account of idling at the last look. `held`: what the system says FreeSky holds.
    pub fn judge(&mut self, before: &Spent, held: &[Held], last_input: Option<(ActionKind, Duration)>) -> Vec<Alarm> {
        if self.phase() != Phase::Idle {
            return vec![];
        }
        let spent = self.spent.get(&Phase::Idle).cloned().unwrap_or_default().since(before);
        if spent.time < JUDGED_BY {
            return vec![];
        }
        let own = spent.cpu_share();
        let mut wrong: Vec<About> = held.iter().map(|held| About::Holds(*held)).collect();
        wrong.extend(self.screen.then_some(About::Holds(Held::Screen)));
        wrong.extend(self.microphone.then_some(About::Holds(Held::Microphone)));
        wrong.extend(own.is_some_and(|own| own > BUSY).then_some(About::Busy));
        wrong.sort();
        wrong.dedup();
        self.looks.retain(|about, _| wrong.contains(about));
        let related: BTreeMap<_, _> =
            Related::ALL.into_iter().filter_map(|who| Some((who, spent.related_share(who)?))).collect();
        wrong.retain(|about| {
            let looks = self.looks.entry(*about).or_default();
            *looks += 1;
            *looks >= LOOKS
        });
        wrong.into_iter().map(|about| Alarm { about, own, related: related.clone(), last_input }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    struct Computer {
        monitor: Monitor,
        now: Instant,
        own: Own,
        server: Duration,
    }

    impl Computer {
        fn new() -> Self {
            let mut new =
                Self { monitor: Monitor::default(), now: Instant::now(), own: Own::default(), server: Duration::ZERO };
            new.read();
            new
        }

        fn read(&mut self) {
            let server = Process { id: 1, is: Related::WindowServer, cpu: self.server, memory: 7 };
            self.monitor.read(self.now, Some(self.own), Some(vec![server]));
        }

        /// Shares of one processor.
        fn goes_on(&mut self, time: Duration, own: f64, server: f64) {
            self.now += time;
            self.own.cpu += time.mul_f64(own);
            self.own.wakeups += time.as_secs();
            self.server += time.mul_f64(server);
            self.read();
        }

        fn is(&self, phase: Phase) -> &Spent {
            &self.monitor.spent()[&phase]
        }

        /// A look after a minute like this.
        fn look(&mut self, own: f64, server: f64, held: &[Held], last: Option<(ActionKind, Duration)>) -> Vec<Alarm> {
            let before = self.monitor.spent().get(&Phase::Idle).cloned().unwrap_or_default();
            self.goes_on(MINUTE, own, server);
            self.monitor.judge(&before, held, last)
        }
    }

    #[test]
    fn each_phase_pays_for_itself() {
        let mut computer = Computer::new();
        computer.goes_on(MINUTE, 0.01, 0.10);
        computer.monitor.change(Some(SessionState::Listening), None);
        computer.goes_on(MINUTE, 0.02, 0.10);
        computer.monitor.change(None, Some((false, true)));
        computer.goes_on(MINUTE, 0.10, 0.20);
        computer.monitor.change(Some(SessionState::Executing), Some((true, true)));
        computer.goes_on(MINUTE, 0.50, 0.60);
        let share = |phase| (computer.is(phase).cpu_share().unwrap() * 100.0).round();
        assert_eq!([Phase::Idle, Phase::Open, Phase::Listening, Phase::Working].map(share), [1.0, 2.0, 10.0, 50.0]);
        let server = computer.is(Phase::Working).related_share(Related::WindowServer).unwrap();
        assert!((server - 0.6).abs() < 0.001, "{server}");
        assert_eq!(computer.is(Phase::Listening).screen, Duration::ZERO);
        assert_eq!(computer.is(Phase::Working).screen, MINUTE);
        assert_eq!(computer.monitor.related_memory[&Related::WindowServer], 7);
    }

    #[test]
    fn what_the_others_used_across_a_change_is_nobodys() {
        let mut computer = Computer::new();
        computer.now += MINUTE;
        computer.server += MINUTE;
        // FreeSky's own numbers are cheap and always asked for, those of the others are not.
        computer.monitor.read(computer.now, Some(computer.own), None);
        computer.monitor.change(Some(SessionState::Executing), None);
        computer.goes_on(MINUTE, 0.0, 0.5);
        assert_eq!(computer.is(Phase::Idle).related_share(Related::WindowServer), None);
        assert_eq!(computer.is(Phase::Working).related_share(Related::WindowServer), None);
    }

    /// 28 December 2026: one drag, then half a processor for nothing until FreeSky was quit three hours later.
    #[test]
    fn a_loop_after_a_drag_is_noticed_with_what_it_does_to_the_window_server() {
        let mut computer = Computer::new();
        let last = Some((ActionKind::Drag, Duration::from_secs(180)));
        assert_eq!(computer.look(0.52, 0.76, &[], last), [], "One look is not enough");
        let alarms = computer.look(0.52, 0.76, &[], last);
        let [alarm] = &alarms[..] else { panic!("{alarms:?}") };
        assert_eq!((alarm.about, alarm.last_input), (About::Busy, last));
        assert!((alarm.own.unwrap() - 0.52).abs() < 0.001);
        assert!((alarm.related[&Related::WindowServer] - 0.76).abs() < 0.001);
        assert_eq!(computer.look(0.01, 0.34, &[], last), [], "It is over");
        assert_eq!(computer.look(0.52, 0.76, &[], last), [], "And counts from the beginning");
    }

    /// 26 December 2026: voice processing stayed on, and every other application stayed quiet.
    #[test]
    fn what_is_still_held_is_noticed_although_it_costs_nothing() {
        let mut computer = Computer::new();
        assert_eq!(computer.look(0.0, 0.1, &[Held::VoiceProcessing], None), []);
        let alarms = computer.look(0.0, 0.1, &[Held::VoiceProcessing], None);
        assert_eq!(alarms.iter().map(|alarm| alarm.about).collect::<Vec<_>>(), [About::Holds(Held::VoiceProcessing)]);
    }

    #[test]
    fn work_is_no_reason_for_an_alarm() {
        let mut computer = Computer::new();
        computer.monitor.change(Some(SessionState::Executing), Some((true, true)));
        assert_eq!(computer.look(0.9, 0.9, &[Held::VoiceProcessing], None), []);
        assert_eq!(computer.look(0.9, 0.9, &[Held::VoiceProcessing], None), []);
    }
}
