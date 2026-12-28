//! Working inside one application, where the user is not in the agent's way.

mod common;

use std::{sync::atomic::Ordering::SeqCst, time::Duration};

use common::*;
use freesky_api::{
    Command, Config, Event, Point, Rect, SessionState,
    platform::{HumanActivity, PlatformError},
};
use serde_json::json;
use tokio::time::sleep;

fn lab() -> Config {
    let mut config = config();
    config.lab.inside_apps = true;
    config
}

fn inside(app: &str) -> Say {
    Say::Call("work_inside", json!({ "app": app }))
}

fn whole_screen() -> Say {
    Say::Call("whole_screen", json!({}))
}

fn rig(script: impl IntoIterator<Item = Vec<Say>>) -> Rig {
    let rig = Rig::with(lab(), script);
    rig.desktop.capabilities.lock().unwrap().inside_apps = true;
    rig
}

fn clicks_there(rig: &Rig) -> usize {
    let inputs = rig.desktop.inputs_there.lock().unwrap();
    inputs.iter().filter(|event| matches!(event, freesky_api::platform::InputEvent::Button { down: true, .. })).count()
}

fn offers(rig: &Rig) -> bool {
    let requests = rig.models.requests.lock().unwrap();
    let request = requests.last().unwrap();
    let tool = request.tools.iter().any(|tool| tool.name == "work_inside");
    assert_eq!(tool, request.system.contains("Working inside one application"));
    tool
}

fn ways(rig: &Rig) -> Vec<Option<String>> {
    rig.desktop.ways.lock().unwrap().clone()
}

