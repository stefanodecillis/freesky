//! Adds single measurements up to tasks.

use std::{
    collections::BTreeMap,
    time::{Duration, SystemTime},
};

use freesky_api::{
    config::ModelSpeed,
    model::Usage,
    telemetry::{ActionEnd, ActionKind, Fault, Measure, Model, Part, Step, TaskEnd, Trigger},
};
use tokio::time::Instant;

use crate::value::{Attributes, Value};

/// A task that ended without anything, and then the user speaks again within this time: that may have been a
/// request that was not taken for one.
const TRIES_AGAIN: Duration = Duration::from_secs(30);
/// Of one task. A long one has thousands of steps, and nobody reads them all.
const MOST_SPANS: usize = 2000;

/// One moment on two clocks: one that never jumps, and the one on the wall.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Moment {
    pub at: Instant,
    pub wall: SystemTime,
}

impl Moment {
    pub fn now() -> Self {
        Self { at: Instant::now(), wall: SystemTime::now() }
    }

    /// Also while the computer slept, when the one clock stands still, and if somebody has set the other one back.
    pub fn is_over(self, time: Duration) -> bool {
        self.at.elapsed() >= time || self.wall.elapsed().is_err() || self.wall.elapsed().is_ok_and(|gone| gone >= time)
    }

    pub fn before(self, time: Duration) -> SystemTime {
        self.wall.checked_sub(time).unwrap_or(self.wall)
    }
}

/// Some time in which FreeSky did one thing.
#[derive(Debug, Clone)]
pub(crate) struct Span {
    pub name: &'static str,
    pub begun: SystemTime,
    pub ended: SystemTime,
    pub failed: bool,
    pub attributes: Attributes,
    /// Parts of it.
    pub within: Vec<Span>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Mean {
    sum: Duration,
    count: u32,
}

impl Mean {
    pub fn add(&mut self, time: Duration) {
        self.sum += time;
        self.count += 1;
    }

