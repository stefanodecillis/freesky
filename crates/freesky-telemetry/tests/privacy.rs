//! A session of the real core in which everything private contains one word. That word must not leave, and
//! what does leave must be on the list in `docs/telemetry.md`.

#[path = "../../freesky-core/tests/common/mod.rs"]
mod common;

use std::{
    collections::BTreeSet,
    fs,
    sync::Arc,
    time::{Duration, Instant},
};

use common::*;
use freesky_api::{
    Command, Config, SessionState,
    config::{ModelRef, ModelSpeed, UsageLevel},
    model::ModelError,
    platform::{Platform, WindowInfo},
    telemetry::{ActionEnd, ActionKind, Family, Fault, Measure, Part, Service, Signal, TaskEnd, Telemetry, Trigger},
};
use freesky_telemetry::{Environment, Options, Recorder};
use serde_json::{Value, json};
use wiremock::{
    Mock, MockServer, Request, ResponseTemplate,
    matchers::{header, method, path_regex},
};

const SECRET: &str = "zanzibar";
const DOCS: &str = include_str!("../../../docs/telemetry.md");

/// Takes everything, for PostHog and for the user.
async fn receiver() -> MockServer {
    let server = MockServer::start().await;
    let fine = ResponseTemplate::new(200).set_body_json(json!({"results": {}}));
    Mock::given(method("POST")).and(path_regex(".*")).respond_with(fine).mount(&server).await;
    server
}

fn environment(server: &MockServer) -> Environment {
    let host = server.uri();
    Environment::from(move |name| (name == "FREESKY_USAGE_HOST").then(|| host.clone()))
}

fn private(level: UsageLevel, receiver: &str) -> Config {
    let mut config = config();
    config.general.onboarded = true;
    config.general.custom_instructions = format!("My name is {SECRET}");
    config.memory.enabled = true;
    config.lab.text_first = true;
    config.privacy.excluded_apps = vec![format!("org.{SECRET}")];
    config.providers[0].id = format!("{SECRET}'s server");
    config.providers[0].base_url = format!("https://ai.{SECRET}.example/v1");
    config.agent =
        ModelRef { provider: config.providers[0].id.clone(), model: format!("{SECRET}-gpt-7"), coordinates: None };
    config.telemetry.usage = level;
    for signal in Signal::ALL {
        config.telemetry.receivers.set(*signal, receiver.into());
    }
    config
}

/// Works, writes, fails, is corrected and is stopped, all with the word in it.
async fn session(level: UsageLevel) -> (Vec<Request>, String, tempfile::TempDir) {
    let server = receiver().await;
    let dir = tempfile::tempdir().unwrap();
    let config = private(level, &server.uri());
    fs::write(dir.path().join("config.toml"), toml::to_string(&config).unwrap()).unwrap();
    let telemetry = Recorder::start(Options {
        dir: dir.path().into(),
        version: Some("0.1.0".into()),
        platform: Desktop::new() as Arc<dyn Platform>,
        environment: environment(&server),
    });
    let words = |text: &str| -> &'static str { Box::leak(text.replace('_', SECRET).into_boxed_str()) };
    let script = [
        vec![Say::Text(words("Dear _")), Say::Used(1234), type_text(words("_ writes this")), click(3, 4)],
        vec![Say::Call("open_app", json!({"name": SECRET})), Say::Call(SECRET, json!({"x": SECRET}))],
        vec![Say::Call("finish", json!({"left": "", "answer": SECRET, "note": SECRET, "summary": SECRET}))],
        vec![Say::Fail(ModelError::BadRequest(format!("prompt was: {SECRET}")))],
        vec![Say::Hang],
    ];
    let mut rig = Rig::measured(dir, script, telemetry.clone());
    let title = format!("{SECRET} - bank statement.pdf");
    let window = WindowInfo { app_id: SECRET.into(), app_name: SECRET.into(), title, bounds: None };
    *rig.desktop.window.lock().unwrap() = Some(window);
    rig.desktop.focus("text_area", SECRET);
    rig.core.send(Command::SaveMemory { id: None, text: format!("I am {SECRET}"), learned: false });
    rig.begin(&format!("Write to {SECRET}"));
    rig.finished().await;
    rig.instruct(&format!("and {SECRET}"));
    rig.problem().await;
    rig.instruct(&format!("once more {SECRET}"));
    rig.eventually("the last request", |r| r.requests() == 5).await;
    rig.core.send(Command::Stop);
    rig.state(SessionState::Idle).await;
    telemetry.close().await;
    let kept = fs::read_to_string(rig.dir.path().join("measurements.jsonl")).unwrap();
    (server.received_requests().await.unwrap(), kept, rig.dir)
}

