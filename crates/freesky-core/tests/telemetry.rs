//! What the core measures: each task once, however it goes, and only as much as the user allows.

mod common;

use std::{sync::Arc, sync::atomic::Ordering::SeqCst, time::Duration};

use common::*;
use freesky_api::{
    Command, Config, Event, SessionState,
    config::UsageLevel,
    model::ModelError,
    telemetry::{ActionEnd, ActionKind, Fault, Measure, Overruled, Part, Signal, TaskEnd, Trigger},
};
use serde_json::json;
use tokio::time::sleep;

fn start(config: Config, script: impl IntoIterator<Item = Vec<Say>>) -> (Rig, Arc<Notebook>) {
    let (dir, notebook) = (tempfile::tempdir().unwrap(), Arc::new(Notebook::default()));
    std::fs::write(dir.path().join("config.toml"), toml::to_string(&config).unwrap()).unwrap();
    (Rig::measured(dir, script, notebook.clone()), notebook)
}

impl Notebook {
    /// Only beginnings, corrections and ends, in order.
    fn tasks(&self) -> Vec<Measure> {
        let of_tasks =
            |m: &Measure| matches!(m, Measure::TaskBegan { .. } | Measure::TaskSteered | Measure::TaskEnded(_));
        self.measures.lock().unwrap().iter().copied().filter(of_tasks).collect()
    }

    fn begun(&self) -> Vec<Trigger> {
        let by = |m: Measure| if let Measure::TaskBegan { by, .. } = m { Some(by) } else { None };
        self.tasks().into_iter().filter_map(by).collect()
    }

    fn ended(&self) -> Vec<TaskEnd> {
        let end = |m: Measure| if let Measure::TaskEnded(end) = m { Some(end) } else { None };
        self.tasks().into_iter().filter_map(end).collect()
    }

    fn tokens(&self) -> u64 {
        let used = |m: &Measure| if let Measure::Step(step) = m { step.usage.input_tokens } else { 0 };
        self.measures.lock().unwrap().iter().map(used).sum()
    }

    fn has(&self, measure: Measure) -> bool {
        self.measures.lock().unwrap().contains(&measure)
    }
}

#[tokio::test(start_paused = true)]
async fn a_task_is_measured_from_the_request_to_the_end() {
    let (mut rig, notebook) = start(config(), [vec![Say::Used(100), click(1, 1)], vec![Say::Used(20), finish()]]);
    rig.begin("open the file");
    rig.finished().await;
    assert_eq!((notebook.begun(), notebook.ended()), (vec![Trigger::Typed], vec![TaskEnd::Done]));
    assert_eq!(notebook.tokens(), 120);
    let measures = notebook.measures.lock().unwrap().clone();
    let id = measures.iter().find_map(|m| match m {
        Measure::ActionBegan { id, kind: ActionKind::Click } => Some(*id),
        _ => None,
    });
    assert!(measures.contains(&Measure::ActionEnded { id: id.unwrap(), end: ActionEnd::Done }));
    assert!(measures.contains(&Measure::State(SessionState::Executing)));
}

#[tokio::test(start_paused = true)]
async fn a_stopped_task_has_cost_something_and_ends_once() {
    let (mut rig, notebook) = start(config(), [vec![Say::Used(700), click(1, 1)], vec![Say::Hang]]);
    rig.begin("open the file");
    rig.eventually("the second request", |r| r.requests() == 2).await;
    rig.core.send(Command::Stop);
    rig.state(SessionState::Idle).await;
    rig.core.send(Command::Deactivate);
    sleep(Duration::from_secs(1)).await;
    assert_eq!((notebook.ended(), notebook.tokens()), (vec![TaskEnd::Stopped], 700));
}

