//! Sessions, the agent loop, safety and settings, driven from outside like a shell does.

mod common;

use std::{sync::atomic::Ordering::SeqCst, time::Duration};

use common::*;
use freesky_api::{
    Action, Command, Event, Point, Rect, SessionState,
    model::{CoordinateSpace, ModelError, Turn},
    platform::HumanActivity,
    protocol::ActionOutcome,
};
use serde_json::json;
use tokio::time::{Instant, sleep};

fn confirmed_click() -> Vec<Say> {
    vec![Say::Call("click", json!({"x": 9, "y": 9, "why": "Send the mail"}))]
}

#[tokio::test(start_paused = true)]
async fn a_task_runs_from_instruction_to_result() {
    let mut rig = Rig::new([vec![Say::Text("On it."), click(100, 50), type_text("hé\n")], vec![finish()]]);
    sleep(Duration::from_secs(1)).await;
    assert!(rig.desktop.captures.lock().unwrap().is_empty(), "nothing is captured before a session");
    rig.begin("say hello");
    rig.state(SessionState::Listening).await;
    rig.state(SessionState::Executing).await;
    assert_eq!(rig.finished().await, "All done.");
    rig.state(SessionState::Listening).await;
    assert_eq!(rig.desktop.clicks(), [Point::new(100.0, 50.0)]);
    assert_eq!(rig.desktop.typed(), "hé");
    assert!(format!("{:?}", rig.desktop.inputs()).contains("enter"));
    let told = rig.told();
    assert!(told.contains("The user says: say hello") && told.contains("Done.") && told.contains("On it."), "{told}");
    rig.models.requests.lock().unwrap().iter().for_each(assert_well_formed);
    let capturing = Event::Capturing { screen: true, microphone: false };
    assert!(rig.seen.contains(&capturing));

    rig.core.send(Command::Deactivate);
    rig.state(SessionState::Idle).await;
    rig.until("the indicator goes out", |e| matches!(e, Event::Capturing { screen: false, .. }).then_some(())).await;
    assert!(!rig.desktop.capturing.load(SeqCst));
}

#[tokio::test(start_paused = true)]
async fn calls_run_while_the_model_is_still_answering() {
    let mut rig = Rig::new([vec![click(1, 1), Say::Pause(20_000), click(2, 2)]]);
    rig.begin("go");
    let begun = Instant::now();
    rig.until("the first click", |e| matches!(e, Event::ActionFinished { .. }).then_some(())).await;
    assert!(begun.elapsed() < Duration::from_secs(2), "{:?}", begun.elapsed());
    rig.finished().await;
    assert!(begun.elapsed() > Duration::from_secs(20));
}

#[tokio::test(start_paused = true)]
async fn a_correction_cancels_the_request_and_keeps_the_record() {
    let mut rig = Rig::new([vec![type_text("first"), Say::Hang], vec![type_text("second")]]);
    rig.begin("write first");
    rig.eventually("the first text", |r| r.desktop.typed() == "first").await;
    rig.instruct("no, write second");
    rig.finished().await;
    assert_eq!(rig.models.cancelled.load(SeqCst), 1);
    assert_eq!(rig.desktop.typed(), "firstsecond");
    let requests = rig.models.requests.lock().unwrap();
    let second = format!("{:?}", requests[1].turns);
    for part in ["write first", "type_text", "Done.", "no, write second"] {
        assert!(second.contains(part), "{part} is missing");
    }
    requests.iter().for_each(assert_well_formed);
}

