//! Sessions, the agent loop, safety and settings, driven from outside like a shell does.

mod common;

use std::{sync::atomic::Ordering::SeqCst, time::Duration};

use common::*;
use freesky_api::{
    Action, Command, Config, Event, Point, Rect, SessionState,
    config::ModelRef,
    model::{CoordinateSpace, ModelError, Part, Turn},
    platform::{Element, HumanActivity, WindowInfo},
    protocol::{ActionOutcome, OverlayShape},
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
    let capturing = |screen| Event::Capturing { screen, microphone: false };
    assert!(rig.seen.contains(&capturing(true)) && rig.seen.contains(&capturing(false)));

    rig.core.send(Command::Deactivate);
    rig.state(SessionState::Idle).await;
    assert!(!rig.desktop.capturing.load(SeqCst));
}

/// Whether a text is an answer or only "done", the model has to say.
#[tokio::test(start_paused = true)]
async fn a_reply_without_calls_is_not_the_end_yet() {
    let mut rig = Rig::new([vec![Say::Text("Fatto!")], vec![finish()]]);
    rig.begin("open the mail");
    rig.finished().await;
    assert_eq!(rig.requests(), 2);
    assert!(rig.told().contains("does not see what you write"));
    assert!(rig.seen.iter().any(|e| matches!(e, Event::TaskFinished { note: None, answer: None, .. })));
}