#[tokio::test(start_paused = true)]
async fn a_correction_and_a_pause_do_not_make_two_tasks_of_one() {
    let (mut rig, notebook) = start(config(), [vec![Say::Hang], vec![Say::Hang], vec![finish()]]);
    rig.begin("open the file");
    rig.eventually("a request", |r| r.requests() == 1).await;
    rig.instruct("no, the other one");
    rig.eventually("another", |r| r.requests() == 2).await;
    rig.core.send(Command::Pause);
    rig.state(SessionState::HumanControl).await;
    rig.core.send(Command::Resume);
    rig.finished().await;
    let tasks = notebook.tasks();
    assert!(
        matches!(
            tasks[..],
            [Measure::TaskBegan { .. }, Measure::TaskSteered, Measure::TaskSteered, Measure::TaskEnded(TaskEnd::Done)]
        ),
        "{tasks:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn questions_refusals_and_failures_are_told_apart() {
    let ask = Say::Call("ask_user", json!({"question": "Which one?"}));
    let (mut rig, notebook) = start(config(), [vec![ask], vec![finish()]]);
    rig.begin("open the file");
    rig.until("the question", |e| matches!(e, Event::Question { .. }).then_some(())).await;
    rig.instruct("the second");
    rig.finished().await;
    assert_eq!(notebook.begun(), [Trigger::Typed, Trigger::Answer]);
    assert_eq!(notebook.ended(), [TaskEnd::Asked, TaskEnd::Done]);

    let buy = Say::Call("click", json!({"x": 1, "y": 1, "risk": "purchase"}));
    let (mut rig, notebook) = start(config(), [vec![buy]]);
    rig.begin("buy it");
    let (id, _) = rig.confirmation().await;
    rig.core.send(Command::Answer { id, approve: false });
    rig.state(SessionState::Listening).await;
    assert_eq!(notebook.ended(), [TaskEnd::Refused]);
    assert!(notebook.has(Measure::Approval(freesky_api::Risk::Purchase)));

    let (mut rig, notebook) = start(config(), [vec![Say::Fail(ModelError::NoCredit("zanzibar".into()))]]);
    rig.begin("open the file");
    rig.problem().await;
    rig.eventually("the end", |_| notebook.ended() == [TaskEnd::Failed]).await;
    assert!(notebook.has(Measure::Fault { part: Part::Agent, fault: Fault::NoCredit }));
}

#[tokio::test(start_paused = true)]
async fn whoever_lost_their_settings_has_agreed_to_nothing() {
    let level = |notebook: &Notebook| notebook.configs.lock().unwrap().last().unwrap().telemetry.usage;
    let (dir, damaged) = (tempfile::tempdir().unwrap(), Arc::new(Notebook::default()));
    std::fs::write(dir.path().join("config.toml"), "[telemetry]\nusage = 7").unwrap();
    let rig = Rig::measured(dir, [], damaged.clone());
    assert_eq!(level(&damaged), UsageLevel::Off);
    drop(rig);

    let (_rig, new) = start(Config::default(), []);
    assert_eq!(level(&new), UsageLevel::Minimal);
}

#[tokio::test(start_paused = true)]
async fn less_applies_at_once_and_more_only_by_the_users_own_hand() {
    let (mut rig, notebook) = start(config(), [vec![Say::Hang]]);
    let with = |usage, endpoint: &str| {
        let mut config = config();
        (config.telemetry.usage, config.telemetry.receivers.logs) = (usage, endpoint.into());
        config
    };
    rig.begin("open the file");
    rig.eventually("a request", |r| r.requests() == 1).await;
    for more in [with(UsageLevel::Full, ""), with(UsageLevel::Off, "http://elsewhere")] {
        rig.core.send(Command::SetConfig { config: Box::new(more) });
        assert!(rig.problem().await.contains("while the agent is working"));
    }
    let off = with(UsageLevel::Off, "");
    rig.core.send(Command::SetConfig { config: Box::new(off.clone()) });
    rig.until("the change", |e| matches!(e, Event::ConfigChanged { config } if **config == off).then_some(())).await;
    let levels: Vec<_> = notebook.configs.lock().unwrap().iter().map(|config| config.telemetry.usage).collect();
    assert_eq!(levels, [UsageLevel::Minimal, UsageLevel::Off]);
    assert_eq!(notebook.ended(), [], "The task goes on");
}

#[tokio::test(start_paused = true)]
async fn the_measurements_are_told_only_while_somebody_looks() {
    let (mut rig, _) = start(config(), []);
    let count = |rig: &mut Rig| {
        std::iter::from_fn(|| rig.events.try_recv().ok()).filter(|e| matches!(e, Event::Diagnostics { .. })).count()
    };
    sleep(Duration::from_secs(10)).await;
    assert_eq!(count(&mut rig), 0);
    rig.core.send(Command::WatchDiagnostics { on: true });
    sleep(Duration::from_secs(9)).await;
    assert_eq!(count(&mut rig), 5);
    rig.core.send(Command::WatchDiagnostics { on: false });
    sleep(Duration::from_secs(10)).await;
    assert_eq!(count(&mut rig), 0);
    // Closing FreeSky with the page open ends it, too.
    rig.core.send(Command::WatchDiagnostics { on: true });
    let Rig { core, mut events, .. } = rig;
    drop(core);
    while events.recv().await.is_some() {}
}

#[tokio::test(start_paused = true)]
async fn the_windows_hear_what_the_environment_decides_and_how_a_test_went() {
    let notebook = Arc::new(Notebook::default());
    let overruled = Overruled { usage: Some(UsageLevel::Off), ..Overruled::default() };
    *notebook.overruled.lock().unwrap() = overruled;
    let mut rig = Rig::measured(tempfile::tempdir().unwrap(), [], notebook.clone());
    let expected = Event::TelemetryOverruled { usage: Some(UsageLevel::Off), receivers: [].into() };
    rig.until("what is decided", |e| (*e == expected).then_some(())).await;
    for (endpoint, error) in [("http://here", None), ("http://there", Some("Nobody is there.".to_string()))] {
        rig.core.send(Command::TestTelemetry { signal: Signal::Logs, endpoint: endpoint.into() });
        let expected = Event::TelemetryTested { signal: Signal::Logs, endpoint: endpoint.into(), error };
        rig.until("the result", |e| (*e == expected).then_some(())).await;
    }
    let Rig { core, mut events, .. } = rig;
    drop(core);
    while events.recv().await.is_some() {}
    assert!(notebook.closed.load(SeqCst), "It gets a last chance to pass something on");
}