fn events(requests: &[Request]) -> Vec<Value> {
    let ours = requests.iter().filter(|request| request.url.path() == "/i/v1/analytics/events");
    let batch = |request: &Request| {
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        body["batch"].as_array().unwrap().clone()
    };
    ours.flat_map(batch).collect()
}

/// Every text that may be the value of something.
fn known_words() -> BTreeSet<&'static str> {
    let mut words = BTreeSet::from(["off", "minimal", "full", "0.0.0.0", "0.1.0", "linux", "darwin", "macos"]);
    words.extend([std::env::consts::ARCH, "sway", "hyprland", "gnome", "kde", "cosmic", "niri", "wayfire", "other"]);
    words.extend(["memory", "long_tasks", "inside_apps", "text_first", "replies_aloud", "listen_on_open", "voice"]);
    words.extend(["instructions", "own_receiver", "busy_while_idle", "held_while_idle"]);
    words.extend([ModelSpeed::Default.name(), ModelSpeed::Fastest.name()]);
    words.extend(Trigger::ALL.iter().map(|x| x.name()));
    words.extend(TaskEnd::ALL.iter().map(|x| x.name()));
    words.extend(ActionKind::ALL.iter().map(|x| x.name()));
    words.extend(ActionEnd::ALL.iter().map(|x| x.name()));
    words.extend(Part::ALL.iter().map(|x| x.name()));
    words.extend(Fault::ALL.iter().map(|x| x.name()));
    words.extend(Service::ALL.iter().map(|x| x.name()));
    words.extend(Family::ALL.iter().map(|x| x.name()));
    words
}

fn texts<'a>(value: &'a Value, all: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => all.push(text),
        Value::Array(values) => values.iter().for_each(|value| texts(value, all)),
        Value::Object(values) => values.iter().for_each(|(key, value)| {
            all.push(key);
            texts(value, all);
        }),
        _ => {}
    }
}

