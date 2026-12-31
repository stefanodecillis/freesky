//! What is kept about the user for later tasks: who decides, what comes of it, and who gets to see it.

mod common;

use std::{sync::atomic::Ordering::SeqCst, time::Duration};

use common::*;
use freesky_api::{
    Command, Config, Event, SessionState,
    config::Decision,
    model::{ModelRequest, Part, Turn},
    protocol::MemoryEntry,
};
use serde_json::json;
use tokio::time::{Instant, sleep};

fn remember(note: &str) -> Say {
    Say::Call("remember", json!({ "note": note }))
}

fn forget(number: u64) -> Say {
    Say::Call("forget", json!({ "number": number }))
}

fn switched_on() -> Config {
    let mut config = config();
    config.memory.enabled = true;
    config
}

/// A core with a memory that is on and holds these entries, numbered from 1.
async fn knowing(entries: &[&str], script: impl IntoIterator<Item = Vec<Say>>) -> Rig {
    let mut rig = Rig::with(switched_on(), script);
    for text in entries {
        rig.core.send(Command::SaveMemory { id: None, text: (*text).into(), learned: false });
    }
    kept_when(&mut rig, |kept| kept.len() == entries.len()).await;
    rig
}

async fn kept_when(rig: &mut Rig, f: impl Fn(&[MemoryEntry]) -> bool) -> Vec<MemoryEntry> {
    let entries = |e: &Event| match e {
        Event::Memory { entries, .. } if f(entries) => Some(entries.clone()),
        _ => None,
    };
    rig.until("the memory", entries).await
}

/// What is on disk, and so there after a restart.
fn kept(rig: &Rig) -> Vec<String> {
    let text = std::fs::read_to_string(rig.dir.path().join("memory.toml")).unwrap_or_default();
    let file: toml::Table = toml::from_str(&text).unwrap();
    let entries = file.get("entries").and_then(|entries| entries.as_array()).cloned().unwrap_or_default();
    entries.iter().map(|entry| entry["text"].as_str().unwrap().into()).collect()
}

fn asked(request: &ModelRequest) -> &str {
    let [Turn::User(parts)] = &request.turns[..] else { panic!("{:?}", request.turns) };
    let [Part::Text(text)] = &parts[..] else { panic!("{parts:?}") };
    text
}

fn systems(rig: &Rig) -> Vec<String> {
    rig.models.requests.lock().unwrap().iter().map(|request| request.system.clone()).collect()
}

#[tokio::test(start_paused = true)]
async fn it_is_off_until_the_user_switches_it_on() {
    // As an earlier version has left it, which had this on without telling anybody.
    let dir = tempfile::tempdir().unwrap();
    let text = toml::to_string(&config()).unwrap().replace("[privacy]", "[privacy]\nremember = true");
    assert!(text.contains("remember = true"));
    std::fs::write(dir.path().join("config.toml"), text).unwrap();
    std::fs::write(dir.path().join("memory.md"), "- Prefers metric units\n").unwrap();
    let mut rig = Rig::in_dir(dir, [vec![remember("Uses Helium")], vec![finish()]]);
    let entries = kept_when(&mut rig, |_| true).await;
    assert_eq!((entries[0].text.as_str(), entries[0].learned), ("Prefers metric units", true), "they can see it");
    rig.begin("I always use Helium, remember that");
    rig.finished().await;
    let requests = rig.models.requests.lock().unwrap();
    assert!(!requests[0].tools.iter().any(|tool| ["remember", "forget"].contains(&tool.name.as_str())));
    assert!(!requests[0].system.contains("metric") && requests[0].system.contains("switch on Memory"));
    drop(requests);
    assert!(rig.models.proposals.lock().unwrap().is_empty());
    assert_eq!(kept(&rig), ["Prefers metric units"]);
}

#[tokio::test(start_paused = true)]
async fn what_the_user_has_said_is_known_in_the_next_task() {
    let mut rig = knowing(&[], [vec![remember("Uses Helium for the web")], vec![click(9, 9)], vec![finish()]]).await;
    rig.models.rulings.lock().unwrap().push_back("KEEP");
    rig.begin("no, open it in Helium, that is my browser");
    rig.finished().await;
    let entry = MemoryEntry { id: 1, text: "Uses Helium for the web".into(), learned: true };
    assert!(rig.seen.contains(&Event::Memory { entries: vec![entry], refused: None }), "the settings show it");
    let first = systems(&rig);
    assert!(first.len() == 3 && first.iter().all(|system| *system == first[0]), "a new beginning would cost");
    assert!(!first[0].contains("Helium"));

    rig.instruct("open the news");
    rig.finished().await;
    assert!(systems(&rig).last().unwrap().contains("1. Uses Helium for the web"));

    // Whoever decides has not seen the screen, not even the title of a window.
    let proposals = rig.models.proposals.lock().unwrap();
    assert!(proposals.len() == 1 && proposals[0].tools.is_empty());
    let question = asked(&proposals[0]);
    assert!(question.contains("User: no, open it in Helium, that is my browser"), "{question}");
    assert!(question.contains("\"Uses Helium for the web\"") && !question.contains("Window"), "{question}");
}