#[tokio::test(start_paused = true)]
async fn it_is_offered_only_if_the_user_wants_it_and_the_desktop_can() {
    for (wanted, possible) in [(false, true), (true, false), (true, true)] {
        let config = if wanted { lab() } else { config() };
        let mut rig = Rig::with(config, [vec![inside("Mail"), click(5, 5)], vec![finish()]]);
        rig.desktop.capabilities.lock().unwrap().inside_apps = possible;
        rig.begin("go");
        rig.finished().await;
        assert_eq!(offers(&rig), wanted && possible);
        assert_eq!(ways(&rig).iter().flatten().count(), usize::from(wanted && possible));
        if !(wanted && possible) {
            assert!(rig.told().contains("[The screen now"), "{}", rig.told());
            assert!(rig.told().contains("Use the whole screen"));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_task_is_done_there_while_the_user_works_on() {
    let mut rig =
        rig([vec![inside("Editor")], vec![Say::Pause(20_000), click(100, 50), type_text("hi")], vec![finish()]]);
    *rig.desktop.notes.lock().unwrap() = Some("Address: https://example.org.".into());
    // In that window our bar does not lie in the way of the same position.
    rig.core.send(Command::SetOwnWindows { rects: vec![Rect::new(0.0, 0.0, 640.0, 384.0)] });
    rig.begin("write a note");
    for _ in 0..60 {
        sleep(Duration::from_millis(500)).await;
        rig.desktop.human.send(HumanActivity::Keyboard).unwrap();
    }
    rig.finished().await;
    assert_eq!((clicks_there(&rig), rig.desktop.inputs().len()), (1, 0));
    assert!(!rig.desktop.torn.load(SeqCst), "it was recording or holding something when it left");
    let told = rig.told();
    assert!(told.contains("[The screen now") && told.contains("Inside"), "{told}");
    assert!(told.contains("Address: https://example.org."), "{told}");
    // Nothing of it shows on the user's screen.
    assert!(!rig.seen.iter().any(|e| matches!(e, Event::AgentCursor { .. })));
    assert!(!rig.seen.contains(&Event::State { state: SessionState::HumanControl }));
    assert!(rig.seen.contains(&Event::Inside { app: Some("Editor".into()), waiting: false }));
    assert!(rig.seen.iter().any(|e| matches!(e, Event::InsidePicture { picture } if !picture.jpeg.is_empty())));
}

/// The whole computer stays within reach at any time, in the middle of a task too.
#[tokio::test(start_paused = true)]
async fn it_comes_and_goes_as_it_likes() {
    let mut rig = rig([
        vec![click(1, 1)],
        vec![inside("Mail")],
        vec![click(2, 2)],
        vec![inside("Notes")],
        vec![click(3, 3)],
        vec![whole_screen()],
        vec![Say::Call("open_app", json!({"name": "Files"})), click(4, 4)],
        vec![finish()],
    ]);
    rig.begin("copy that over");
    rig.finished().await;
    assert_eq!((clicks_there(&rig), rig.desktop.clicks().len()), (2, 2));
    let some = |name: &str| Some(name.to_string());
    assert_eq!(ways(&rig), [some("Mail"), None, some("Notes"), None]);
    assert_eq!(*rig.desktop.opened.lock().unwrap(), ["Files"]);
    assert!(!rig.desktop.torn.load(SeqCst));
}

/// They are typing when they send the task away, and do not stop.
#[tokio::test(start_paused = true)]
async fn a_busy_user_does_not_keep_it_from_going() {
    let mut rig = rig([
        vec![Say::Pause(4000), click(5, 5)],
        vec![Say::Pause(4000), inside("Browser")],
        vec![click(7, 7)],
        vec![finish()],
    ]);
    let human = rig.desktop.human.clone();
    let hands = tokio::spawn(async move {
        loop {
            sleep(Duration::from_millis(300)).await;
            let _ = human.send(HumanActivity::Keyboard);
        }
    });
    rig.begin("look something up");
    rig.finished().await;
    hands.abort();
    assert_eq!((rig.desktop.inputs().len(), clicks_there(&rig)), (0, 1));
    let told = rig.told();
    assert!(told.contains("using the computer right now") && told.contains("so nothing was done"), "{told}");
    assert!(!rig.seen.contains(&Event::State { state: SessionState::HumanControl }));
}

/// If it has to be the whole screen, the rules are those of today.
#[tokio::test(start_paused = true)]
async fn on_the_whole_screen_it_waits_for_the_user() {
    let mut rig = rig([
        vec![Say::Pause(2000), click(5, 5)],
        vec![click(5, 5)],
        vec![click(5, 5), Say::Pause(3000), click(6, 6), Say::Hang],
        vec![finish()],
    ]);
    rig.begin("press the button there");
    let busy = |rig: &Rig| rig.desktop.human.send(HumanActivity::Pointer).unwrap();
    for _ in 0..12 {
        sleep(Duration::from_millis(500)).await;
        busy(&rig);
    }
    rig.state(SessionState::HumanControl).await;
    assert!(rig.desktop.inputs().is_empty());
    rig.state(SessionState::Executing).await;
    rig.eventually("a click", |r| !r.desktop.clicks().is_empty()).await;
    // It has begun, so now a hand on the mouse takes over at once.
    sleep(Duration::from_secs(1)).await;
    busy(&rig);
    rig.state(SessionState::HumanControl).await;
    assert_eq!(rig.desktop.clicks(), [Point::new(5.0, 5.0)]);
    let told = rig.models.requests.lock().unwrap().last().map(|request| format!("{:?}", request.turns)).unwrap();
    assert_eq!(told.matches("so nothing was done").count(), 1, "once is enough");
}

#[tokio::test(start_paused = true)]
async fn what_was_planned_for_one_place_is_not_done_in_the_other() {
    for calls in
        [vec![inside("Mail"), click(5, 5)], vec![inside("Mail"), type_text("secret")], vec![inside("Mail"), finish()]]
    {
        let mut rig = rig([calls.clone(), vec![finish()]]);
        rig.begin("go");
        rig.finished().await;
        assert_eq!(rig.requests(), 2, "{calls:?}");
        let told = rig.told();
        assert!(told.contains("Look at the new screenshot first") || told.contains("look at the screen"), "{told}");
        assert!(rig.desktop.inputs().is_empty() && rig.desktop.inputs_there.lock().unwrap().is_empty(), "{calls:?}");
    }
}

/// These are about the whole screen, and would hit something else.
#[tokio::test(start_paused = true)]
async fn neither_drawings_nor_other_applications_are_opened_from_there() {
    let highlight = Say::Call("highlight", json!({"x": 1, "y": 1, "width": 50, "height": 50}));
    for call in [highlight, Say::Call("open_app", json!({"name": "Files"}))] {
        let mut rig = rig([vec![inside("Mail")], vec![call.clone()], vec![finish()]]);
        rig.begin("go");
        rig.finished().await;
        assert!(rig.told().contains("Call whole_screen first"), "{call:?}: {}", rig.told());
        assert!(rig.desktop.opened.lock().unwrap().is_empty());
        assert!(!rig.seen.iter().any(|e| matches!(e, Event::Overlays { items } if !items.is_empty())));
    }
}

#[tokio::test(start_paused = true)]
async fn a_correction_stays_there_and_a_new_task_begins_outside() {
    let mut rig = rig([
        vec![inside("Editor")],
        vec![click(1, 1), Say::Hang],
        vec![click(2, 2)],
        vec![finish()],
        vec![click(3, 3)],
        vec![finish()],
    ]);
    rig.begin("write a letter");
    rig.eventually("a click there", |r| clicks_there(r) == 1).await;
    rig.instruct("a longer one");
    rig.finished().await;
    assert_eq!((clicks_there(&rig), rig.desktop.clicks().len()), (2, 0));
    rig.eventually("its window is the user's again", |r| r.desktop.place().is_none()).await;
    rig.instruct("now press this here");
    rig.finished().await;
    assert_eq!((clicks_there(&rig), rig.desktop.clicks().len()), (2, 1));
    assert_eq!(ways(&rig), [Some("Editor".into()), None]);
    assert_eq!(rig.desktop.forgotten.load(SeqCst), 0, "the user need not agree twice");
}

#[tokio::test(start_paused = true)]
async fn what_the_user_agreed_to_ends_with_the_session_and_with_the_setting() {
    for how in ["session", "setting", "end"] {
        let mut rig = rig([vec![inside("Editor")], vec![finish()]]);
        rig.begin("go");
        rig.finished().await;
        let desktop = rig.desktop.clone();
        match how {
            "session" => {
                rig.core.send(Command::Deactivate);
                sleep(Duration::from_secs(240)).await;
                assert_eq!(desktop.forgotten.load(SeqCst), 0, "the user may come back");
                sleep(Duration::from_secs(120)).await;
            }
            "setting" => rig.core.send(Command::SetConfig { config: Box::new(config()) }),
            _ => drop(rig),
        }
        sleep(Duration::from_secs(1)).await;
        assert_eq!((desktop.forgotten.load(SeqCst), desktop.place()), (1, None), "{how}");
    }
}

/// Also in the middle of the way there. What comes after belongs to the whole screen again.
#[tokio::test(start_paused = true)]
async fn a_stop_counts_wherever_it_is() {
    for wait in [50, 700, 1500, 4000] {
        let mut rig =
            rig([vec![inside("Editor")], (0..200).map(|n| click(n, 1)).collect(), vec![click(3, 3)], vec![finish()]]);
        rig.desktop.way_ms.store(1000, SeqCst);
        rig.begin("go");
        sleep(Duration::from_millis(wait)).await;
        rig.core.emergency_stop();
        rig.desktop.forbidden.store(true, SeqCst);
        rig.state(SessionState::Idle).await;
        sleep(Duration::from_secs(5)).await;
        assert_eq!(rig.desktop.offences.load(SeqCst), 0, "after {wait} ms");
        assert!(rig.desktop.held.lock().unwrap().is_empty());
        rig.desktop.forbidden.store(false, SeqCst);
        rig.models.script.lock().unwrap().clear();
        rig.models.script.lock().unwrap().extend([vec![click(3, 3)], vec![finish()]]);
        rig.begin("press this");
        rig.finished().await;
        assert_eq!(rig.desktop.clicks(), [Point::new(3.0, 3.0)], "after {wait} ms");
    }
}

/// The browser may be asking the user, who is having lunch. Nothing waits for them after a stop.
#[tokio::test(start_paused = true)]
async fn nobody_waits_for_a_yes_after_a_stop() {
    let mut rig = rig([vec![inside("Browser")], vec![click(3, 3)], vec![finish()]]);
    rig.desktop.way_ms.store(60_000, SeqCst);
    rig.begin("go");
    let asks = Event::Inside { app: Some("Browser".into()), waiting: true };
    rig.until("a word that somebody is asked", |event| (*event == asks).then_some(())).await;
    sleep(Duration::from_secs(5)).await;
    rig.core.emergency_stop();
    rig.state(SessionState::Idle).await;
    let begun = tokio::time::Instant::now();
    rig.begin("press this");
    rig.eventually("a click", |r| !r.desktop.clicks().is_empty()).await;
    assert!(begun.elapsed() < Duration::from_secs(2), "{:?}", begun.elapsed());
    sleep(Duration::from_secs(100)).await;
    assert!(ways(&rig).is_empty(), "it went there after the stop");
}

#[tokio::test(start_paused = true)]
async fn if_there_is_no_way_there_it_goes_on_outside() {
    let mut rig = rig([vec![inside("Editor")], vec![click(5, 5)], vec![finish()]]);
    *rig.desktop.no_way.lock().unwrap() = Some(PlatformError::Failed { message: "it has no window".into() });
    rig.begin("go");
    rig.finished().await;
    let told = rig.told();
    assert!(told.contains("it has no window") && told.contains("Do it there, as you always can"), "{told}");
    assert_eq!(rig.desktop.clicks().len(), 1);
    assert!(!rig.seen.iter().any(|e| matches!(e, Event::Problem { .. })), "no reason to tell");
}

#[tokio::test(start_paused = true)]
async fn if_the_window_goes_it_carries_on_with_the_whole_screen() {
    // By the time it looks again, there is nothing left to record.
    let there = vec![click(1, 1), Say::Pause(5000)];
    let mut rig = rig([vec![inside("Editor")], there, vec![click(2, 2)], vec![finish()]]);
    rig.begin("go");
    rig.eventually("a click there", |r| clicks_there(r) == 1).await;
    *rig.desktop.fail_there.lock().unwrap() = Some(PlatformError::SessionLost { reason: "it was closed".into() });
    rig.finished().await;
    assert_eq!(rig.desktop.clicks(), [Point::new(2.0, 2.0)]);
    let told = rig.told();
    assert!(told.contains("no longer work inside Editor") && told.contains("it was closed"), "{told}");
    assert!(!rig.seen.iter().any(|e| matches!(e, Event::Problem { .. })), "the user need not do anything");
    assert!(rig.seen.contains(&Event::Inside { app: None, waiting: false }));
}

/// Even its title stays with the user.
#[tokio::test(start_paused = true)]
async fn an_excluded_application_stays_closed_to_it() {
    let mut config = lab();
    config.privacy.excluded_apps = vec!["org.Bank".into()];
    let mut rig = Rig::with(config, [vec![inside("Bank")], vec![finish()]]);
    rig.desktop.capabilities.lock().unwrap().inside_apps = true;
    rig.begin("go");
    rig.finished().await;
    assert!(rig.told().contains("has excluded Bank"), "{}", rig.told());
    assert_eq!((rig.desktop.place(), clicks_there(&rig)), (None, 0));
    assert!(!rig.seen.iter().any(|e| matches!(e, Event::InsidePicture { .. })));
}

/// Not even asked for, where the name alone says it.
#[tokio::test(start_paused = true)]
async fn it_never_goes_inside_freesky_or_what_is_excluded_by_name() {
    let mut config = lab();
    config.privacy.excluded_apps = vec!["org.keepassxc.KeePassXC".into()];
    for name in ["FreeSky", "KeePassXC"] {
        let mut rig = Rig::with(config.clone(), [vec![inside(name)], vec![finish()]]);
        rig.desktop.capabilities.lock().unwrap().inside_apps = true;
        rig.begin("go");
        rig.finished().await;
        assert!(rig.told().contains("Refused") && ways(&rig).is_empty(), "{}", rig.told());
    }
}

/// The question says that it is about something the user may not see.
#[tokio::test(start_paused = true)]
async fn sensitive_steps_are_asked_about_there_too() {
    let mut rig = rig([vec![inside("Mail")], vec![click(1, 1)], vec![finish()]]);
    rig.desktop.under_pointer("button", "Delete forever");
    rig.begin("tidy up my mail");
    let (id, message) = rig.confirmation().await;
    assert!(message.contains("in the background"), "{message}");
    assert_eq!(clicks_there(&rig), 0);
    // Using the computer meanwhile is no answer and no takeover.
    rig.desktop.human.send(HumanActivity::Pointer).unwrap();
    rig.core.send(Command::Answer { id, approve: true });
    rig.finished().await;
    assert_eq!(clicks_there(&rig), 1);
}

/// A yes is for a step in that application. Without it, the step would land on the whole screen.
#[tokio::test(start_paused = true)]
async fn it_stays_while_a_question_about_it_is_open() {
    let mut rig = rig([vec![inside("Mail")], vec![click(1, 1)], vec![finish()]]);
    rig.desktop.under_pointer("button", "Delete forever");
    rig.begin("tidy up my mail");
    let (id, _) = rig.confirmation().await;
    rig.core.send(Command::SetConfig { config: Box::new(config()) });
    assert!(rig.problem().await.contains("while the agent is working"));
    rig.core.send(Command::Answer { id, approve: true });
    rig.finished().await;
    assert_eq!((clicks_there(&rig), rig.desktop.clicks().len()), (1, 0));
}

#[tokio::test(start_paused = true)]
async fn the_agent_cannot_switch_the_setting() {
    let mut rig = rig([vec![Say::Hang]]);
    rig.begin("go");
    rig.eventually("the model is asked", |r| r.requests() == 1).await;
    rig.core.send(Command::SetConfig { config: Box::new(config()) });
    assert!(rig.problem().await.contains("while the agent is working"));
}

/// Whatever ends the task, the user has their window back at once. Only a question is not an end.
#[tokio::test(start_paused = true)]
async fn it_does_not_stay_there_when_the_task_is_over() {
    let ask = Say::Call("ask_user", json!({"question": "Which one?"}));
    for (how, last, stays) in [
        ("finished", finish(), false),
        ("asks", ask, true),
        ("denied", click(1, 1), false),
        ("closed", Say::Hang, false),
    ] {
        let mut rig = rig([vec![inside("Mail")], vec![last], vec![finish()]]);
        if how == "denied" {
            rig.desktop.under_pointer("button", "Delete forever");
        }
        rig.begin("go");
        rig.eventually("it is there", |r| r.desktop.place().is_some()).await;
        match how {
            "denied" => {
                let (id, _) = rig.confirmation().await;
                rig.core.send(Command::Answer { id, approve: false });
            }
            "closed" => rig.core.send(Command::Deactivate),
            _ => {}
        }
        sleep(Duration::from_secs(3)).await;
        assert_eq!(rig.desktop.place().is_some(), stays, "{how}");
        assert_eq!(rig.desktop.forgotten.load(SeqCst), 0, "{how}: the user need not agree again");
        assert!(!rig.desktop.torn.load(SeqCst), "{how}");
    }
}

/// While a question is open the settings can be changed.
#[tokio::test(start_paused = true)]
async fn an_application_that_is_excluded_meanwhile_is_left() {
    let mut rig = rig([vec![inside("Mail")], vec![click(1, 1)], vec![finish()]]);
    rig.desktop.under_pointer("button", "Delete forever");
    rig.begin("tidy up my mail");
    let (id, _) = rig.confirmation().await;
    let mut config = lab();
    config.privacy.excluded_apps = vec!["org.Mail".into()];
    rig.core.send(Command::SetConfig { config: Box::new(config) });
    rig.eventually("it has left", |r| r.desktop.place().is_none()).await;
    rig.core.send(Command::Answer { id, approve: true });
    sleep(Duration::from_secs(3)).await;
    assert_eq!((clicks_there(&rig), rig.desktop.clicks().len()), (0, 0), "a yes was for a step in there");
    assert_eq!(rig.desktop.forgotten.load(SeqCst), 1);
}