#[tokio::test]
async fn nothing_private_leaves_at_any_level() {
    for level in [UsageLevel::Minimal, UsageLevel::Full] {
        let (requests, kept, _dir) = session(level).await;
        for request in &requests {
            let headers = format!("{:?} {}", request.headers, request.url);
            let body = String::from_utf8_lossy(&request.body).to_lowercase();
            assert!(!body.contains(SECRET) && !headers.to_lowercase().contains(SECRET), "{level:?}: {headers}\n{body}");
        }
        assert!(!kept.to_lowercase().contains(SECRET), "The file on the computer: {kept}");
        assert!(kept.contains(r#""freesky.result""#) && kept.lines().count() >= 4, "It is there at all: {kept}");

        let events = events(&requests);
        let names: Vec<_> = events.iter().map(|event| event["event"].as_str().unwrap()).collect();
        assert_eq!(names.iter().filter(|name| **name == "task_finished").count(), 3, "{names:?}");
        let results: Vec<_> = events.iter().filter_map(|event| event["properties"]["result"].as_str()).collect();
        assert_eq!(results, ["answered", "failed", "stopped"]);
        assert_eq!(names.contains(&"fault_reported"), level == UsageLevel::Full, "{names:?}");
        let allowed = known_words();
        for event in &events {
            for (key, value) in event["properties"].as_object().unwrap() {
                assert!(DOCS.contains(&format!("`{key}`")), "docs/telemetry.md does not name {key}");
                if key == "os_version" {
                    // Of "27.2.1" only the first number, because the rest would tell people apart.
                    assert!(value.as_str().unwrap().parse::<u8>().is_ok(), "{key} says {value}");
                    continue;
                }
                let mut found = vec![];
                texts(value, &mut found);
                for text in found.into_iter().filter(|_| key != "model_version") {
                    assert!(allowed.contains(text), "{key} says {text:?}");
                }
            }
            assert!(DOCS.contains(&format!("`{}`", event["event"].as_str().unwrap())));
        }
        let task = &events.iter().find(|event| event["event"] == "task_finished").unwrap()["properties"];
        assert_eq!(
            (&task["model"], &task["model_version"], &task["service"]),
            (&json!("gpt"), &json!("7"), &json!("own_server"))
        );
        assert_eq!((&task["input_tokens"], &task["$ip"]), (&json!(1234), &json!("0.0.0.0")));
        assert_eq!((&task["model_speed"], task.get("model_name")), (&json!("default"), None), "It may be private");
        assert!(task.get("answer_ms").is_some());
        let failed = events.iter().find(|event| event["properties"]["result"] == "failed").unwrap();
        assert_eq!(failed["properties"]["fault"], json!("request_refused"));
        assert_eq!(task.get("look_ms").is_some(), level == UsageLevel::Full);
        assert!(events.iter().all(|event| event["options"]["process_person_profile"] == json!(false)));
    }
}

#[tokio::test]
async fn off_is_off_and_forgets_who_it_was() {
    let server = receiver().await;
    let dir = tempfile::tempdir().unwrap();
    let start = || {
        let options = Options {
            dir: dir.path().into(),
            version: Some("0.1.0".into()),
            platform: Desktop::new() as Arc<dyn Platform>,
            environment: environment(&server),
        };
        Recorder::start(options)
    };
    let mut config = private(UsageLevel::Full, "");
    config.telemetry.keep = false;
    let recorder = start();
    recorder.configure(&config);
    recorder.close().await;
    let id = fs::read_to_string(dir.path().join("usage-id")).unwrap();
    let sent = events(&server.received_requests().await.unwrap());
    assert_eq!((sent.len(), sent[0]["distinct_id"].as_str()), (1, Some(id.as_str())));

    // One event waits when the user switches it off.
    let again = start();
    again.configure(&config);
    config.telemetry.usage = UsageLevel::Off;
    again.configure(&config);
    again.close().await;
    assert_eq!(server.received_requests().await.unwrap().len(), 1, "Not even that it was switched off");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0, "Neither the number nor measurements are left");

    config.telemetry.usage = UsageLevel::Full;
    again.configure(&config);
    again.close().await;
    assert_ne!(fs::read_to_string(dir.path().join("usage-id")).unwrap(), id, "Nobody can join the two");
}

#[tokio::test]
async fn minimal_leaves_nothing_on_the_computer_that_tells_it_from_others() {
    let server = receiver().await;
    let dir = tempfile::tempdir().unwrap();
    // From a version that kept one at Minimal, too, or from Full.
    fs::write(dir.path().join("usage-id"), "8f1f7a0e-4a3b-4c57-9d51-0c4a1f0b7c11").unwrap();
    let mut config = private(UsageLevel::Minimal, "");
    config.telemetry.keep = false;
    for _ in 0..2 {
        let recorder = Recorder::start(Options {
            dir: dir.path().into(),
            version: Some("0.1.0".into()),
            platform: Desktop::new() as Arc<dyn Platform>,
            environment: environment(&server),
        });
        recorder.configure(&config);
        recorder.close().await;
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
    let sent = events(&server.received_requests().await.unwrap());
    let ids: Vec<_> = sent.iter().map(|event| event["distinct_id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1], "Nobody can join two starts");
    assert!(!ids.contains(&"8f1f7a0e-4a3b-4c57-9d51-0c4a1f0b7c11"));
}

#[tokio::test]
async fn whoever_chooses_full_gets_a_number_of_their_own_and_less_takes_it_away() {
    let server = receiver().await;
    let dir = tempfile::tempdir().unwrap();
    let recorder = Recorder::start(Options {
        dir: dir.path().into(),
        version: Some("0.1.0".into()),
        platform: Desktop::new() as Arc<dyn Platform>,
        environment: environment(&server),
    });
    let mut config = private(UsageLevel::Minimal, "");
    config.telemetry.keep = false;
    let mut choose = async |level| {
        config.telemetry.usage = level;
        recorder.configure(&config);
        recorder.close().await;
        fs::read_to_string(dir.path().join("usage-id")).ok()
    };
    assert_eq!(choose(UsageLevel::Minimal).await, None);
    let full = choose(UsageLevel::Full).await.expect("Full keeps it");
    assert_eq!(choose(UsageLevel::Minimal).await, None);
    let sent = events(&server.received_requests().await.unwrap());
    let of = |level: &str| sent.iter().filter(|event| event["properties"]["usage_level"] == level).collect::<Vec<_>>();
    assert!(!of("minimal").is_empty() && of("minimal").iter().all(|event| event["distinct_id"] != full.as_str()));
    assert!(!of("full").is_empty() && of("full").iter().all(|event| event["distinct_id"] == full.as_str()));
}

#[tokio::test]
async fn a_receiver_is_tested_and_what_is_wrong_is_said() {
    let server = receiver().await;
    let recorder = Recorder::start(Options {
        dir: tempfile::tempdir().unwrap().path().into(),
        version: None,
        platform: Desktop::new() as Arc<dyn Platform>,
        environment: Environment::default(),
    });
    for signal in Signal::ALL {
        assert_eq!(recorder.test(*signal, &server.uri()).await, Ok(()));
    }
    let asked = server.received_requests().await.unwrap();
    let paths: Vec<_> = asked.iter().map(|request| request.url.path()).collect();
    assert_eq!(paths, ["/v1/traces", "/v1/metrics", "/v1/logs"]);
    let wrong = async |address: &str| recorder.test(Signal::Logs, address).await.unwrap_err();
    assert!(wrong("localhost").await.contains("not an address"));
    assert!(wrong("http://127.0.0.1:9").await.contains("reached"));
    let only_traces = MockServer::start().await;
    Mock::given(path_regex("traces$")).respond_with(ResponseTemplate::new(200)).mount(&only_traces).await;
    assert_eq!(recorder.test(Signal::Traces, &only_traces.uri()).await, Ok(()));
    assert_eq!(wrong(&only_traces.uri()).await, "There is a server, but it takes no logs here (HTTP 404).");
}

fn exporting(server: &MockServer) -> Arc<Recorder> {
    let mut config = private(UsageLevel::Off, &server.uri());
    config.telemetry.keep = false;
    let recorder = Recorder::start(Options {
        dir: tempfile::tempdir().unwrap().path().into(),
        version: None,
        platform: Desktop::new() as Arc<dyn Platform>,
        environment: Environment::default(),
    });
    recorder.configure(&config);
    recorder.record(Measure::Fault { part: Part::Speech, fault: Fault::Network });
    recorder
}

async fn logs(server: &MockServer) -> Vec<Vec<u8>> {
    let asked = server.received_requests().await.unwrap();
    asked.into_iter().filter(|request| request.url.path() == "/v1/logs").map(|request| request.body).collect()
}

#[tokio::test]
async fn a_receiver_that_is_away_for_a_while_misses_nothing_important() {
    let server = MockServer::start().await;
    let busy = Mock::given(path_regex("logs$")).respond_with(ResponseTemplate::new(503)).up_to_n_times(1);
    busy.with_priority(1).mount(&server).await;
    Mock::given(method("POST")).respond_with(ResponseTemplate::new(200)).with_priority(2).mount(&server).await;
    let recorder = exporting(&server);
    tokio::time::sleep(Duration::from_millis(500)).await;
    recorder.close().await;
    let logs = logs(&server).await;
    assert_eq!(logs.len(), 2, "Once in vain, and once more");
    assert_eq!(logs[0], logs[1]);
}

#[tokio::test]
async fn a_receiver_that_never_answers_holds_nobody_up() {
    let server = MockServer::start().await;
    let slow = ResponseTemplate::new(200).set_delay(Duration::from_secs(30));
    Mock::given(path_regex("metrics$")).respond_with(slow).mount(&server).await;
    Mock::given(path_regex("logs$")).respond_with(ResponseTemplate::new(200)).mount(&server).await;
    let recorder = exporting(&server);
    let begun = Instant::now();
    recorder.close().await;
    assert!(begun.elapsed() < Duration::from_millis(1500), "Quitting must not wait: {:?}", begun.elapsed());
    assert_eq!(logs(&server).await.len(), 1, "The other signals arrive");
}

#[tokio::test]
async fn a_receiver_that_wants_a_token_gets_everything_once_it_is_there() {
    let server = MockServer::start().await;
    let fine = ResponseTemplate::new(200);
    let with_token = Mock::given(header("authorization", "Bearer abc123")).respond_with(fine);
    with_token.with_priority(1).mount(&server).await;
    Mock::given(method("POST")).respond_with(ResponseTemplate::new(401)).with_priority(2).mount(&server).await;
    let recorder = exporting(&server);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let test = async || recorder.test(Signal::Logs, &server.uri()).await;
    assert_eq!(test().await, Err("The receiver wants an access token. Enter it below.".into()));
    recorder.authorize(Some("wrong")).unwrap();
    assert_eq!(test().await, Err("The receiver does not accept the access token.".into()));
    assert!(recorder.authorize(Some("X Team: 7")).is_err(), "And the one before stays");
    recorder.authorize(Some("abc123")).unwrap();
    assert_eq!(test().await, Ok(()));
    tokio::time::sleep(Duration::from_millis(300)).await;

    let asked = server.received_requests().await.unwrap();
    let logs: Vec<_> = asked.iter().filter(|r| r.url.path() == "/v1/logs" && r.body.len() > 40).collect();
    let tokens: Vec<_> = logs.iter().map(|r| r.headers.get("authorization").and_then(|v| v.to_str().ok())).collect();
    assert_eq!(tokens.first(), Some(&None));
    assert_eq!(tokens.last(), Some(&Some("Bearer abc123")), "What was refused is sent again, at once: {tokens:?}");
}

#[tokio::test]
async fn computers_can_be_told_apart_and_only_by_their_user() {
    let (requests, kept, dir) = session(UsageLevel::Full).await;
    let read = |name: &str| fs::read_to_string(dir.path().join(name)).unwrap();
    let (instance, usage) = (read("instance-id"), read("usage-id"));
    assert_ne!(instance, usage);
    assert!(kept.contains(&instance) && !kept.contains(&usage));
    for request in &requests {
        let body = String::from_utf8_lossy(&request.body);
        let is_for_makers = request.url.path() == "/i/v1/analytics/events";
        assert_eq!((body.contains(&usage), body.contains(&instance)), (is_for_makers, !is_for_makers));
    }
    #[cfg(unix)]
    for name in ["instance-id", "usage-id", "measurements.jsonl"] {
        let mode = std::os::unix::fs::PermissionsExt::mode(&fs::metadata(dir.path().join(name)).unwrap().permissions());
        assert_eq!(mode & 0o777, 0o600, "{name}");
    }
}