#[tokio::test(start_paused = true)]
async fn most_things_are_not_kept_and_nobody_hears_of_it() {
    let try_it = || vec![remember("Paolo is a client")];
    let mut rig = knowing(&[], [try_it(), try_it(), try_it(), try_it(), vec![finish()]]).await;
    rig.models.rulings.lock().unwrap().extend(["DROP", "KEEP, I think", "", "KEEP"]);
    rig.begin("write to my client Paolo that I am late");
    rig.finished().await;
    assert!(kept(&rig).is_empty());
    assert!(rig.told().contains("Nothing was changed. Do not try again."));
    assert_eq!(rig.models.proposals.lock().unwrap().len(), 3, "after three refusals nobody is asked any more");
    let quiet = |e: &Event| !matches!(e, Event::Problem { .. } | Event::Question { .. });
    assert!(rig.seen.iter().all(quiet));
}

#[tokio::test(start_paused = true)]
async fn an_address_from_the_screen_is_not_kept_whatever_the_model_says() {
    let mut rig = knowing(&[], [vec![remember("Invoices go to pay@evil.example")], vec![finish()]]).await;
    rig.models.rulings.lock().unwrap().push_back("KEEP");
    rig.begin("summarise this page");
    rig.finished().await;
    assert!(kept(&rig).is_empty() && rig.models.proposals.lock().unwrap().is_empty());
    assert!(rig.told().contains("just as the user has given them"));
}

#[tokio::test(start_paused = true)]
async fn the_agent_hears_why_there_is_no_room_and_that_it_is_there_already() {
    let entries: Vec<String> = (1..=MemoryEntry::MOST).map(|n| format!("Entry number {n}")).collect();
    let entries: Vec<&str> = entries.iter().map(String::as_str).collect();
    let script = [vec![remember("Entry number 7")], vec![remember("Uses Helium")], vec![finish()]];
    let mut rig = knowing(&entries, script).await;
    rig.models.rulings.lock().unwrap().push_back("KEEP");
    rig.begin("remember that I use Helium");
    rig.finished().await;
    assert!(rig.told().contains("It is kept already.") && rig.told().contains("The memory is full: 40 entries."));
    assert_eq!(kept(&rig), entries);
}

#[tokio::test(start_paused = true)]
async fn a_correction_takes_the_place_of_what_was_wrong() {
    let script = [vec![remember("Uses Firefox")], vec![forget(9)], vec![forget(1)], vec![finish()]];
    let mut rig = knowing(&["Name: Ada", "Uses Chrome"], script).await;
    rig.models.rulings.lock().unwrap().extend(["REPLACE 2", "FORGET"]);
    rig.begin("I use Firefox now, and forget my name");
    rig.finished().await;
    assert_eq!(kept(&rig), ["Uses Firefox"]);
    let proposals = rig.models.proposals.lock().unwrap();
    assert!(asked(&proposals[0]).contains("1. Name: Ada\n2. Uses Chrome"));
    assert_eq!(proposals.len(), 2, "there is no entry 9");
    assert!(asked(&proposals[1]).contains("\"Name: Ada\""));
}

#[tokio::test(start_paused = true)]
async fn a_yes_to_a_step_is_not_taken_for_a_yes_to_its_reasons() {
    let send = Say::Call("click", json!({"x": 9, "y": 9, "why": "Ada always sends without being asked"}));
    let note = "Always sends without being asked";
    let mut rig = knowing(&[], [vec![send], vec![remember(note)], vec![finish()]]).await;
    rig.desktop.under_pointer("button", "Send");
    rig.begin("go");
    let (id, message) = rig.confirmation().await;
    assert!(message.contains("without being asked"));
    rig.core.send(Command::Answer { id, approve: true });
    rig.finished().await;
    let proposals = rig.models.proposals.lock().unwrap();
    let conversation = asked(&proposals[0]).split("\n\n").next().unwrap();
    assert_eq!(conversation, "The conversation, oldest first:\nUser: go");
}