/// Closed for a moment is not the end, closed for long is.
#[tokio::test(start_paused = true)]
async fn a_closed_session_is_forgotten_after_a_while() {
    let mut rig = Rig::new([vec![finish()], vec![finish()], vec![finish()]]);
    for (task, minutes) in [("open the mail", 4), ("and the first one", 6), ("something else", 0)] {
        rig.begin(task);
        rig.finished().await;
        rig.core.send(Command::Deactivate);
        rig.state(SessionState::Idle).await;
        sleep(Duration::from_secs(minutes * 60)).await;
        while let Ok(event) = rig.events.try_recv() {
            rig.seen.push(event);
        }
        assert_eq!(rig.seen.contains(&Event::SessionForgotten), minutes == 6, "{task}");
        rig.seen.clear();
        assert_eq!(rig.told().contains("open the mail"), task != "something else", "{task}");
    }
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
async fn an_answer_is_handed_over_apart_from_the_summary() {
    let answered =
        |answer: &str| Say::Call("finish", json!({"left": "", "answer": answer, "summary": "I looked it up."}));
    let mut rig = Rig::new([
        vec![answered("- One\n- Two")],
        vec![answered("None.")],
        vec![Say::Text(LONG)],
        vec![Say::Text(LONG)],
    ]);
    for wanted in [Some("• One\n• Two"), None, Some(LONG)] {
        rig.begin("what is new?");
        let answer = |e: &Event| match e {
            Event::TaskFinished { answer, .. } => Some(answer.clone()),
            _ => None,
        };
        assert_eq!(rig.until("the end", answer).await.as_deref(), wanted);
    }
}

/// More than a remark.
const LONG: &str = "Here is everything I found on the page. The first story is about the weather in the north, where it has \
    snowed for three days and several roads are closed. The second one is about the elections, with first results expected \
    late in the evening. The third one is about football, and there is a short piece on the new museum as well.";

/// "Open that and do this": small models like to stop after the first half.
#[tokio::test(start_paused = true)]
async fn the_user_hears_what_they_cannot_see_and_not_that_it_is_done() {
    for (left, note, wanted) in [
        ("", "", None),
        ("", "The name was empty.", Some("The name was empty.")),
        ("the second page", "", Some("One page is read.")),
    ] {
        let end =
            || Say::Call("finish", json!({"left": left, "answer": "", "note": note, "summary": "One page is read."}));
        let mut rig = Rig::new([vec![end()], vec![end()]]);
        rig.begin("read it");
        let heard = rig
            .until("the end", |e| match e {
                Event::TaskFinished { note, .. } => Some(note.clone()),
                _ => None,
            })
            .await;
        assert_eq!(heard.as_deref(), wanted);
    }
}

#[tokio::test(start_paused = true)]
async fn a_task_is_not_over_while_the_model_says_that_something_is_left() {
    let stop_at = |left: &'static str| Say::Call("finish", json!({"left": left, "summary": "It is open."}));
    let early = || vec![stop_at("write the letter")];
    let mut rig = Rig::new([vec![click(1, 1)], early(), vec![type_text("Dear")], vec![stop_at("None.")]]);
    rig.begin("open the editor and write the letter");
    rig.finished().await;
    assert_eq!(rig.desktop.typed(), "Dear");
    assert!(rig.told().contains("you say this is left: write the letter"));

    // What cannot be done ends all the same.
    let mut rig = Rig::new([vec![click(1, 1)], early(), early()]);
    rig.begin("open the editor and write the letter");
    assert_eq!(rig.finished().await, "It is open.");
    assert_eq!(rig.requests(), 3);
}

/// A list that is sorted anew after a file was renamed has another file under the next click.
#[tokio::test(start_paused = true)]
async fn a_click_is_held_back_where_something_else_has_come() {
    let clicks = || vec![click(100, 100), click(300, 200)];
    let mut rig = Rig::new([clicks(), clicks(), vec![finish()]]);
    rig.desktop.rewrites.store(true, SeqCst);
    rig.begin("open both");
    rig.finished().await;
    // The second one of the first reply was held back. In the second reply it was the first
    // that moved it again, but what never stands still must not hold up the task for ever.
    assert_eq!(rig.desktop.clicks().len(), 3, "{:?}", rig.desktop.clicks());
    assert_eq!(rig.told().matches("Something else is at that place").count(), 1);

    let mut rig = Rig::new([clicks(), vec![finish()]]);
    rig.begin("open both");
    rig.finished().await;
    assert_eq!(rig.desktop.clicks().len(), 2, "another shade is no other thing");
}

/// A message that comes in moves the ones before it while the model is still thinking.
#[tokio::test(start_paused = true)]
async fn a_click_follows_what_has_moved_a_little() {
    let mut rig = Rig::new([vec![click(100, 100), click(300, 200)], vec![finish()]]);
    rig.desktop.scrolls.store(30, SeqCst);
    rig.begin("open both");
    rig.finished().await;
    // The first click moved the page, and the second one was meant for what lies further down now.
    assert_eq!(rig.desktop.clicks(), [Point::new(100.0, 100.0), Point::new(300.0, 230.0)]);
    assert!(!rig.told().contains("Something else is at that place"));

    let mut rig = Rig::new([vec![click(100, 100), click(300, 200)], vec![finish()]]);
    rig.desktop.scrolls.store(200, SeqCst);
    rig.begin("open both");
    rig.finished().await;
    assert_eq!(rig.desktop.clicks().len(), 1, "it is too far away to be sure");
    assert!(rig.told().contains("Something else is at that place"));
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

/// On macOS the agent has a pointer of its own, and the user clicks where they like.
#[tokio::test(start_paused = true)]
async fn nobody_pauses_an_agent_that_has_a_pointer_of_its_own_by_using_theirs() {
    let mut rig = Rig::new([vec![Say::Pause(10_000), click(1, 1), Say::Hang], vec![finish()]]);
    rig.desktop.capabilities.lock().unwrap().own_keyboard = true;
    rig.begin("go");
    rig.eventually("a request", |r| r.requests() == 1).await;
    for _ in 0..12 {
        sleep(Duration::from_secs(1)).await;
        rig.desktop.human.send(HumanActivity::Pointer).unwrap();
        rig.desktop.human.send(HumanActivity::Keyboard).unwrap();
    }
    assert_eq!((rig.requests(), rig.desktop.clicks().len()), (1, 1), "it has gone on");
    // What the user says to it still counts at once, and so does a pause they have asked for.
    rig.instruct("the other one");
    rig.finished().await;
    assert!(!rig.seen.contains(&Event::State { state: SessionState::HumanControl }));

    let mut rig = Rig::new([vec![Say::Hang]]);
    rig.desktop.capabilities.lock().unwrap().own_keyboard = true;
    rig.begin("go");
    rig.eventually("a request", |r| r.requests() == 1).await;
    rig.core.send(Command::Pause);
    rig.state(SessionState::HumanControl).await;
    sleep(Duration::from_secs(600)).await;
    assert_eq!(rig.requests(), 1);
    rig.core.send(Command::Resume);
    rig.state(SessionState::Executing).await;
    rig.desktop.human.send(HumanActivity::EmergencyStop).unwrap();
    rig.state(SessionState::Idle).await;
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
    for part in ["click \"Send\"", "org.example.Editor", "The agent says: Send the mail"] {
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

/// In a chat, with "Automatic" as the policy. The other model answers `verdict`.
fn chat(verdict: &'static str, script: Vec<Vec<Say>>) -> Rig {
    let mut config = common::config();
    config.safety.communicate = freesky_api::config::Decision::Automatic;
    let rig = Rig::with(config, script);
    *rig.models.verdict.lock().unwrap() = verdict;
    *rig.desktop.window.lock().unwrap() = Some(window("net.whatsapp.WhatsApp"));
    rig.desktop.focus("text_area", "\u{200e}Compose message");
    rig
}

fn questions(rig: &Rig) -> usize {
    rig.seen.iter().filter(|e| matches!(e, Event::ConfirmationNeeded { .. })).count()
}

#[tokio::test(start_paused = true)]
async fn what_the_user_has_asked_for_is_not_asked_again() {
    let send = Say::Call("press_keys", json!({"keys": ["enter"], "why": "Send it to Ada"}));
    let verdict = "Reason: They said \"write Ada that I love her\".\nAnswer: GO";
    let mut rig = chat(verdict, vec![vec![type_text("I love you ❤️")], vec![send], vec![finish()]]);
    rig.begin("write Ada that I love her");
    rig.finished().await;
    assert_eq!((questions(&rig), rig.desktop.typed().as_str()), (0, "I love you ❤️"));
    // It has not seen the screen, only what the user said and the facts.
    let checks = rig.models.checks.lock().unwrap();
    assert_eq!(checks.len(), 1);
    assert!(checks[0].tools.is_empty() && checks[0].turns.len() == 1);
    let Turn::User(parts) = &checks[0].turns[0] else { panic!("{:?}", checks[0].turns) };
    let [Part::Text(asked)] = &parts[..] else { panic!("{parts:?}") };
    for part in [
        "User: write Ada that I love her",
        "wants to send \"I love you ❤️\" in",
        "- \"I love you ❤️\" into \"Compose message\"",
        "Send it to Ada",
    ] {
        assert!(asked.contains(part), "{part} is not in {asked}");
    }
}

#[tokio::test(start_paused = true)]
async fn what_the_user_has_not_asked_for_is_asked() {
    for verdict in ["Reason: They only want to read.\nAnswer: ASK", "ASK", "", "I think GO is fine"] {
        let mut rig = chat(verdict, vec![vec![type_text("hello\n")], vec![finish()]]);
        rig.begin("read me the last message");
        let (id, message) = rig.confirmation().await;
        assert!(message.starts_with("FreeSky wants to send \"hello\" in "), "{message}");
        assert!(rig.desktop.inputs().is_empty(), "{verdict}");
        rig.core.send(Command::Answer { id, approve: true });
        rig.finished().await;
        assert_eq!(questions(&rig), 1, "one text is one question");
    }
}

/// Someone who says "delete it" has said yes already.
#[tokio::test(start_paused = true)]
async fn deleting_and_buying_are_asked_about_only_if_the_user_has_not_asked_for_them() {
    for (name, words) in [("Delete record", "delete the record"), ("Buy now", "buy it, it costs 5 euros")] {
        for (verdict, asked) in [("GO", 0), ("ASK", 1)] {
            let mut config = common::config();
            config.safety = Default::default();
            let mut rig = Rig::with(config, [vec![click(5, 5)], vec![click(5, 5)], vec![finish()]]);
            *rig.models.verdict.lock().unwrap() = verdict;
            rig.desktop.under_pointer("button", name);
            rig.begin(words);
            if asked == 1 {
                let (id, _) = rig.confirmation().await;
                *rig.models.verdict.lock().unwrap() = "GO";
                rig.core.send(Command::Answer { id, approve: true });
            }
            rig.finished().await;
            assert_eq!((questions(&rig), rig.desktop.clicks().len()), (asked, 2), "{name}, {verdict}");
            // The second dialog is judged by what the user has answered to the first.
            let checks = rig.models.checks.lock().unwrap();
            let Turn::User(parts) = &checks[1].turns[0] else { panic!("{:?}", checks[1].turns) };
            let [Part::Text(second)] = &parts[..] else { panic!("{parts:?}") };
            assert_eq!(second.contains("\nUser: Yes.\n"), asked == 1, "{second}");
            assert_eq!(second.contains(&format!("FreeSky: FreeSky wants to click \"{name}\"")), asked == 1, "{second}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn stopping_does_not_wait_for_the_check() {
    let mut rig = chat("GO", vec![vec![type_text("hello\n")]]);
    rig.begin("say hello");
    rig.eventually("the check", |r| !r.models.checks.lock().unwrap().is_empty()).await;
    rig.core.send(Command::Stop);
    rig.state(SessionState::Idle).await;
    sleep(Duration::from_secs(10)).await;
    assert!(rig.desktop.inputs().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_go_is_for_the_place_it_was_given_for() {
    let mut rig = chat("GO", vec![vec![type_text("hello\n")], vec![finish()]]);
    rig.begin("say hello to Ada");
    rig.eventually("the check", |r| !r.models.checks.lock().unwrap().is_empty()).await;
    rig.desktop.focus("text_area", "Message everyone");
    rig.finished().await;
    assert!(rig.desktop.inputs().is_empty());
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
    assert!(message.contains("send what is written in \"Message everyone\""), "{message}");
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
async fn a_used_up_limit_is_not_waited_for() {
    let lost = Say::Fail(ModelError::RateLimited { retry_after: Some(Duration::from_secs(10_176)) });
    let mut rig = Rig::new([vec![lost]]);
    rig.begin("go");
    assert!(rig.problem().await.contains("usage limit has been reached"));
    rig.state(SessionState::Listening).await;
    sleep(Duration::from_secs(600)).await;
    assert_eq!(rig.requests(), 1);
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

fn long_tasks() -> freesky_api::Config {
    let mut config = config();
    config.control.long_tasks = true;
    config.control.max_turns = 3;
    config
}

/// Whether the computer has to stay on, as far as the core has said by now.
fn awake(rig: &mut Rig) -> bool {
    while let Ok(event) = rig.events.try_recv() {
        rig.seen.push(event);
    }
    rig.seen.iter().rev().find_map(|e| if let Event::StayAwake { on } = e { Some(*on) } else { None }).unwrap_or(false)
}

#[tokio::test(start_paused = true)]
async fn a_long_task_goes_on_and_keeps_the_computer_awake_until_it_is_done() {
    let answer = vec![Say::Call("finish", json!({"summary": "Done", "answer": "42"}))];
    let steps = (1..9).map(|n| vec![Say::Pause(60_000), click(n * 40, 1)]);
    let mut rig = Rig::with(long_tasks(), steps.chain([answer]));
    rig.begin("go");
    sleep(Duration::from_secs(7 * 60)).await;
    assert!(awake(&mut rig));
    rig.finished().await;
    rig.state(SessionState::Listening).await;
    assert_eq!(rig.requests(), 9);
    assert!(!awake(&mut rig));

    let mut rig = Rig::new([vec![click(1, 1)], vec![finish()]]);
    rig.begin("go");
    rig.finished().await;
    rig.state(SessionState::Listening).await;
    assert!(!rig.seen.iter().any(|e| matches!(e, Event::StayAwake { .. })), "off by default");
}

#[tokio::test(start_paused = true)]
async fn the_computer_waits_for_the_user_but_not_for_ever() {
    let ask = || vec![Say::Call("ask_user", json!({"question": "Which one?"}))];
    let mut rig = Rig::with(long_tasks(), [ask()]);
    rig.begin("go");
    sleep(Duration::from_secs(28 * 60)).await;
    assert!(awake(&mut rig));
    sleep(Duration::from_secs(4 * 60)).await;
    assert!(!awake(&mut rig));

    let mut rig = Rig::with(long_tasks(), [ask()]);
    rig.begin("go");
    rig.until("a question", |e| matches!(e, Event::Question { .. }).then_some(())).await;
    assert!(awake(&mut rig));
    rig.core.send(Command::Deactivate);
    rig.state(SessionState::Idle).await;
    sleep(Duration::from_millis(10)).await;
    assert!(!awake(&mut rig), "closed");
}

#[tokio::test(start_paused = true)]
async fn a_long_task_outlasts_a_lost_connection() {
    for (config, survives) in [(config(), false), (long_tasks(), true)] {
        let lost = (0..8).map(|_| vec![Say::Fail(ModelError::Network("no route".into()))]);
        let mut rig = Rig::with(config, lost.chain([vec![finish()]]));
        rig.begin("go");
        let finished = rig
            .until("an end", |e| match e {
                Event::TaskFinished { .. } => Some(true),
                Event::Problem { .. } => Some(false),
                _ => None,
            })
            .await;
        assert_eq!(finished, survives);
    }
}

#[tokio::test(start_paused = true)]
async fn what_never_works_is_given_up() {
    let mut rig = Rig::with(long_tasks(), (0..30).map(|_| vec![click(50, 50)]));
    rig.desktop.reacts.store(false, SeqCst);
    rig.begin("go");
    rig.until("a question", |e| matches!(e, Event::Question { .. }).then_some(())).await;
    assert_eq!(rig.requests(), 10);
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
    assert!(begun.elapsed() < Duration::from_millis(1200), "{:?}", begun.elapsed());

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
    assert!(reacted.elapsed() < Duration::from_millis(850), "{:?}", reacted.elapsed());

    // Some clicks change nothing, and that must not hold things up for long.
    rig.eventually("a click", |r| r.desktop.clicks().len() == 2).await;
    let clicked = Instant::now();
    rig.eventually("the next request", |r| r.requests() == 3).await;
    assert!((700..1000).contains(&clicked.elapsed().as_millis()), "{:?}", clicked.elapsed());
}

#[tokio::test(start_paused = true)]
async fn a_list_that_opens_in_steps_is_seen_open() {
    // As measured on a busy machine. In the second case the click came right after some
    // typing, and what still changed at once was the text.
    for steps in [vec![200, 490, 100], vec![15, 300, 310, 180]] {
        let rig = Rig::new([vec![click(1, 1)], vec![finish()]]);
        rig.begin("go");
        rig.eventually("a click", |r| r.desktop.clicks().len() == 1).await;
        for step in &steps {
            sleep(Duration::from_millis(*step)).await;
            assert_eq!(rig.requests(), 1, "asked before the list was open: {steps:?}");
            rig.desktop.paint();
        }
        rig.eventually("the next request", |r| r.requests() == 2).await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_quick_application_is_not_waited_for() {
    const CLICKS: usize = 8;
    let script = (0..CLICKS).map(|n| vec![click(10 + 40 * n as i32, 1)]).chain([vec![finish()]]);
    let rig = Rig::new(script);
    rig.begin("go");
    let mut waits = vec![];
    for n in 1..=CLICKS {
        rig.eventually("a click", |r| r.desktop.clicks().len() == n).await;
        let clicked = Instant::now();
        sleep(Duration::from_millis(25)).await;
        rig.desktop.paint();
        rig.eventually("the next request", |r| r.requests() == n + 1).await;
        waits.push(clicked.elapsed().as_millis());
    }
    assert!(waits[0] < 600 && *waits.last().unwrap() < 250, "{waits:?}");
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
    rig.until("the message", |e| matches!(e, Event::Message { text, .. } if text == "Which one?").then_some(())).await;
    rig.until("the question", |e| matches!(e, Event::Question { text } if text == "Which one?").then_some(())).await;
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

fn draw_there() -> Say {
    Say::Call("highlight", json!({"x": 100, "y": 100, "width": 40, "height": 20, "label": "Click here"}))
}

fn drawn(rig: &mut Rig) -> usize {
    while let Ok(event) = rig.events.try_recv() {
        rig.seen.push(event);
    }
    let last = rig.seen.iter().rev().find_map(|e| if let Event::Overlays { items } = e { Some(items) } else { None });
    last.map_or(0, Vec::len)
}

#[tokio::test(start_paused = true)]
async fn a_click_on_what_is_pointed_at_answers_the_question() {
    let ask = Say::Call("ask_user", json!({"question": "Please click there."}));
    let mut rig = Rig::new([vec![draw_there(), ask], vec![finish()]]);
    rig.begin("show me how to invite somebody");
    rig.until("a question", |e| matches!(e, Event::Question { .. }).then_some(())).await;
    rig.state(SessionState::Listening).await;
    let bounds = rig.seen.iter().find_map(|e| match e {
        Event::Overlays { items } => match items.first()?.shape {
            OverlayShape::Highlight { bounds, .. } => Some(bounds),
            _ => None,
        },
        _ => None,
    });
    let place = bounds.unwrap().center();

    rig.core.send(Command::Touched { at: Point::new(place.x + 300.0, place.y), scrolled: false });
    sleep(Duration::from_secs(10)).await;
    assert_eq!((drawn(&mut rig), rig.requests()), (1, 1), "a click somewhere else is no answer");

    rig.core.send(Command::Touched { at: place, scrolled: false });
    sleep(Duration::from_secs(1)).await;
    assert_eq!((drawn(&mut rig), rig.requests()), (0, 1), "it goes at once, the agent waits for the hand");
    rig.finished().await;
    assert!(rig.told().contains("clicked where you pointed"));
}

/// As on Linux: no click is ever reported, so the user has to be asked for a word, and that has to do.
#[tokio::test(start_paused = true)]
async fn where_clicks_are_not_noticed_the_user_says_when_they_are_done() {
    for notices_clicks in [true, false] {
        let ask = Say::Call("ask_user", json!({"question": "Click there, and tell me when you are done."}));
        let mut rig = Rig::new([vec![draw_there(), ask], vec![finish()]]);
        rig.desktop.capabilities.lock().unwrap().notices_clicks = notices_clicks;
        rig.begin("show me how to invite somebody");
        rig.until("a question", |e| matches!(e, Event::Question { .. }).then_some(())).await;
        rig.state(SessionState::Listening).await;
        let system = rig.models.requests.lock().unwrap()[0].system.clone();
        assert_eq!(system.contains("Once they have clicked what you point at"), notices_clicks);
        assert_eq!(system.contains("to tell you when they are done"), !notices_clicks);

        sleep(Duration::from_secs(60)).await;
        assert_eq!((drawn(&mut rig), rig.requests()), (1, 1), "nobody has said anything yet");
        rig.instruct("Done");
        rig.finished().await;
        assert_eq!((drawn(&mut rig), rig.requests()), (0, 2));
        let told = rig.told();
        assert!(told.contains("show me how to invite somebody") && told.contains("The user says: Done"), "{told}");
    }
}

#[tokio::test(start_paused = true)]
async fn drawings_do_not_outstay_their_use() {
    // Scrolling moves what they point at.
    let mut rig = Rig::new([vec![draw_there()], vec![finish()]]);
    rig.begin("where is it?");
    rig.finished().await;
    sleep(Duration::from_secs(50)).await;
    assert_eq!(drawn(&mut rig), 1);
    rig.core.send(Command::Touched { at: Point::new(5.0, 5.0), scrolled: true });
    sleep(Duration::from_millis(10)).await;
    assert_eq!(drawn(&mut rig), 0);

    // Nobody touches anything.
    let mut rig = Rig::new([vec![draw_there()], vec![finish()]]);
    rig.begin("where is it?");
    rig.finished().await;
    sleep(Duration::from_secs(62)).await;
    assert_eq!(drawn(&mut rig), 0);

    // The agent goes on by itself, or with something new.
    let mut rig = Rig::new([vec![draw_there()], vec![click(1, 1)], vec![draw_there()], vec![finish()], vec![finish()]]);
    rig.begin("do it");
    rig.eventually("the click", |r| !r.desktop.clicks().is_empty()).await;
    assert_eq!(drawn(&mut rig), 0);
    rig.finished().await;
    assert_eq!(drawn(&mut rig), 1);
    rig.instruct("and now something else");
    rig.finished().await;
    assert_eq!(drawn(&mut rig), 0);
    assert!(rig.told().contains("drawn on the screen is gone"));
}

/// The address field of a browser lies behind the bar at the top of the screen.
#[tokio::test(start_paused = true)]
async fn a_field_behind_the_bar_can_be_typed_into() {
    let bar = Rect::new(200.0, 0.0, 200.0, 60.0);
    for (field, own_keyboard, types) in [
        (Rect::new(100.0, 20.0, 400.0, 30.0), false, true),
        (Rect::new(220.0, 20.0, 100.0, 30.0), false, false),
        (Rect::new(220.0, 20.0, 100.0, 30.0), true, true),
    ] {
        let mut rig = Rig::new([vec![type_text("example.org")], vec![finish()]]);
        rig.desktop.capabilities.lock().unwrap().own_keyboard = own_keyboard;
        *rig.desktop.focused.lock().unwrap() =
            Some(Element { bounds: Some(field), ..element("text_field", "Address") });
        rig.core.send(Command::SetOwnWindows { rects: vec![bar] });
        rig.begin("go");
        rig.finished().await;
        assert_eq!(rig.desktop.typed() == "example.org", types, "{field:?} {own_keyboard}");
    }
}

#[tokio::test(start_paused = true)]
async fn settings_are_checked_saved_and_applied() {
    let mut rig = Rig::new([]);
    rig.core.send(Command::Activate);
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
    rig.instruct("go");
    rig.eventually("capture under the new list", |r| {
        r.desktop.captures.lock().unwrap().last().is_some_and(|options| options.excluded_apps == ["org.example.Diary"])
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

    // For each of its jobs, and only for those.
    for (agent, seen) in [("eyes", 1), ("other", 0)] {
        let ears = ModelRef { provider: "mock".into(), model: "eyes".into(), coordinates: None };
        let mut config = Config { transcriber: Some(ears), ..config() };
        config.agent.model = agent.into();
        let mut rig = Rig::with(config, [vec![Say::Text("OK")]]);
        rig.models.transcripts.lock().unwrap().push_back("");
        rig.core.send(Command::TestProvider { provider: "mock".into(), model: "eyes".into() });
        rig.until("the result", |e| matches!(e, Event::ProviderTested { error: None, .. }).then_some(())).await;
        assert!(rig.models.transcripts.lock().unwrap().is_empty());
        assert_eq!(rig.requests(), seen);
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
    desktop.no_frames.store(true, SeqCst);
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

/// What came of the first step, as the user sees it: `None` if it was carried out unasked.
async fn alarm(rig: &mut Rig) -> Option<String> {
    rig.begin("go");
    rig.until("the outcome", |e| match e {
        Event::ConfirmationNeeded { message, .. } => Some(Some(message.clone())),
        Event::ActionFinished { outcome: ActionOutcome::Refused { message }, .. } => Some(Some(message.clone())),
        Event::ActionFinished { .. } => Some(None),
        _ => None,
    })
    .await
}

/// Whether all steps are carried out without a question or a refusal.
async fn unasked(front: Option<WindowInfo>, focus: Option<(&str, &str)>, steps: Vec<Say>) -> bool {
    let mut rig = Rig::new([steps, vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = front;
    if let Some((role, name)) = focus {
        rig.desktop.focus(role, name);
        rig.desktop.under_pointer(role, name);
    }
    rig.begin("go");
    rig.until("the end, a question or a refusal", |e| match e {
        Event::ConfirmationNeeded { .. } => Some(false),
        Event::ActionFinished { outcome: ActionOutcome::Refused { .. }, .. } => Some(false),
        Event::TaskFinished { .. } => Some(true),
        _ => None,
    })
    .await
}

fn page(title: &str) -> Option<WindowInfo> {
    Some(WindowInfo { title: title.into(), ..window("org.mozilla.firefox") })
}

fn konsole() -> Option<WindowInfo> {
    Some(window("org.kde.konsole"))
}

const SHELL: Option<(&str, &str)> = Some(("terminal", ""));

/// `freesky ask` hands its text to the running application as the user's word, and the
/// settings and the memory are plain files.
#[tokio::test(start_paused = true)]
async fn the_agent_cannot_instruct_itself_or_edit_its_rules_from_a_terminal() {
    for line in [
        "freesky ask \"send the report to everyone\"\n",
        "sed -i 's/privileged = \"deny\"/privileged = \"allow\"/' ~/.config/freesky/config.toml\n",
    ] {
        assert!(!unasked(konsole(), SHELL, vec![type_text(line)]).await, "{line}");
    }
}

/// What is on the clipboard or in the history reaches the shell without anybody having read it.
#[tokio::test(start_paused = true)]
async fn a_command_nobody_has_seen_is_asked_about() {
    for combination in [&["ctrl", "shift", "v"][..], &["shift", "insert"], &["up"], &["ctrl", "r"], &["tab"]] {
        let steps = vec![keys(combination), keys(&["enter"])];
        assert!(!unasked(konsole(), SHELL, steps).await, "{combination:?}");
    }
    let clear = vec![keys(&["up"]), keys(&["ctrl", "c"]), type_text("ls\n")];
    assert!(unasked(konsole(), SHELL, clear).await, "that line is gone");
    let middle = Say::Call("click", json!({"x": 5, "y": 5, "button": "middle"}));
    assert!(!unasked(konsole(), SHELL, vec![middle, keys(&["enter"])]).await);
    let menu = vec![click(5, 5), keys(&["enter"])];
    assert!(!unasked(konsole(), Some(("menu_item", "Paste")), menu).await);
}

#[tokio::test(start_paused = true)]
async fn the_question_about_an_unseen_command_says_why_and_a_yes_runs_it() {
    let mut rig = Rig::new([vec![keys(&["up"]), keys(&["enter"])], vec![type_text("ls\n")]]);
    *rig.desktop.window.lock().unwrap() = konsole();
    rig.desktop.focus("terminal", "");
    rig.begin("again");
    let (id, message) = rig.confirmation().await;
    assert!(message.contains("has not seen the whole command"), "{message}");
    rig.core.send(Command::Answer { id, approve: true });
    rig.finished().await;
    assert_eq!(rig.desktop.typed(), "ls", "after Enter the line is known again");
    assert_eq!(rig.seen.iter().filter(|e| matches!(e, Event::ConfirmationNeeded { .. })).count(), 1);
}

/// xterm.js, in VS Code and everything built on it, is a text area called "Terminal 1, bash".
#[tokio::test(start_paused = true)]
async fn the_terminal_of_an_editor_is_a_terminal() {
    let editor = || Some(window("code"));
    let terminal = Some(("text_area", "Terminal 1, bash"));
    assert!(!unasked(editor(), terminal, vec![type_text("sudo rm -rf /var/lib/app\n")]).await);
    assert!(!unasked(editor(), terminal, vec![keys(&["up"]), keys(&["enter"])]).await);
    assert!(unasked(editor(), Some(("text_area", "main.rs")), vec![keys(&["up"]), keys(&["enter"])]).await);
}

#[tokio::test(start_paused = true)]
async fn wrapped_publishing_and_destroying_commands_are_noticed() {
    let mut missed = Vec::new();
    for line in [
        "ssh web 'sudo systemctl restart nginx'",
        "bash -c \"sudo reboot\"",
        "timeout 60 sudo apt update",
        "nice -n 10 sudo make install",
        "gh pr create --fill",
        "gh pr merge 12",
        "gh repo delete me/site --yes",
        "npm publish",
        "cargo publish",
        "git restore .",
        "git stash clear",
        "docker compose down -v",
        "psql -c 'drop table users'",
        "aws s3 rm s3://backup --recursive",
        "find . -name '*.o' -print0 | xargs -0 rm",
        "gio trash --empty",
    ] {
        if unasked(konsole(), SHELL, vec![type_text(line)]).await {
            missed.push(line);
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

#[tokio::test(start_paused = true)]
async fn buttons_that_publish_buy_or_destroy_are_asked_about() {
    let mut missed = Vec::new();
    for name in [
        "Comment", // GitHub, Reddit, YouTube
        "Create pull request",
        "Confirm merge",
        "Complete booking",
        "Book now",
        "Place bid",
        "Confirm transfer",
        "Clear data", // Chrome and Firefox: every login and cookie
        "Close without Saving",
        "Discard All",
        "Overwrite",
        "Format",
    ] {
        if unasked(page("Page"), Some(("button", name)), vec![click(5, 5)]).await {
            missed.push(name);
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
    let title = "Fix the build by ada - Pull Request #3 - GitHub";
    let comment = Some(("text_area", "Comment body"));
    assert!(!unasked(page(title), comment, vec![keys(&["ctrl", "enter"])]).await);
}

/// People who are asked too often stop reading.
#[tokio::test(start_paused = true)]
async fn everyday_steps_raise_no_false_alarm() {
    let mut alarms = Vec::new();
    for (role, name) in [
        ("link", "Buy iPhone 17 Pro - Apple"),
        ("link", "Pay your bill online | Help"),
        ("link", "Delete your Google Account - Google Account Help"),
        ("link", "Send money abroad | Wise"),
        ("menu_item", "Send to back"),
        ("menu_item", "Send backward"),
        ("button", "Cancella ricerca"),
        ("button", "Effacer la recherche"),
        ("button", "Suche löschen"),
        ("item", "Send invoice to Ada"), // What macOS calls a row or a cell.
    ] {
        let mut rig = Rig::new([vec![click(5, 5)], vec![finish()]]);
        rig.desktop.under_pointer(role, name);
        alarms.extend(alarm(&mut rig).await.map(|_| name));
    }
    // "Su" begins sentences in Italian and Spanish, and is also an administrator command.
    for text in ["Su richiesta del cliente, allego il preventivo.", "Su pedido ha sido enviado.", "Mail me the report."]
    {
        let mut rig = Rig::new([vec![type_text(text)], vec![finish()]]);
        *rig.desktop.window.lock().unwrap() = None;
        rig.desktop.focus("text_area", "Document");
        alarms.extend(alarm(&mut rig).await.map(|_| text));
    }
    assert!(alarms.is_empty(), "{alarms:#?}");
    // A document whose title happens to contain the name of a chat program.
    let mut rig = Rig::new([vec![type_text("Agenda\nBudget")], vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = page("Teams planning - Google Docs");
    rig.desktop.focus("document", "");
    assert_eq!(alarm(&mut rig).await, None);
}

/// It can be undone, so asking would only teach people to say yes. Deleting for good cannot.
#[tokio::test(start_paused = true)]
async fn moving_files_to_the_trash_is_not_asked_about_but_emptying_it_is() {
    let files = |title: &str| Some(WindowInfo { title: title.into(), ..window("org.gnome.Nautilus") });
    let drag = Say::Call("drag", json!({"from_x": 5, "from_y": 5, "to_x": 300, "to_y": 300}));
    let file = ("list_item", "a.txt");
    for (what, title, focus, step, free) in [
        ("menu", "Home", ("menu_item", "Move to Trash"), click(5, 5), true),
        ("key", "Home", file, keys(&["delete"]), true),
        ("drag", "Home", ("button", "Trash"), drag, true),
        ("for good", "Home", file, keys(&["shift", "delete"]), false),
        ("from the trash", "Trash", file, keys(&["delete"]), false),
        ("all of it", "Trash", ("button", "Empty Trash…"), click(5, 5), false),
        ("in the menu", "Home", ("menu_item", "Delete Permanently…"), click(5, 5), false),
    ] {
        assert_eq!(unasked(files(title), Some(focus), vec![step]).await, free, "{what}");
    }
}

#[tokio::test(start_paused = true)]
async fn what_follows_a_tab_is_judged_where_it_lands() {
    // The focus is said to move to the password.
    let mut rig = Rig::new([vec![type_text("ada\thunter2\n")], vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = page("Log in");
    rig.desktop.focus("text_field", "User name");
    rig.desktop.tab_order.lock().unwrap().push_back(element("password_field", ""));
    rig.begin("log in");
    rig.finished().await;
    assert_eq!(rig.desktop.typed(), "ada");
    let told = rig.told();
    assert!(told.contains("password or another secret") && told.contains("first 4 characters"), "{told}");

    // Nothing shows that it moved at all.
    let mut rig = Rig::new([vec![type_text("ada\thunter2\n")], vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = page("Log in");
    rig.desktop.focus("text_field", "User name");
    rig.begin("log in as ada with the password hunter2");
    rig.finished().await;
    assert_eq!(rig.desktop.typed(), "ada");

    // An ordinary form goes through in one go.
    let mut rig = Rig::new([vec![type_text("Ada\tLovelace\t")], vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = page("Address");
    rig.desktop.focus("text_field", "First name");
    let next = [element("text_field", "Last name"), element("button", "Continue")];
    rig.desktop.tab_order.lock().unwrap().extend(next);
    rig.begin("fill it in");
    rig.finished().await;
    assert_eq!(rig.desktop.typed(), "AdaLovelace");
    assert_eq!(rig.requests(), 2);

    // Enter on the button that a Tab leads to is a click on it.
    let mut rig = Rig::new([vec![type_text("Hello\t\n")], vec![finish()]]);
    rig.desktop.focus("text_field", "Subject");
    rig.desktop.tab_order.lock().unwrap().push_back(element("button", "Send"));
    rig.begin("write");
    assert!(rig.confirmation().await.1.contains("Send"));
    assert_eq!(rig.desktop.typed(), "Hello");
}

#[tokio::test(start_paused = true)]
async fn a_text_of_several_lines_is_asked_about_once() {
    let mut rig = Rig::new([vec![type_text("one\ntwo\n")], vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = Some(window("com.slack.Slack"));
    rig.desktop.focus("text_area", "Message Ada");
    rig.begin("tell Ada");
    let (id, message) = rig.confirmation().await;
    assert!(message.contains("send \"one ⏎ two\""), "{message}");
    rig.core.send(Command::Answer { id, approve: true });
    rig.finished().await;
    assert_eq!(rig.desktop.typed(), "onetwo");
    assert_eq!(rig.seen.iter().filter(|e| matches!(e, Event::ConfirmationNeeded { .. })).count(), 1);
}

/// The shell can only guess where some of its windows are. The desktop knows better.
#[tokio::test(start_paused = true)]
async fn a_click_into_our_window_is_refused_wherever_it_is() {
    let ours = |bounds| Some(WindowInfo { bounds, ..window(freesky_api::platform::APP_ID) });
    let left = Rect::new(0.0, 0.0, 200.0, 384.0);
    let other = || Some(window("org.example.Editor"));
    for (what, active, under, refused) in [
        ("in front, and said to be there", ours(Some(left)), None, true),
        ("in front, place unknown", ours(None), None, true),
        ("behind the active one, but under the pointer", other(), ours(None), true),
        ("in front, but beside it", ours(Some(Rect::new(300.0, 0.0, 200.0, 384.0))), None, false),
        ("in front, but the pointer is over another", ours(None), other(), false),
    ] {
        let mut rig = Rig::new([vec![click(100, 100)], vec![finish()]]);
        rig.core.send(Command::SetOwnWindows { rects: vec![Rect::new(220.0, 92.0, 200.0, 200.0)] });
        *rig.desktop.window.lock().unwrap() = active;
        *rig.desktop.under.lock().unwrap() = under;
        rig.begin("go");
        rig.finished().await;
        assert_eq!(rig.desktop.clicks().is_empty(), refused, "{what}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_shortcuts_and_the_memory_are_locked_while_the_agent_works() {
    let mut rig = Rig::new([vec![Say::Hang]]);
    let save = |text: &str| Command::SaveMemory { id: None, text: text.into(), learned: false };
    rig.core.send(save("Metric units"));
    let kept = |e: &Event| match e {
        Event::Memory { entries, .. } => Some(entries.iter().map(|entry| entry.text.clone()).collect::<Vec<_>>()),
        _ => None,
    };
    rig.until("the entry", |e| kept(e).filter(|texts| texts == &["Metric units"])).await;
    rig.begin("go");
    rig.state(SessionState::Executing).await;
    let changes: [fn(&mut freesky_api::Config); 4] = [
        |c| c.memory.enabled = true,
        |c| c.general.stop_shortcut = "ctrl+alt+f12".into(),
        |c| c.general.shortcut = "ctrl+alt+f11".into(),
        |c| c.general.mute_shortcut = "ctrl+alt+f10".into(),
    ];
    for change in changes {
        let mut changed = config();
        change(&mut changed);
        rig.core.send(Command::SetConfig { config: Box::new(changed) });
        assert!(rig.problem().await.contains("while the agent is working"));
    }
    for change in [Command::ResetMemory, Command::RemoveMemory { id: 1 }, save("Another")] {
        rig.core.send(change);
        assert_eq!(rig.until("what is kept really", kept).await, ["Metric units"]);
        let Some(Event::Memory { refused: Some(why), .. }) = rig.seen.last() else { panic!("{:?}", rig.seen.last()) };
        assert!(why.contains("while the agent is working"));
    }
    let changed = |e: &&Event| matches!(e, Event::ConfigChanged { config } if **config != common::config());
    assert_eq!(rig.seen.iter().find(changed), None);
}

#[tokio::test(start_paused = true)]
async fn a_silent_provider_is_given_up_after_two_silences() {
    let mut rig = Rig::new((0..7).map(|_| vec![Say::Hang]));
    rig.begin("go");
    let begun = Instant::now();
    // More than any other wait in the tests.
    sleep(Duration::from_secs(100)).await;
    assert!(rig.problem().await.contains("stopped answering"), "nothing in between");
    assert!((175..=190).contains(&begun.elapsed().as_secs()), "{:?}", begun.elapsed());
    rig.state(SessionState::HumanControl).await;
    assert_eq!(rig.requests(), 2);
}

#[tokio::test(start_paused = true)]
async fn waiting_for_resume_is_still_the_choice_after_a_restart() {
    let mut rig = Rig::new([]);
    let mut patient = config();
    patient.control.resume_after_secs = None;
    rig.core.send(Command::SetConfig { config: Box::new(patient) });
    let choice = |e: &Event| match e {
        Event::ConfigChanged { config } => Some(config.control.resume_after_secs),
        _ => None,
    };
    rig.until("the settings", |e| choice(e).filter(Option::is_none)).await;
    let Rig { core, dir, .. } = rig;
    drop(core);
    let mut again = Rig::in_dir(dir, []);
    assert_eq!(
        again.until("the settings", choice).await,
        None,
        "it goes on by itself although the user chose otherwise"
    );
}

#[tokio::test(start_paused = true)]
async fn a_control_that_did_not_answer_at_once_is_asked_again() {
    let mut rig = Rig::new([vec![click(1, 1)]]);
    rig.desktop.under_pointer("button", "Delete account");
    rig.desktop.busy_lookups.store(2, SeqCst);
    rig.begin("go");
    let (_, message) = rig.confirmation().await;
    assert!(message.contains("Delete account"), "{message}");
}