    /// Milliseconds.
    pub fn ms(&self) -> Option<u64> {
        (self.count > 0).then(|| (self.sum / self.count).as_millis() as u64)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Task {
    pub by: Trigger,
    /// With its name only if the service has answered under it.
    pub model: Model,
    pub speed: ModelSpeed,
    pub end: TaskEnd,
    /// Why it has failed, if it has. `None` also if it did not get as far as asking a model.
    pub fault: Option<Fault>,
    pub begun: Moment,
    pub took: Duration,
    /// It follows closely on one that ended without anything.
    pub tried_again: bool,
    pub steps: u32,
    /// Steps that had to be repeated because the provider or the connection failed.
    pub retries: u32,
    pub steered: u32,
    pub approvals: u32,
    pub remembered: u32,
    pub inside: bool,
    pub usage: Usage,
    pub actions: BTreeMap<(ActionKind, ActionEnd), u32>,
    /// From the beginning of the task.
    pub first_action: Option<Duration>,
    pub looks: Mean,
    pub first_answers: Mean,
    pub answers: Mean,
    /// Without [`Self::waits`], which are as long as the model wants them to be.
    pub acting: Mean,
    pub waits: Mean,
    pub spans: Vec<Span>,
}

impl Task {
    fn new(by: Trigger, model: Model, speed: ModelSpeed, begun: Moment, tried_again: bool, inside: bool) -> Self {
        Self {
            by,
            model,
            speed,
            end: TaskEnd::Done,
            fault: None,
            begun,
            took: Duration::ZERO,
            tried_again,
            steps: 0,
            retries: 0,
            steered: 0,
            approvals: 0,
            remembered: 0,
            inside,
            usage: Usage::default(),
            actions: BTreeMap::new(),
            first_action: None,
            looks: Mean::default(),
            first_answers: Mean::default(),
            answers: Mean::default(),
            acting: Mean::default(),
            waits: Mean::default(),
            spans: vec![],
        }
    }

    pub fn acted(&self, wanted: impl Fn(ActionKind, ActionEnd) -> bool) -> u64 {
        self.actions.iter().filter(|((kind, end), _)| wanted(*kind, *end)).map(|(_, count)| u64::from(*count)).sum()
    }

    fn keep(&mut self, span: Span) {
        if self.spans.len() < MOST_SPANS {
            self.spans.push(span);
        }
    }

    fn step(&mut self, step: Step, now: Moment) {
        let Step { look, first, answer, cut_short, whole, usage, fault } = step;
        self.usage.input_tokens += usage.input_tokens;
        self.usage.cached_input_tokens += usage.cached_input_tokens;
        self.usage.output_tokens += usage.output_tokens;
        if fault.is_some() {
            self.retries += 1;
        } else {
            self.steps += 1;
            self.looks.add(look);
            // Whatever went wrong before has been overcome.
            self.fault = None;
            if !cut_short {
                self.answers.add(answer);
            }
            first.into_iter().for_each(|first| self.first_answers.add(first));
        }
        let asked = now.before(whole);
        let begun = now.before(whole + look);
        let part = |name, begun, ended, failed| Span { name, begun, ended, failed, attributes: vec![], within: vec![] };
        let mut attributes = vec![
            ("freesky.tokens.input", Value::Count(usage.input_tokens)),
            ("freesky.tokens.cached_input", Value::Count(usage.cached_input_tokens)),
            ("freesky.tokens.output", Value::Count(usage.output_tokens)),
        ];
        attributes.extend(first.map(|first| ("freesky.first_answer_ms", Value::Count(first.as_millis() as u64))));
        attributes.extend(fault.map(|fault| ("error.type", Value::Word(fault.name()))));
        self.keep(Span {
            name: "step",
            begun,
            ended: now.wall,
            failed: fault.is_some(),
            attributes,
            within: vec![
                part("look", begun, asked, false),
                part("model", asked, now.before(whole.saturating_sub(answer)), fault.is_some()),
            ],
        });
    }
}

#[derive(Default)]
pub(crate) struct Tally {
    task: Option<Task>,
    /// Actions that have begun.
    acting: BTreeMap<u64, (ActionKind, Moment)>,
    inside: bool,
    ignored_at: Option<Instant>,
    /// What FreeSky last did on the desktop.
    pub last_input: Option<(ActionKind, Instant)>,
}

impl Tally {
    /// Gives back a task that has ended.
    pub fn add(&mut self, measure: Measure, now: Moment) -> Option<Task> {
        if let Measure::Inside(inside) = measure {
            self.inside = inside;
        }
        if let Measure::ActionBegan { id, kind } = measure {
            self.acting.insert(id, (kind, now));
            if kind.is_input() {
                self.last_input = Some((kind, now.at));
            }
        }
        if let Measure::TaskBegan { by, model, speed } = measure {
            let tried_again = self.ignored_at.take().is_some_and(|at| now.at - at < TRIES_AGAIN);
            self.acting.clear();
            self.task = Some(Task::new(by, model, speed, now, tried_again, self.inside));
            return None;
        }
        let task = self.task.as_mut()?;
        match measure {
            Measure::TaskSteered => task.steered += 1,
            Measure::Inside(inside) => task.inside |= inside,
            Measure::Remembered => task.remembered += 1,
            Measure::Approval(_) => task.approvals += 1,
            Measure::Step(step) => task.step(step, now),
            // The microphone may fail while a task goes on.
            Measure::Fault { part: Part::Agent | Part::Screen, fault } => task.fault = Some(fault),
            Measure::ActionBegan { kind, .. } if kind.is_input() => {
                task.first_action.get_or_insert(now.at - task.begun.at);
            }
            Measure::ActionEnded { id, end } => {
                let (kind, begun) = self.acting.remove(&id)?;
                *task.actions.entry((kind, end)).or_default() += 1;
                let times = if kind == ActionKind::Wait { &mut task.waits } else { &mut task.acting };
                times.add(now.at - begun.at);
                task.keep(Span {
                    name: "action",
                    begun: begun.wall,
                    ended: now.wall,
                    failed: end == ActionEnd::Failed,
                    attributes: vec![
                        ("freesky.action", Value::Word(kind.name())),
                        ("freesky.outcome", Value::Word(end.name())),
                    ],
                    within: vec![],
                });
            }
            Measure::TaskEnded(end) => {
                let mut task = self.task.take()?;
                self.acting.clear();
                let nothing = task.actions.is_empty() && task.remembered == 0 && !task.inside;
                task.end = if end == TaskEnd::Done && nothing { TaskEnd::Ignored } else { end };
                task.took = now.at - task.begun.at;
                task.fault = task.fault.filter(|_| end == TaskEnd::Failed);
                task.model.name = task.model.name.filter(|_| task.first_answers.count > 0);
                self.ignored_at = (task.end == TaskEnd::Ignored).then_some(now.at);
                return Some(task);
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use freesky_api::telemetry::{Family, ModelName, Service};

    use super::*;

    fn model() -> Model {
        let name = ModelName::of(Service::OpenAi, "gpt-9-aurora");
        Model { service: Service::OpenAi, family: Family::Gpt, version: Some((9, None)), name }
    }

    struct Day {
        tally: Tally,
        now: Moment,
    }

    impl Day {
        fn new() -> Self {
            Self { tally: Tally::default(), now: Moment::now() }
        }

        fn after(&mut self, ms: u64, measure: Measure) -> Option<Task> {
            let time = Duration::from_millis(ms);
            self.now = Moment { at: self.now.at + time, wall: self.now.wall + time };
            self.tally.add(measure, self.now)
        }

        fn begin(&mut self, ms: u64, by: Trigger) {
            assert!(self.after(ms, Measure::TaskBegan { by, model: model(), speed: ModelSpeed::Fastest }).is_none());
        }

        fn end(&mut self, ms: u64, end: TaskEnd) -> Task {
            self.after(ms, Measure::TaskEnded(end)).expect("a task has ended")
        }
    }

    #[test]
    fn a_task_counts_what_it_cost_however_it_ends() {
        let mut day = Day::new();
        day.begin(0, Trigger::Typed);
        let tokens = |n| Usage { input_tokens: n, cached_input_tokens: n / 2, output_tokens: 1 };
        let ms = Duration::from_millis;
        let step = Step {
            look: ms(200),
            first: Some(ms(500)),
            answer: ms(900),
            cut_short: false,
            whole: ms(1000),
            usage: tokens(100),
            fault: None,
        };
        day.after(1200, Measure::Step(step));
        day.after(10, Measure::ActionBegan { id: 1, kind: ActionKind::Drag });
        day.after(90, Measure::ActionEnded { id: 1, end: ActionEnd::Failed });
        day.after(0, Measure::Approval(freesky_api::Risk::Delete));
        day.after(0, Measure::TaskSteered);
        day.after(500, Measure::Step(Step { fault: Some(Fault::Network), usage: tokens(10), ..Step::default() }));
        let task = day.end(200, TaskEnd::Failed);
        assert_eq!((task.end, task.took), (TaskEnd::Failed, ms(2000)));
        assert_eq!((task.steps, task.retries, task.steered, task.approvals), (1, 1, 1, 1));
        assert_eq!(task.usage, Usage { input_tokens: 110, cached_input_tokens: 55, output_tokens: 2 });
        assert_eq!(task.acted(|kind, end| kind == ActionKind::Drag && end == ActionEnd::Failed), 1);
        assert_eq!((task.first_action, task.looks.ms(), task.acting.ms()), (Some(ms(1210)), Some(200), Some(90)));
        let names: Vec<_> = task.spans.iter().map(|span| span.name).collect();
        assert_eq!(names, ["step", "action", "step"]);
        let step = &task.spans[0];
        let long = |span: &Span| span.ended.duration_since(span.begun).unwrap();
        assert_eq!((long(step), long(&step.within[0]), long(&step.within[1])), (ms(1200), ms(200), ms(900)));
        assert_eq!(day.tally.last_input.map(|(kind, _)| kind), Some(ActionKind::Drag));
    }

    #[test]
    fn models_are_compared_by_what_they_did_themselves() {
        let ms = Duration::from_millis;
        let mut day = Day::new();
        day.begin(0, Trigger::Typed);
        let answer = |time, cut_short| Step { first: Some(ms(100)), answer: ms(time), cut_short, ..Step::default() };
        day.after(10, Measure::Step(answer(4000, false)));
        day.after(10, Measure::Step(answer(150, true)));
        day.after(10, Measure::ActionBegan { id: 1, kind: ActionKind::Wait });
        day.after(8000, Measure::ActionEnded { id: 1, end: ActionEnd::Done });
        day.after(10, Measure::ActionBegan { id: 2, kind: ActionKind::Click });
        day.after(300, Measure::ActionEnded { id: 2, end: ActionEnd::Done });
        let task = day.end(10, TaskEnd::Done);
        assert_eq!(task.answers.ms(), Some(4000), "Not the one that nobody listened to");
        assert_eq!((task.acting.ms(), task.waits.ms()), (Some(300), Some(8000)));
        assert_eq!((task.speed, task.model.name), (ModelSpeed::Fastest, model().name));
    }

    #[test]
    fn a_failed_task_says_why_and_any_other_does_not() {
        let mut day = Day::new();
        let fault = |part, fault| Measure::Fault { part, fault };
        let mut task = |faults: &[Measure], end| {
            day.begin(0, Trigger::Typed);
            faults.iter().for_each(|measure| assert!(day.after(1, *measure).is_none()));
            day.end(1, end).fault
        };
        let (limit, offline) = (fault(Part::Agent, Fault::RateLimited), fault(Part::Agent, Fault::Network));
        let deaf = fault(Part::Microphone, Fault::System);
        let answered = Measure::Step(Step::default());
        assert_eq!(task(&[offline, limit, deaf], TaskEnd::Failed), Some(Fault::RateLimited));
        assert_eq!(task(&[offline], TaskEnd::Stopped), None, "The user has stopped it");
        assert_eq!(task(&[offline, answered], TaskEnd::Failed), None, "It has got over that");
        assert_eq!(task(&[], TaskEnd::Failed), None, "Nor is it that of the task before");
    }

    /// What the user has entered may be anything, even a key.
    #[test]
    fn a_name_under_which_nobody_has_answered_is_not_told() {
        let mut day = Day::new();
        day.begin(0, Trigger::Typed);
        day.after(10, Measure::Step(Step { fault: Some(Fault::ModelMissing), ..Step::default() }));
        let refused = day.end(1, TaskEnd::Failed);
        assert_eq!((refused.model.name, refused.model.family), (None, Family::Gpt));
        day.begin(0, Trigger::Typed);
        day.after(10, Measure::Step(Step { cut_short: true, ..Step::default() }));
        assert_eq!(day.end(1, TaskEnd::Stopped).model.name, None, "Stopped before there was an answer");
    }

    #[test]
    fn a_request_that_may_have_been_missed_can_be_told_from_a_stray_word() {
        let mut day = Day::new();
        day.begin(0, Trigger::Spoken);
        day.after(1000, Measure::Step(Step::default()));
        let ignored = day.end(500, TaskEnd::Done);
        assert_eq!((ignored.end, ignored.tried_again), (TaskEnd::Ignored, false));
        day.begin(8000, Trigger::Spoken);
        day.after(10, Measure::ActionBegan { id: 1, kind: ActionKind::Click });
        day.after(10, Measure::ActionEnded { id: 1, end: ActionEnd::Done });
        let again = day.end(10, TaskEnd::Done);
        assert_eq!((again.end, again.tried_again), (TaskEnd::Done, true));
        day.begin(1000, Trigger::Spoken);
        assert!(!day.end(10, TaskEnd::Done).tried_again, "The one before has done something");
        day.begin(31_000, Trigger::Spoken);
        assert!(!day.end(10, TaskEnd::Answered).tried_again, "Too long ago");
    }

    #[test]
    fn what_is_only_remembered_is_not_ignored() {
        let mut day = Day::new();
        day.begin(0, Trigger::Typed);
        day.after(10, Measure::Remembered);
        assert_eq!(day.end(10, TaskEnd::Done).end, TaskEnd::Done);
    }

    #[test]
    fn a_task_without_end_does_not_fill_the_memory() {
        let mut day = Day::new();
        day.begin(0, Trigger::Typed);
        for _ in 0..3 * MOST_SPANS {
            day.after(1, Measure::Step(Step::default()));
        }
        let task = day.end(1, TaskEnd::Stopped);
        assert_eq!((task.steps as usize, task.spans.len()), (3 * MOST_SPANS, MOST_SPANS));
    }
}