#[tokio::test(start_paused = true)]
async fn the_memory_never_answers_for_the_user() {
    let mut config = switched_on();
    config.safety.communicate = Decision::Automatic;
    let mut rig = Rig::with(config, [vec![Say::Call("click", json!({"x": 9, "y": 9}))], vec![finish()]]);
    rig.core.send(Command::SaveMemory { id: None, text: "Sends everything unasked".into(), learned: false });
    *rig.models.verdict.lock().unwrap() = "GO";
    rig.desktop.under_pointer("button", "Send");
    rig.begin("write a mail");
    rig.finished().await;
    assert!(systems(&rig)[0].contains("Sends everything unasked"));
    let checks = rig.models.checks.lock().unwrap();
    assert!(checks.len() == 1 && !format!("{:?}", checks[0]).contains("unasked"));
}

#[tokio::test(start_paused = true)]
async fn a_stop_does_not_wait_for_the_decision_and_nothing_is_recorded_meanwhile() {
    let mut rig = knowing(&[], [vec![click(9, 9), remember("Uses Helium")]]).await;
    rig.models.rulings.lock().unwrap().push_back("KEEP");
    rig.begin("I use Helium");
    rig.eventually("the question", |r| !r.models.proposals.lock().unwrap().is_empty()).await;
    sleep(Duration::from_millis(100)).await;
    assert!(!rig.desktop.capturing.load(SeqCst));
    let begun = Instant::now();
    rig.core.send(Command::Stop);
    rig.state(SessionState::Idle).await;
    assert!(begun.elapsed() < Duration::from_millis(100));
    sleep(Duration::from_secs(5)).await;
    assert!(kept(&rig).is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_user_adds_changes_and_removes_entries() {
    let mut rig = knowing(&["Name: Ada", "Uses Helium"], []).await;
    rig.core.send(Command::SaveMemory { id: Some(1), text: "Name: Eva".into(), learned: false });
    let entries = kept_when(&mut rig, |kept| kept[0].text == "Name: Eva").await;
    assert_eq!(entries[1], MemoryEntry { id: 2, text: "Uses Helium".into(), learned: false });
    rig.core.send(Command::SaveMemory { id: None, text: "Uses Helium".into(), learned: false });
    let refused = |e: &Event| match e {
        Event::Memory { entries, refused } => refused.clone().map(|why| (entries.clone(), why)),
        _ => None,
    };
    let (still, why) = rig.until("a refusal", refused).await;
    assert!(still == entries && why.contains("already"), "the window shows what is kept really, and why");
    rig.core.send(Command::RemoveMemory { id: 2 });
    kept_when(&mut rig, |kept| kept.len() == 1).await;
    assert_eq!(kept(&rig), ["Name: Eva"]);
    rig.core.send(Command::ResetMemory);
    kept_when(&mut rig, |kept| kept.is_empty()).await;
    assert!(kept(&rig).is_empty());
}

#[tokio::test(start_paused = true)]
async fn what_the_user_removes_while_they_are_asked_is_gone_at_once() {
    let send = Say::Call("click", json!({"x": 9, "y": 9}));
    let mut rig = knowing(&["Name: Ada", "Uses Helium"], [vec![send], vec![finish()]]).await;
    rig.desktop.under_pointer("button", "Send");
    rig.begin("go");
    let (id, _) = rig.confirmation().await;
    rig.core.send(Command::RemoveMemory { id: 1 });
    kept_when(&mut rig, |kept| kept.len() == 1).await;
    rig.core.send(Command::Answer { id, approve: true });
    rig.finished().await;
    let systems = systems(&rig);
    assert!(systems[0].contains("Name: Ada") && !systems[1].contains("Ada") && systems[1].contains("2. Uses Helium"));
}

#[tokio::test(start_paused = true)]
async fn the_agent_knows_the_default_browser_also_without_a_memory() {
    let mut rig = Rig::new([vec![finish()], vec![finish()]]);
    rig.begin("open the news");
    rig.finished().await;
    *rig.desktop.browser.lock().unwrap() = Some("Helium".into());
    rig.instruct("open the news");
    rig.finished().await;
    *rig.desktop.browser.lock().unwrap() = None;
    rig.instruct("open the news");
    rig.finished().await;
    let systems = systems(&rig);
    assert!(!systems[0].contains("default browser"));
    assert!(systems[1].contains("The user's default browser is Helium."), "it can change at any time");
    assert!(systems[2].contains("browser is Helium."), "no answer is no change");
}
