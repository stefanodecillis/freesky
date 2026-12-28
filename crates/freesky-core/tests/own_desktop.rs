//! The agent's own desktop, where the user does not see it and is not in its way.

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
    config.lab.own_desktop = true;
    config
}

fn go(to: &str) -> Say {
    Say::Call("switch_desktop", json!({ "to": to }))
}

fn open(name: &str) -> Say {
    Say::Call("open_app", json!({ "name": name }))
}

fn rig(script: impl IntoIterator<Item = Vec<Say>>) -> Rig {
    let rig = Rig::with(lab(), script);
    rig.desktop.capabilities.lock().unwrap().own_desktop = true;
    rig
}

fn clicks_there(rig: &Rig) -> usize {
    let inputs = rig.desktop.inputs_there.lock().unwrap();
    inputs.iter().filter(|event| matches!(event, freesky_api::platform::InputEvent::Button { down: true, .. })).count()
}

fn offers(rig: &Rig) -> bool {
    let requests = rig.models.requests.lock().unwrap();
    let request = requests.last().unwrap();
    let tool = request.tools.iter().any(|tool| tool.name == "switch_desktop");
    assert_eq!(tool, request.system.contains("Two desktops"));
    tool
}

#[tokio::test(start_paused = true)]
async fn it_is_offered_only_if_the_user_wants_it_and_the_desktop_can() {
    for (wanted, possible) in [(false, true), (true, false), (true, true)] {
        let config = if wanted { lab() } else { config() };
        let mut rig = Rig::with(config, [vec![go("own"), click(5, 5)], vec![finish()]]);
        rig.desktop.capabilities.lock().unwrap().own_desktop = possible;
        rig.begin("go");
        rig.finished().await;
        assert_eq!(offers(&rig), wanted && possible);
        assert_eq!(rig.desktop.switches.lock().unwrap().len(), usize::from(wanted && possible));
        if !(wanted && possible) {
            assert!(rig.told().contains("[The screen now"), "{}", rig.told());
            assert!(rig.told().contains("only the user's desktop"));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_task_is_done_there_while_the_user_works_here() {
    let mut rig = rig([
        vec![go("own"), open("Editor")],
        vec![Say::Pause(20_000), click(100, 50), type_text("hi")],
        vec![finish()],
    ]);
    // On another system's desktop our bar would lie in the way of the same position.
    rig.core.send(Command::SetOwnWindows { rects: vec![Rect::new(0.0, 0.0, 640.0, 384.0)] });
    rig.begin("write a note");
    for _ in 0..60 {
        sleep(Duration::from_millis(500)).await;
        rig.desktop.human.send(HumanActivity::Keyboard).unwrap();
    }
    rig.finished().await;
    assert_eq!((clicks_there(&rig), rig.desktop.inputs().len()), (1, 0));
    assert!(!rig.desktop.torn.load(SeqCst), "it was recording or holding something when it left");
    assert_eq!(*rig.desktop.opened.lock().unwrap(), ["Editor"]);
    let told = rig.told();
    assert!(told.contains("The user's desktop now") && told.contains("Your own desktop after"), "{told}");
    // Nothing of it shows on the user's screen, but they can look if they like.
    assert!(!rig.seen.iter().any(|e| matches!(e, Event::AgentCursor { .. })));
    assert!(!rig.seen.contains(&Event::State { state: SessionState::HumanControl }));
    assert!(rig.seen.contains(&Event::OwnDesktop { open: true, current: true }));
    assert!(rig.seen.iter().any(|e| matches!(e, Event::OwnDesktopPicture { picture } if !picture.jpeg.is_empty())));
}

/// They are typing when they send the task away, and do not stop.
#[tokio::test(start_paused = true)]
async fn a_busy_user_does_not_keep_it_from_leaving() {
    let mut rig = rig([
        vec![Say::Pause(4000), click(5, 5)],
        vec![Say::Pause(4000), go("own"), open("Editor")],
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
    assert!(told.contains("using it right now") && told.contains("so nothing was done"), "{told}");
    assert!(!rig.seen.contains(&Event::State { state: SessionState::HumanControl }));
}

/// If it has to be the user's desktop, the rules are those of today.
#[tokio::test(start_paused = true)]
async fn on_the_users_desktop_it_waits_for_them() {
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
async fn what_was_planned_for_one_desktop_is_not_done_on_the_other() {
    for (calls, allowed) in [
        (vec![go("own"), click(5, 5)], false),
        (vec![go("own"), type_text("secret")], false),
        (vec![go("own"), finish()], false),
        (vec![go("own"), open("Editor")], true),
        (vec![go("own"), open("Editor"), click(5, 5)], false),
    ] {
        let mut rig = rig([calls.clone(), vec![finish()]]);
        rig.begin("go");
        rig.finished().await;
        assert_eq!(rig.requests(), 2, "{calls:?}");
        assert_eq!(rig.told().contains("Look at the new screenshot first"), !allowed, "{calls:?}");
        assert!(rig.desktop.inputs().is_empty() && rig.desktop.inputs_there.lock().unwrap().is_empty(), "{calls:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_correction_stays_there_and_a_new_task_begins_here() {
    let mut rig = rig([
        vec![go("own"), open("Editor")],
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
    rig.instruct("now press this here");
    rig.finished().await;
    assert_eq!((clicks_there(&rig), rig.desktop.clicks().len()), (2, 1));
    assert_eq!(*rig.desktop.switches.lock().unwrap(), [Place::Own, Place::User]);
    assert_eq!(rig.desktop.closed.load(SeqCst), 0, "what is open there can still be used");
}

#[tokio::test(start_paused = true)]
async fn it_is_closed_with_the_session_with_the_setting_and_by_the_user() {
    for how in ["session", "setting", "user", "end"] {
        let mut rig = rig([vec![go("own"), open("Editor")], vec![finish()]]);
        rig.begin("go");
        rig.finished().await;
        let desktop = rig.desktop.clone();
        match how {
            "session" => {
                rig.core.send(Command::Deactivate);
                sleep(Duration::from_secs(240)).await;
                assert_eq!(desktop.closed.load(SeqCst), 0, "the user may come back");
                sleep(Duration::from_secs(120)).await;
            }
            "setting" => rig.core.send(Command::SetConfig { config: Box::new(config()) }),
            "user" => rig.core.send(Command::CloseOwnDesktop),
            _ => drop(rig),
        }
        sleep(Duration::from_secs(1)).await;
        assert_eq!((desktop.closed.load(SeqCst), desktop.place()), (1, Place::User), "{how}");
    }
}

/// Also in the middle of the way there. What comes after belongs to the user's desktop again.
#[tokio::test(start_paused = true)]
async fn a_stop_counts_wherever_it_is() {
    for wait in [50, 700, 1500, 4000] {
        let mut rig = rig([
            vec![go("own"), open("Editor")],
            (0..200).map(|n| click(n, 1)).collect(),
            vec![click(3, 3)],
            vec![finish()],
        ]);
        rig.desktop.switch_ms.store(1000, SeqCst);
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

/// It takes a moment to get there, and the user does not wait for that.
#[tokio::test(start_paused = true)]
async fn what_the_user_says_on_the_way_counts_where_it_arrives() {
    for (wait, stops) in [(10, false), (500, false), (990, false), (10, true), (500, true), (990, true)] {
        let mut rig = rig([vec![Say::Pause(100), go("own"), open("Editor")], vec![click(1, 1)], vec![finish()]]);
        rig.desktop.switch_ms.store(1000, SeqCst);
        rig.begin("go");
        rig.eventually("a request", |r| r.requests() == 1).await;
        sleep(Duration::from_millis(100 + wait)).await;
        if stops {
            // That is the end of it. What comes now is a new task.
            rig.core.emergency_stop();
            rig.state(SessionState::Idle).await;
            rig.begin("press the button there");
        } else {
            rig.instruct("a longer one");
        }
        rig.finished().await;
        sleep(Duration::from_secs(3)).await;
        assert!(!rig.desktop.torn.load(SeqCst), "it left while something was recorded, {wait} {stops}");
        let (there, here) = (clicks_there(&rig), rig.desktop.clicks().len());
        assert_eq!((there, here), if stops { (0, 1) } else { (1, 0) }, "{wait} {stops}");
        let told = rig.told();
        let shown = if stops { "The user's desktop after" } else { "Your own desktop after" };
        assert!(told.contains(shown), "{wait} {stops}: {told}");
    }
}

#[tokio::test(start_paused = true)]
async fn if_there_is_no_way_there_it_goes_on_here() {
    let mut rig = rig([vec![go("own"), open("Editor")], vec![click(5, 5)], vec![finish()]]);
    *rig.desktop.no_way.lock().unwrap() = Some(PlatformError::Failed { message: "Sway did not start".into() });
    rig.begin("go");
    rig.finished().await;
    let told = rig.told();
    assert!(told.contains("Sway did not start") && told.contains("Do the task there"), "{told}");
    assert_eq!((rig.desktop.clicks().len(), rig.desktop.opened.lock().unwrap().len()), (1, 0));
    assert!(
        !rig.seen.iter().any(|e| matches!(e, Event::Problem { .. } | Event::OwnDesktop { .. })),
        "no reason to tell"
    );
}

#[tokio::test(start_paused = true)]
async fn if_its_desktop_ends_the_user_hears_of_it_and_can_go_on() {
    // By the time it looks again, there is nothing left to record.
    let there = vec![click(1, 1), Say::Pause(5000)];
    let mut rig = rig([vec![go("own"), open("Editor")], there, vec![click(2, 2)], vec![finish()]]);
    rig.begin("go");
    rig.eventually("a click there", |r| clicks_there(r) == 1).await;
    *rig.desktop.fail_capture.lock().unwrap() = Some(PlatformError::SessionLost { reason: "Sway has ended".into() });
    assert!(rig.problem().await.contains("own desktop has ended"));
    // Nothing goes on offering to look at it.
    assert!(rig.seen.contains(&Event::OwnDesktop { open: false, current: false }));
    assert_eq!(rig.desktop.closed.load(SeqCst), 1);
    *rig.desktop.fail_capture.lock().unwrap() = None;
    rig.instruct("then do it here");
    rig.finished().await;
    assert_eq!(rig.desktop.clicks(), [Point::new(2.0, 2.0)]);
}

/// The user is asked about it on their own desktop, and the question says where it is.
#[tokio::test(start_paused = true)]
async fn sensitive_steps_are_asked_about_there_too() {
    let mut rig = rig([vec![go("own"), open("Mail")], vec![click(1, 1)], vec![finish()]]);
    rig.desktop.under_pointer("button", "Delete forever");
    rig.begin("tidy up my mail");
    let (id, message) = rig.confirmation().await;
    assert!(message.contains("on its own desktop"), "{message}");
    assert_eq!(clicks_there(&rig), 0);
    // Using the computer meanwhile is no answer and no takeover.
    rig.desktop.human.send(HumanActivity::Pointer).unwrap();
    rig.core.send(Command::Answer { id, approve: true });
    rig.finished().await;
    assert_eq!(clicks_there(&rig), 1);
}

/// A yes is for a step on that desktop. Without it, the step would land on the user's.
#[tokio::test(start_paused = true)]
async fn it_stays_while_a_question_about_it_is_open() {
    let mut rig = rig([vec![go("own"), open("Mail")], vec![click(1, 1)], vec![finish()]]);
    rig.desktop.under_pointer("button", "Delete forever");
    rig.begin("tidy up my mail");
    let (id, _) = rig.confirmation().await;
    rig.core.send(Command::CloseOwnDesktop);
    assert!(rig.problem().await.contains("while the agent is working"));
    rig.core.send(Command::SetConfig { config: Box::new(config()) });
    assert!(rig.problem().await.contains("while the agent is working"));
    rig.core.send(Command::Answer { id, approve: true });
    rig.finished().await;
    assert_eq!((clicks_there(&rig), rig.desktop.clicks().len(), rig.desktop.closed.load(SeqCst)), (1, 0, 0));
}

/// It may take ten seconds until an application shows itself there.
#[tokio::test(start_paused = true)]
async fn nobody_waits_for_an_application_there_after_a_stop() {
    let mut rig = rig([vec![go("own"), open("Slow")], vec![click(3, 3)], vec![finish()]]);
    rig.desktop.open_ms.store(10_000, SeqCst);
    rig.begin("go");
    rig.eventually("the way there", |r| r.desktop.place() == Place::Own).await;
    sleep(Duration::from_millis(500)).await;
    rig.core.emergency_stop();
    rig.state(SessionState::Idle).await;
    let begun = tokio::time::Instant::now();
    rig.begin("press this");
    rig.eventually("a click", |r| !r.desktop.clicks().is_empty()).await;
    assert!(begun.elapsed() < Duration::from_secs(2), "{:?}", begun.elapsed());
    sleep(Duration::from_secs(20)).await;
    assert!(rig.desktop.opened.lock().unwrap().is_empty(), "it was opened after the stop");
}

#[tokio::test(start_paused = true)]
async fn the_agent_cannot_switch_the_setting() {
    let mut rig = rig([vec![Say::Hang]]);
    rig.begin("go");
    rig.eventually("the model is asked", |r| r.requests() == 1).await;
    rig.core.send(Command::SetConfig { config: Box::new(config()) });
    assert!(rig.problem().await.contains("while the agent is working"));
}