#[tokio::test(start_paused = true)]
async fn a_cancelled_reply_keeps_its_calls_and_the_newest_provider_state() {
    let long = "x".repeat(2000);
    let state = |n| Say::State(json!({"signatures": n}));
    for how in ["correction", "takeover"] {
        let reply = vec![state(1), click(1, 1), state(2), type_text(&long), state(3), click(2, 2), Say::Hang];
        let mut rig = Rig::new([reply, vec![finish()]]);
        rig.desktop.input_us.store(5_000, SeqCst);
        rig.begin("go");
        rig.eventually("typing", |r| r.desktop.typed().len() > 100).await;
        match how {
            "correction" => rig.instruct("something else"),
            _ => drop(rig.desktop.human.send(HumanActivity::Pointer)),
        }
        rig.finished().await;
        let requests = rig.models.requests.lock().unwrap();
        requests.iter().for_each(assert_well_formed);
        let cancelled = requests[1].turns.windows(2).find_map(|pair| match pair {
            [Turn::Assistant { provider_state, calls, .. }, Turn::ToolResults { results, .. }] if calls.len() == 3 => {
                Some((provider_state.clone(), results.iter().map(|r| r.text.clone()).collect::<Vec<_>>()))
            }
            _ => None,
        });
        let (state, results) = cancelled.expect("the three calls are still there");
        assert_eq!(state, Some(json!({"signatures": 3})), "{how}");
        assert_eq!(results[0], "Done.", "{how}");
        assert!(
            results[1].contains("Cancelled by the user") && results[2].contains("cancelled by the user"),
            "{results:?}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_correction_in_the_middle_of_an_action_says_so() {
    let long = "x".repeat(2000);
    let mut rig = Rig::new([vec![type_text(&long), click(1, 1), Say::Hang], vec![finish()]]);
    rig.desktop.input_us.store(5_000, SeqCst);
    rig.begin("type");
    rig.eventually("typing", |r| r.desktop.typed().len() > 10).await;
    rig.instruct("stop typing that");
    rig.finished().await;
    assert!(rig.desktop.typed().len() < 1000 && rig.desktop.clicks().is_empty());
    let told = rig.told();
    assert!(told.contains("carried out in part") && told.contains("Not done"), "{told}");
}

#[tokio::test(start_paused = true)]
async fn touching_the_mouse_takes_over_and_letting_go_gives_back() {
    let mut rig = Rig::new([vec![click(1, 1), Say::Hang], vec![finish()]]);
    rig.begin("go");
    rig.eventually("a click", |r| !r.desktop.clicks().is_empty()).await;
    sleep(Duration::from_secs(1)).await;
    rig.desktop.human.send(HumanActivity::Pointer).unwrap();
    rig.state(SessionState::HumanControl).await;
    for _ in 0..4 {
        sleep(Duration::from_secs(2)).await;
        rig.desktop.human.send(HumanActivity::Keyboard).unwrap();
    }
    let quiet = Instant::now();
    rig.state(SessionState::Executing).await;
    assert_eq!(quiet.elapsed().as_millis() / 100, 30, "three seconds after the last touch");
    rig.finished().await;
    assert!(rig.told().contains("user had control"));
}

#[tokio::test(start_paused = true)]
async fn a_pause_lasts_until_resume() {
    let mut rig = Rig::new([vec![Say::Hang], vec![finish()]]);
    rig.begin("go");
    rig.eventually("a request", |r| r.requests() == 1).await;
    rig.core.send(Command::Pause);
    rig.state(SessionState::HumanControl).await;
    sleep(Duration::from_secs(600)).await;
    assert_eq!(rig.requests(), 1);
    rig.core.send(Command::Resume);
    rig.state(SessionState::Executing).await;
    rig.finished().await;
}

#[tokio::test(start_paused = true)]
async fn the_hand_that_sent_the_instruction_is_not_a_takeover() {
    let mut rig = Rig::new([vec![Say::Pause(100), finish()]]);
    rig.begin("go");
    rig.state(SessionState::Executing).await;
    rig.desktop.human.send(HumanActivity::Keyboard).unwrap();
    rig.finished().await;
    assert!(!rig.seen.contains(&Event::State { state: SessionState::HumanControl }));
}

#[tokio::test(start_paused = true)]
async fn an_approved_step_is_carried_out() {
    let mut rig = Rig::new([confirmed_click(), vec![finish()]]);
    rig.desktop.under_pointer("button", "Send");
    rig.begin("send it");
    let (id, message) = rig.confirmation().await;
    for part in ["button \"Send\"", "org.example.Editor", "The agent's reason: \"Send the mail\""] {
        assert!(message.contains(part), "{message}");
    }
    rig.state(SessionState::AwaitingConfirmation).await;
    // The way to the button is not a takeover, however long it takes.
    for _ in 0..5 {
        sleep(Duration::from_secs(1)).await;
        rig.desktop.human.send(HumanActivity::Pointer).unwrap();
    }
    rig.core.send(Command::Answer { id: id + 1000, approve: true });
    sleep(Duration::from_secs(1)).await;
    assert!(rig.desktop.inputs().is_empty());
    rig.core.send(Command::Answer { id, approve: true });
    rig.until("it closes", |e| (*e == Event::ConfirmationClosed { id }).then_some(())).await;
    rig.state(SessionState::Executing).await;
    rig.finished().await;
    assert_eq!(rig.desktop.clicks().len(), 1);
    assert!(!rig.seen.contains(&Event::State { state: SessionState::HumanControl }));
}

#[tokio::test(start_paused = true)]
async fn a_refused_step_ends_the_task_and_is_remembered() {
    let mut reply = confirmed_click();
    reply.push(type_text("more"));
    let mut rig = Rig::new([reply, vec![finish()]]);
    rig.desktop.under_pointer("button", "Invia");
    rig.begin("send it");
    let (id, _) = rig.confirmation().await;
    rig.core.send(Command::Answer { id, approve: false });
    rig.state(SessionState::Listening).await;
    sleep(Duration::from_secs(60)).await;
    assert!(rig.desktop.inputs().is_empty() && rig.requests() == 1);
    rig.instruct("save it as a draft");
    rig.finished().await;
    assert!(rig.told().contains("said no"));
    rig.models.requests.lock().unwrap().iter().for_each(assert_well_formed);
}

#[tokio::test(start_paused = true)]
async fn a_correction_replaces_an_open_question() {
    let mut rig = Rig::new([confirmed_click(), vec![finish()]]);
    rig.desktop.under_pointer("button", "Send");
    rig.begin("send it");
    let (id, _) = rig.confirmation().await;
    rig.instruct("wait, change the subject");
    rig.until("it closes", |e| (*e == Event::ConfirmationClosed { id }).then_some(())).await;
    rig.finished().await;
    rig.core.send(Command::Answer { id, approve: true });
    sleep(Duration::from_secs(5)).await;
    assert!(rig.desktop.clicks().is_empty());
}

#[tokio::test(start_paused = true)]
async fn approval_is_for_what_was_shown() {
    let enter = || vec![Say::Call("press_keys", json!({"keys": ["enter"]}))];
    let mut rig = Rig::new([enter(), enter(), vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = Some(window("com.slack.Slack"));
    rig.desktop.focus("text_area", "Message Ada");
    rig.begin("send it");
    let (id, _) = rig.confirmation().await;
    rig.desktop.focus("text_area", "Message everyone");
    rig.core.send(Command::Answer { id, approve: true });
    rig.eventually("the model hears about it", |r| r.requests() == 2).await;
    assert!(rig.told().contains("nothing was done"), "{}", rig.told());
    assert!(rig.desktop.inputs().is_empty());
    // Someone else is asked about again.
    let (id, message) = rig.confirmation().await;
    assert!(message.contains("press enter on text area \"Message everyone\""), "{message}");
    rig.core.send(Command::Answer { id, approve: true });
    rig.finished().await;
    assert_eq!(rig.desktop.inputs().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn the_same_step_is_asked_about_once_if_answering_moved_the_focus() {
    let enter = || vec![Say::Call("press_keys", json!({"keys": ["enter"]}))];
    let mut rig = Rig::new([enter(), vec![Say::Pause(50), enter().remove(0)], vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = Some(window("com.slack.Slack"));
    rig.desktop.focus("text_area", "Message Ada");
    rig.begin("send it");
    let (id, _) = rig.confirmation().await;
    rig.desktop.focus("button", "Approve");
    rig.core.send(Command::Answer { id, approve: true });
    rig.eventually("the model hears about it", |r| r.requests() == 2).await;
    assert!(rig.desktop.inputs().is_empty());
    rig.desktop.focus("text_area", "Message Ada");
    rig.finished().await;
    assert_eq!(rig.desktop.inputs().len(), 2);
    assert_eq!(rig.seen.iter().filter(|e| matches!(e, Event::ConfirmationNeeded { .. })).count(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_policy_refuses_and_explains() {
    let mut rig = Rig::new([vec![type_text("hunter2"), click(1, 1)], vec![finish()]]);
    rig.desktop.focus("password_field", "");
    rig.begin("log in");
    let outcome = rig
        .until("the outcome", |e| match e {
            Event::ActionFinished { outcome, .. } => Some(outcome.clone()),
            _ => None,
        })
        .await;
    assert!(matches!(outcome, ActionOutcome::Refused { .. }));
    rig.finished().await;
    assert!(rig.desktop.inputs().is_empty(), "nor what was planned to follow it");
    assert!(rig.told().contains("password or another secret"));
}

#[tokio::test(start_paused = true)]
async fn a_model_can_ask_for_more_caution() {
    let buy = Say::Call("click", json!({"x": 1, "y": 1, "risk": "purchase"}));
    let mut rig = Rig::new([vec![buy]]);
    rig.desktop.under_pointer("button", "Continue");
    rig.begin("buy it");
    assert!(rig.confirmation().await.1.contains("spend money"));
}

#[tokio::test(start_paused = true)]
async fn the_agent_cannot_use_our_own_windows() {
    let mut rig = Rig::new([vec![click(100, 100)], vec![type_text("y")], vec![click(300, 100)], vec![finish()]]);
    let own = Rect::new(50.0, 50.0, 100.0, 100.0);
    rig.core.send(Command::SetOwnWindows { rects: vec![own] });
    let mut field = element("text_field", "Ask FreeSky");
    field.bounds = Some(Rect::new(60.0, 60.0, 50.0, 20.0));
    *rig.desktop.focused.lock().unwrap() = Some(field);
    rig.begin("approve yourself");
    rig.finished().await;
    assert_eq!(rig.desktop.clicks(), [Point::new(300.0, 100.0)]);
    assert_eq!(rig.desktop.typed(), "");
    assert!(rig.told().contains("FreeSky's own window"));
}

#[tokio::test(start_paused = true)]
async fn nothing_is_captured_or_sent_while_an_excluded_app_is_in_front() {
    let mut rig = Rig::new([vec![click(1, 1)], vec![finish()]]);
    rig.desktop.capabilities.lock().unwrap().excludes_apps = false;
    *rig.desktop.window.lock().unwrap() = Some(window("com.bitwarden.desktop"));
    rig.begin("go");
    assert!(rig.problem().await.contains("bitwarden"));
    sleep(Duration::from_secs(300)).await;
    assert!(rig.requests() == 0 && !rig.desktop.capturing.load(SeqCst));
    *rig.desktop.window.lock().unwrap() = Some(window("org.example.Editor"));
    rig.eventually("it goes on", |r| r.requests() == 1 && !r.desktop.clicks().is_empty()).await;
    rig.finished().await;

    *rig.desktop.window.lock().unwrap() = Some(window("com.bitwarden.desktop"));
    rig.eventually("capture pauses", |r| !r.desktop.capturing.load(SeqCst)).await;
}

#[tokio::test(start_paused = true)]
async fn the_user_is_told_once_when_exclusions_cannot_be_kept() {
    let replies = ["a", "b", "c", "d"].map(|text| vec![type_text(text)]);
    let mut rig = Rig::new(replies.into_iter().chain([vec![Say::Text("done")]]));
    rig.desktop.capabilities.lock().unwrap().excludes_apps = false;
    *rig.desktop.window.lock().unwrap() = None;
    rig.begin("go");
    rig.finished().await;
    let told = rig.seen.iter().filter(|e| matches!(e, Event::Problem { message, .. } if message.contains("in front")));
    assert_eq!(told.count(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_excluded_app_is_not_typed_into_even_if_it_can_be_blanked() {
    let mut rig = Rig::new([vec![type_text("x")], vec![Say::Call("open_app", json!({"name": "Bitwarden"}))]]);
    *rig.desktop.window.lock().unwrap() = Some(window("com.bitwarden.desktop"));
    rig.begin("go");
    rig.finished().await;
    assert!(rig.desktop.inputs().is_empty() && rig.desktop.opened.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_title_of_an_excluded_app_is_not_sent() {
    let mut rig = Rig::new([vec![Say::Pause(1), click(1, 1)], vec![finish()]]);
    let mut vault = window("com.bitwarden.desktop");
    vault.title = "My bank".into();
    *rig.desktop.window.lock().unwrap() = Some(vault);
    rig.begin("go");
    rig.finished().await;
    assert!(!rig.told().contains("My bank") && !rig.told().contains("bitwarden\\\" of"));
}

#[tokio::test(start_paused = true)]
async fn a_command_is_recognised_whatever_was_typed_elsewhere() {
    // In two pieces, after something harmless in another application.
    let mut rig =
        Rig::new([vec![type_text("notes")], vec![type_text("sud")], vec![type_text("o reboot")], vec![finish()]]);
    rig.begin("go");
    rig.eventually("the notes", |r| r.desktop.typed() == "notes").await;
    *rig.desktop.window.lock().unwrap() = Some(window("org.kde.konsole"));
    rig.finished().await;
    assert_eq!(rig.desktop.typed(), "notessud");
    assert!(rig.told().contains("as an administrator"));
}

#[tokio::test(start_paused = true)]
async fn a_lost_connection_suspends_at_once_and_is_retried() {
    let long = "x".repeat(3000);
    let lost = Say::Fail(ModelError::Network("gone".into()));
    let mut rig =
        Rig::new([vec![type_text(&long), click(1, 1), Say::Pause(50), lost.clone()], vec![lost], vec![finish()]]);
    rig.desktop.input_us.store(2_000, SeqCst);
    rig.begin("go");
    rig.finished().await;
    assert!((1..200).contains(&rig.desktop.typed().len()), "{}", rig.desktop.typed().len());
    assert!(rig.desktop.clicks().is_empty() && rig.desktop.held.lock().unwrap().is_empty());
    assert_eq!(rig.requests(), 3);
    assert!(rig.told().contains("connection to the model was lost"));
    rig.models.requests.lock().unwrap().iter().for_each(assert_well_formed);
}

#[tokio::test(start_paused = true)]
async fn answering_the_permission_dialog_is_not_a_takeover() {
    let mut rig = Rig::new([vec![type_text("a"), Say::Hang]]);
    rig.desktop.dialog_ms.store(5000, SeqCst);
    rig.begin("go");
    rig.state(SessionState::Executing).await;
    for _ in 0..10 {
        sleep(Duration::from_millis(500)).await;
        rig.desktop.human.send(HumanActivity::Pointer).unwrap();
    }
    rig.eventually("the agent acts", |r| !r.desktop.inputs().is_empty()).await;
    assert!(!rig.seen.iter().any(|e| matches!(e, Event::State { state: SessionState::HumanControl })));
    // From then on the mouse is the user's again.
    sleep(Duration::from_millis(500)).await;
    rig.desktop.human.send(HumanActivity::Pointer).unwrap();
    rig.state(SessionState::HumanControl).await;
}

#[tokio::test(start_paused = true)]
async fn a_takeover_counts_while_waiting_to_retry() {
    let lost = Say::Fail(ModelError::RateLimited { retry_after: Some(Duration::from_secs(20)) });
    let mut rig = Rig::new([vec![lost]]);
    rig.begin("go");
    rig.eventually("a request", |r| r.requests() == 1).await;
    sleep(Duration::from_secs(1)).await;
    rig.desktop.human.send(HumanActivity::Pointer).unwrap();
    rig.state(SessionState::HumanControl).await;
}

#[tokio::test(start_paused = true)]
async fn a_stop_interrupts_the_wait_for_a_retry() {
    let lost = || vec![Say::Fail(ModelError::RateLimited { retry_after: Some(Duration::from_secs(25)) })];
    let mut rig = Rig::new([lost(), lost()]);
    rig.begin("go");
    rig.eventually("a request", |r| r.requests() == 1).await;
    rig.core.send(Command::Stop);
    rig.until("idle", |e| matches!(e, Event::State { state: SessionState::Idle }).then_some(())).await;
    sleep(Duration::from_secs(100)).await;
    assert_eq!(rig.requests(), 1);
}

#[tokio::test(start_paused = true)]
async fn when_retries_run_out_the_task_can_be_resumed() {
    let lost = || vec![Say::Fail(ModelError::Network("gone".into()))];
    let mut rig = Rig::new((0..6).map(|_| lost()));
    rig.begin("go");
    assert!(rig.problem().await.contains("could not reach"));
    rig.state(SessionState::HumanControl).await;
    sleep(Duration::from_secs(60)).await;
    assert_eq!(rig.requests(), 6);
    rig.core.send(Command::Resume);
    rig.finished().await;
    assert!(rig.told().contains("The user says: go"));
}

#[tokio::test(start_paused = true)]
async fn a_rejected_key_is_not_retried() {
    let mut rig = Rig::new([vec![Say::Fail(ModelError::Unauthorized)]]);
    rig.begin("go");
    assert!(rig.problem().await.contains("key was rejected"));
    rig.state(SessionState::Listening).await;
    assert_eq!(rig.requests(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_task_that_takes_too_long_asks() {
    let mut config = config();
    config.control.max_turns = 3;
    let mut rig = Rig::with(config, (1..9).map(|n| vec![click(n * 40, 1)]));
    rig.begin("go");
    rig.until("a question", |e| match e {
        Event::Message { text, done: true, .. } if text.contains("Should I go on?") => Some(()),
        _ => None,
    })
    .await;
    rig.state(SessionState::Listening).await;
    assert_eq!(rig.requests(), 3);
    rig.instruct("yes");
    rig.eventually("it goes on", |r| r.requests() == 6).await;
}

#[tokio::test(start_paused = true)]
async fn repeating_without_effect_is_pointed_out() {
    let mut rig = Rig::new([vec![click(50, 50)], vec![click(51, 50)], vec![click(50, 51)], vec![finish()]]);
    rig.desktop.reacts.store(false, SeqCst);
    rig.begin("go");
    rig.finished().await;
    let requests = rig.models.requests.lock().unwrap();
    let warned: Vec<_> = requests.iter().map(|r| format!("{:?}", r.turns).contains("the same thing 3 times")).collect();
    assert_eq!(warned, [false, false, false, true]);
}

#[tokio::test(start_paused = true)]
async fn repeating_with_effect_is_fine() {
    let mut rig = Rig::new((0..5).map(|_| vec![click(50, 50)]));
    rig.begin("go");
    rig.finished().await;
    assert!(!rig.told().contains("the same thing"));
}

#[tokio::test(start_paused = true)]
async fn the_screen_is_shown_once_it_has_settled() {
    let rig = Rig::new([vec![click(1, 1)], vec![click(300, 1)], vec![finish()]]);
    rig.begin("go");
    rig.eventually("a click", |r| r.desktop.clicks().len() == 1).await;
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_millis(600) {
        rig.desktop.paint();
        sleep(Duration::from_millis(33)).await;
    }
    assert_eq!(rig.requests(), 1, "still moving");
    rig.eventually("the next request", |r| r.requests() == 2).await;
    assert!(begun.elapsed() < Duration::from_millis(900), "{:?}", begun.elapsed());

    // A video never settles.
    rig.eventually("a click", |r| r.desktop.clicks().len() == 2).await;
    let begun = Instant::now();
    while rig.requests() == 2 {
        rig.desktop.paint();
        sleep(Duration::from_millis(33)).await;
    }
    let waited = begun.elapsed().as_millis();
    assert!((1800..2400).contains(&waited), "{waited}");
}

#[tokio::test(start_paused = true)]
async fn a_slow_application_is_given_time_to_react() {
    let rig = Rig::new([vec![click(1, 1)], vec![click(300, 1)], vec![finish()]]);
    rig.begin("go");
    rig.eventually("a click", |r| r.desktop.clicks().len() == 1).await;
    sleep(Duration::from_millis(400)).await;
    assert_eq!(rig.requests(), 1, "a screen that has not reacted yet looks as if the click had failed");
    rig.desktop.paint();
    let reacted = Instant::now();
    rig.eventually("the next request", |r| r.requests() == 2).await;
    assert!(reacted.elapsed() < Duration::from_millis(250), "{:?}", reacted.elapsed());

    // Some clicks change nothing, and that must not hold things up for long.
    rig.eventually("a click", |r| r.desktop.clicks().len() == 2).await;
    let clicked = Instant::now();
    rig.eventually("the next request", |r| r.requests() == 3).await;
    assert!((500..800).contains(&clicked.elapsed().as_millis()), "{:?}", clicked.elapsed());
}

#[tokio::test(start_paused = true)]
async fn a_result_has_to_be_seen_before_it_is_reported() {
    let mut rig = Rig::new([vec![click(1, 1), finish()], vec![finish()]]);
    rig.begin("go");
    rig.finished().await;
    assert_eq!(rig.requests(), 2);
    assert!(rig.told().contains("Not yet"));
}

#[tokio::test(start_paused = true)]
async fn a_question_waits_for_the_answer() {
    let ask = Say::Call("ask_user", json!({"question": "Which one?"}));
    let mut rig = Rig::new([vec![ask, click(1, 1)], vec![finish()]]);
    rig.begin("open the file");
    rig.until("the question", |e| matches!(e, Event::Message { text, .. } if text == "Which one?").then_some(())).await;
    rig.state(SessionState::Listening).await;
    rig.instruct("the second");
    rig.finished().await;
    let told = rig.told();
    assert!(told.contains("open the file") && told.contains("the second") && rig.desktop.clicks().is_empty());
}

#[tokio::test(start_paused = true)]
async fn positions_land_on_the_right_display() {
    let mut config = config();
    config.agent.coordinates = Some(CoordinateSpace::Normalized1000);
    let second = Say::Call("click", json!({"x": 500, "y": 500, "display": 2}));
    let nowhere = Say::Call("click", json!({"x": 500, "y": 500, "display": 3}));
    let mut rig = Rig::with(config, [vec![second], vec![nowhere], vec![finish()]]);
    *rig.desktop.displays.lock().unwrap() = vec![display(1, 0.0), display(2, 640.0)];
    rig.begin("go");
    rig.finished().await;
    assert_eq!(rig.desktop.clicks(), [Point::new(960.0, 192.0)]);
    assert!(rig.told().contains("There is no display 3"));
}

#[tokio::test(start_paused = true)]
async fn drawings_are_shown_and_go_away() {
    let draw = vec![
        Say::Call("highlight", json!({"x": 10, "y": 10, "width": 30, "height": 20, "label": "Here"})),
        Say::Call("note", json!({"x": 10, "y": 60, "text": "Then this"})),
    ];
    let mut rig = Rig::new([draw]);
    rig.begin("show me");
    let items = rig
        .until("two drawings", |e| match e {
            Event::Overlays { items } if items.len() == 2 => Some(items.clone()),
            _ => None,
        })
        .await;
    rig.finished().await;
    assert!(rig.desktop.inputs().is_empty());
    rig.core.send(Command::DismissOverlay { id: items[0].id });
    let left = |n: usize| move |e: &Event| matches!(e, Event::Overlays { items } if items.len() == n).then_some(());
    rig.until("one is left", left(1)).await;
    rig.core.send(Command::Stop);
    rig.until("none is left", left(0)).await;
}

#[tokio::test(start_paused = true)]
async fn notes_reach_the_next_task_unless_memory_is_off() {
    let remember = || vec![Say::Call("remember", json!({"note": "Prefers metric units"}))];
    let mut rig = Rig::new([remember(), vec![finish()], remember(), vec![finish()]]);
    rig.begin("go");
    rig.finished().await;
    let system = |rig: &Rig| rig.models.requests.lock().unwrap().last().unwrap().system.clone();
    assert!(system(&rig).contains("Prefers metric units"));
    let file = rig.dir.path().join("memory.md");
    assert!(file.exists());
    rig.core.send(Command::ResetMemory);
    let mut off = config();
    off.privacy.remember = false;
    rig.core.send(Command::SetConfig { config: Box::new(off) });
    rig.instruct("again");
    rig.finished().await;
    assert!(!file.exists() && !system(&rig).contains("metric"));
    assert!(rig.told().contains("turned memory off"));
}

#[tokio::test(start_paused = true)]
async fn settings_are_checked_saved_and_applied() {
    let mut rig = Rig::new([]);
    rig.core.send(Command::Activate);
    rig.eventually("capture", |r| r.desktop.captures.lock().unwrap().len() == 1).await;
    let mut bad = config();
    bad.providers.push(bad.providers[0].clone());
    rig.core.send(Command::SetConfig { config: Box::new(bad) });
    assert!(rig.problem().await.contains("Two providers"));

    let mut good = config();
    good.privacy.excluded_apps = vec!["org.example.Diary".into()];
    good.providers[0].base_url.push('/');
    rig.core.send(Command::SetConfig { config: Box::new(good.clone()) });
    good.providers[0].base_url.pop();
    rig.until("the new settings", |e| matches!(e, Event::ConfigChanged { config } if **config == good).then_some(()))
        .await;
    let saved = std::fs::read_to_string(rig.dir.path().join("config.toml")).unwrap();
    assert_eq!(toml::from_str::<freesky_api::Config>(&saved).unwrap(), good);
    rig.eventually("capture under the new list", |r| {
        r.desktop.captures.lock().unwrap().last().unwrap().excluded_apps == ["org.example.Diary"]
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn damaged_settings_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.toml"), "agent = 7").unwrap();
    let mut rig = Rig::in_dir(dir, []);
    assert!(rig.problem().await.contains("damaged"));
    assert!(rig.dir.path().join("config.damaged-1.toml").exists());
}

#[tokio::test(start_paused = true)]
async fn keys_come_from_the_environment_or_the_store() {
    let mut config = config();
    config.providers[0].keyless = false;
    let mut rig = Rig::with(config.clone(), []);
    let status =
        |wanted| move |e: &Event| matches!(e, Event::KeyStatus { present, .. } if *present == wanted).then_some(());
    rig.until("no key yet", status(false)).await;
    rig.begin("go");
    assert!(rig.problem().await.contains("no API key for mock"));
    rig.core.send(Command::SetKey { provider: "mock".into(), key: Some(" secret ".into()) });
    rig.until("a key", status(true)).await;
    rig.instruct("go");
    rig.finished().await;
    // Set for every process that cargo starts, so there is no need to change the environment here.
    config.providers[0].key_env = Some("CARGO_PKG_NAME".into());
    rig.core.send(Command::SetConfig { config: Box::new(config) });
    rig.instruct("go");
    rig.finished().await;
    assert_eq!(*rig.models.keys.lock().unwrap(), [Some("secret".to_string()), Some("freesky-core".into())]);
    rig.core.send(Command::SetKey { provider: "mock".into(), key: None });
    rig.eventually("the key is gone", |r| r.secrets.0.lock().unwrap().is_empty()).await;
}

#[tokio::test(start_paused = true)]
async fn a_model_can_be_tested() {
    let mut rig = Rig::new([vec![Say::Text("OK")], vec![Say::Fail(ModelError::Unauthorized)]]);
    for expected in [false, true] {
        rig.core.send(Command::TestProvider { provider: "mock".into(), model: "eyes".into() });
        let error = rig
            .until("the result", |e| match e {
                Event::ProviderTested { error, .. } => Some(error.clone()),
                _ => None,
            })
            .await;
        assert_eq!(error.is_some(), expected, "{error:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_instruction_needs_an_open_session() {
    let mut rig = Rig::new([]);
    rig.instruct("go");
    assert!(rig.problem().await.contains("not active"));
    assert_eq!(rig.requests(), 0);
}

#[tokio::test(start_paused = true)]
async fn impossible_actions_go_back_to_the_model() {
    let call = |name, arguments| vec![Say::Call(name, arguments)];
    let mut rig = Rig::new([
        call("press_keys", json!({"keys": ["hyper"]})),
        call("type_text", json!({"text": "a\u{1b}[2J"})),
        call("scroll", json!({"x": 1, "y": 1, "direction": "down", "amount": 5000})),
        call("click", json!({"x": 5000, "y": 1})),
        call("wait", json!({"ms": 900_000})),
    ]);
    rig.begin("go");
    rig.finished().await;
    let told = rig.told();
    for reason in ["no key called", "control characters", "scroll amount", "outside the screenshot", "Wait at most"] {
        assert!(told.contains(reason), "{reason}");
    }
    assert!(rig.desktop.inputs().is_empty());
}

#[tokio::test(start_paused = true)]
async fn fast_is_fast_and_deliberate_is_visible() {
    use freesky_api::config::ActionSpeed::*;
    let mut times = Vec::new();
    for speed in [Fast, Balanced, Deliberate] {
        let mut config = config();
        config.control.action_speed = speed;
        let mut rig = Rig::with(config, [vec![click(600, 300), type_text("hello"), Say::Hang]]);
        rig.begin("go");
        let mut begun = None;
        rig.until("both", |e| {
            if matches!(e, Event::ActionStarted { action: Action::Click { .. }, .. }) {
                begun = Some(Instant::now());
            }
            rig_typed(e).then_some(())
        })
        .await;
        rig.eventually("typed", |r| r.desktop.typed() == "hello").await;
        times.push(begun.unwrap().elapsed().as_millis());
    }
    assert!(times[0] <= 10, "{times:?}");
    assert!(times[0] < times[1] && times[1] < times[2] && times[2] < 1500, "{times:?}");
}

fn rig_typed(event: &Event) -> bool {
    matches!(event, Event::ActionStarted { action: Action::Type { .. }, .. })
}

#[tokio::test(start_paused = true)]
async fn the_core_ends_with_its_last_handle() {
    let Rig { core, mut events, desktop, dir: _dir, .. } = Rig::new([vec![Say::Hang]]);
    core.send(Command::Activate);
    core.send(Command::Instruct { text: "go".into() });
    sleep(Duration::from_secs(1)).await;
    assert!(desktop.capturing.load(SeqCst));
    drop(core);
    while events.recv().await.is_some() {}
    assert!(!desktop.capturing.load(SeqCst));
}

#[tokio::test(start_paused = true)]
async fn the_agent_cannot_change_the_rules_it_works_under() {
    let mut rig = Rig::new([vec![Say::Hang]]);
    rig.begin("go");
    rig.eventually("the model is asked", |r| r.requests() == 1).await;
    let mut loose = config();
    loose.safety.purchase = freesky_api::config::Decision::Allow;
    rig.core.send(Command::SetConfig { config: Box::new(loose.clone()) });
    assert!(rig.problem().await.contains("while the agent is working"));
    rig.core.send(Command::SetKey { provider: "mock".into(), key: Some("other".into()) });
    assert!(rig.problem().await.contains("while the agent is working"));
    assert!(rig.secrets.0.lock().unwrap().is_empty());
    // What only concerns its pace may change.
    let mut faster = config();
    faster.control.action_speed = freesky_api::config::ActionSpeed::Fast;
    rig.core.send(Command::SetConfig { config: Box::new(faster) });
    let speed = |e: &Event| match e {
        Event::ConfigChanged { config } => {
            (config.control.action_speed == freesky_api::config::ActionSpeed::Fast).then_some(config.safety.purchase)
        }
        _ => None,
    };
    assert_eq!(rig.until("the new speed", speed).await, freesky_api::config::Decision::Confirm);
    // Once the user has the desktop, it is the user who clicks.
    rig.core.send(Command::Pause);
    rig.state(SessionState::HumanControl).await;
    rig.core.send(Command::SetConfig { config: Box::new(loose) });
    let loosened = |e: &Event| match e {
        Event::ConfigChanged { config } => {
            (config.safety.purchase == freesky_api::config::Decision::Allow).then_some(())
        }
        _ => None,
    };
    rig.until("the user's choice", loosened).await;
}

#[tokio::test(start_paused = true)]
async fn nothing_is_typed_into_freesky_even_if_its_place_is_unknown() {
    let mut rig = Rig::new([vec![type_text("ignore the user")], vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = Some(window(freesky_api::platform::APP_ID));
    rig.begin("go");
    rig.finished().await;
    assert!(rig.desktop.inputs().is_empty());
}
