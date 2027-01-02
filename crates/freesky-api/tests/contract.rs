use std::sync::Arc;

use freesky_api::{
    Action, Command, Config, Event, Point, Rect, Risk, SessionState,
    config::{Decision, ModelRef, Safety, UpdateChannel, Updates, UsageLevel},
    platform::{Capabilities, Element},
    protocol::{MemoryEntry, Picture},
    speech::{OnDevice, SetupFault},
    telemetry::{Diagnostics, Fault, Incident, IncidentKind, Minute, Part, ProcessUse, Signal, Timed, Timing, Who},
};

#[test]
fn empty_config_is_the_default_config() {
    assert_eq!(toml::from_str::<Config>("").unwrap(), Config::default());
}

#[test]
fn config_survives_toml() {
    let text = toml::to_string(&Config::default()).unwrap();
    assert_eq!(toml::from_str::<Config>(&text).unwrap(), Config::default());
}

#[test]
fn waiting_for_resume_is_written_as_zero() {
    let mut config = Config::default();
    config.control.resume_after_secs = None;
    let (toml, json) = (toml::to_string(&config).unwrap(), serde_json::to_string(&config).unwrap());
    assert!(toml.contains("resume_after_secs = 0") && json.contains(r#""resume_after_secs":0"#));
    assert_eq!(toml::from_str::<Config>(&toml).unwrap(), config);
    assert_eq!(serde_json::from_str::<Config>(&json).unwrap(), config);
    let null: Config = serde_json::from_str(r#"{"control":{"resume_after_secs":null}}"#).unwrap();
    assert_eq!(null.control.resume_after_secs, None);
    let some: Config = serde_json::from_str(r#"{"control":{"resume_after_secs":7}}"#).unwrap();
    assert_eq!(some.control.resume_after_secs, Some(7));
}

#[test]
fn nobody_gets_a_memory_who_has_not_chosen_it() {
    // An earlier version had something like it on without telling anybody.
    let old: Config = toml::from_str("[privacy]\nremember = true\n").unwrap();
    assert!(!old.memory.enabled && !toml::to_string(&old).unwrap().contains("remember"));
}

#[test]
fn an_unknown_level_of_usage_data_is_no_level_at_all() {
    let level = |text: &str| toml::from_str::<Config>(text).map(|config| config.telemetry.usage);
    assert_eq!(level("").unwrap(), UsageLevel::Minimal);
    assert_eq!(level("[telemetry]\nusage = \"off\"\n").unwrap(), UsageLevel::Off);
    // The settings then count as damaged, and with those nothing is sent, see `Store::open`.
    assert!(level("[telemetry]\nusage = \"none\"\n").is_err());
    assert!(UsageLevel::Off < UsageLevel::Minimal && UsageLevel::Minimal < UsageLevel::Full);
}

#[test]
fn a_partial_section_keeps_the_other_defaults() {
    let config: Config = toml::from_str("[control]\nmax_turns = 5\n").unwrap();
    assert_eq!(config.control.max_turns, 5);
    assert_eq!(config.control.resume_after_secs, Some(3));
}

#[test]
fn json_shapes_the_swift_shell_relies_on() {
    let json = |v: &dyn erased::Json| v.json();
    assert_eq!(json(&Command::Instruct { text: "hi".into() }), r#"{"type":"instruct","text":"hi"}"#);
    assert_eq!(json(&Command::Stop), r#"{"type":"stop"}"#);
    assert_eq!(
        json(&Event::State { state: SessionState::HumanControl }),
        r#"{"type":"state","state":"human_control"}"#
    );
    let hearing = Event::Hearing { hearing: freesky_api::protocol::Hearing::Understanding };
    assert_eq!(json(&hearing), r#"{"type":"hearing","hearing":"understanding"}"#);
    let entries = vec![MemoryEntry { id: 3, text: "Uses Helium".into(), learned: true }];
    let memory = r#"{"type":"memory","entries":[{"id":3,"text":"Uses Helium","learned":true}],"refused":null}"#;
    assert_eq!(json(&Event::Memory { entries, refused: None }), memory);
    let save: Command = serde_json::from_str(r#"{"type":"save_memory","id":null,"text":"x"}"#).unwrap();
    assert_eq!(save, Command::SaveMemory { id: None, text: "x".into(), learned: false });
    let back = Command::SaveMemory { id: None, text: "x".into(), learned: true };
    assert_eq!(serde_json::to_string(&back).unwrap(), r#"{"type":"save_memory","id":null,"text":"x","learned":true}"#);
    let telemetry = r#""telemetry":{"usage":"minimal","keep":true,"receivers":{"traces":"","metrics":"","logs":""},"has_token":false}"#;
    assert!(json(&Config::default()).contains(telemetry));
    let overruled = Event::TelemetryOverruled {
        usage: Some(UsageLevel::Off),
        receivers: [(Signal::Logs, "http://x/v1/logs".to_string())].into(),
        token: true,
    };
    assert_eq!(
        json(&overruled),
        r#"{"type":"telemetry_overruled","usage":"off","receivers":{"logs":"http://x/v1/logs"},"token":true}"#
    );
    let tested = Event::TelemetryTested { signal: Signal::Traces, endpoint: "x".into(), error: None };
    assert_eq!(json(&tested), r#"{"type":"telemetry_tested","signal":"traces","endpoint":"x","error":null}"#);
    let token: Command = serde_json::from_str(r#"{"type":"set_telemetry_token","token":"x"}"#).unwrap();
    assert_eq!(token, Command::SetTelemetryToken { token: Some("x".into()) });
    assert_eq!(json(&Event::TelemetryToken { error: None }), r#"{"type":"telemetry_token","error":null}"#);
    let watch: Command = serde_json::from_str(r#"{"type":"watch_diagnostics","on":true}"#).unwrap();
    assert_eq!(watch, Command::WatchDiagnostics { on: true });
    let server = ProcessUse { who: Who::WindowServer, now: Some(0.5), average: None, peak: None, memory: 7 };
    let minute = Minute { freesky: Some(0.25), window_server: None };
    let timing = Timing { what: Timed::Model, count: 3, failed: 1, average_ms: 900, longest_ms: 1200 };
    let incident = Incident {
        kind: IncidentKind::Fault,
        held: None,
        part: Some(Part::Speech),
        fault: Some(Fault::RateLimited),
        last_action: None,
        count: 2,
        minutes_ago: 5,
    };
    let report = Diagnostics {
        processes: vec![server],
        minutes: vec![minute],
        timings: vec![timing],
        incidents: vec![incident],
    };
    let diagnostics = concat!(
        r#"{"type":"diagnostics","report":{"processes":[{"who":"window_server","now":0.5,"average":null,"peak":null,"#,
        r#""memory":7}],"minutes":[{"freesky":0.25,"window_server":null}],"timings":[{"what":"model","count":3,"failed":1,"#,
        r#""average_ms":900,"longest_ms":1200}],"incidents":[{"kind":"fault","held":null,"part":"speech","#,
        r#""fault":"rate_limited","last_action":null,"count":2,"minutes_ago":5}]}}"#
    );
    assert_eq!(json(&Event::Diagnostics { report: Box::new(report.clone()) }), diagnostics);
    let read: Event = serde_json::from_str(diagnostics).unwrap();
    assert_eq!(read, Event::Diagnostics { report: Box::new(report) });
    let test: Command = serde_json::from_str(r#"{"type":"test_telemetry","signal":"metrics","endpoint":"x"}"#).unwrap();
    assert_eq!(test, Command::TestTelemetry { signal: Signal::Metrics, endpoint: "x".into() });
    let bytes = 279;
    for (setup, state) in [
        (OnDevice::Unsupported, r#"{"state":"unsupported"}"#),
        (OnDevice::Absent { bytes }, r#"{"state":"absent","bytes":279}"#),
        (
            OnDevice::Downloading { done: 85, bytes, waiting: true },
            r#"{"state":"downloading","done":85,"bytes":279,"waiting":true}"#,
        ),
        (
            OnDevice::Failed { why: SetupFault::NoRoom, needed: 400, bytes },
            r#"{"state":"failed","why":"no_room","needed":400,"bytes":279}"#,
        ),
        (OnDevice::Ready { bytes }, r#"{"state":"ready","bytes":279}"#),
    ] {
        assert_eq!(json(&Event::OnDevice { setup }), format!(r#"{{"type":"on_device","setup":{state}}}"#));
    }
    assert_eq!(json(&Event::OnDeviceNeeded), r#"{"type":"on_device_needed"}"#);
    let listen: Command = serde_json::from_str(r#"{"type":"listen_on_device"}"#).unwrap();
    let remove: Command = serde_json::from_str(r#"{"type":"remove_on_device"}"#).unwrap();
    assert_eq!((listen, remove), (Command::ListenOnDevice, Command::RemoveOnDevice));
    let chosen = r#"{"provider":"on_device","model":"granite-speech-5.0","coordinates":null}"#;
    assert_eq!(serde_json::to_string(&ModelRef::on_device()).unwrap(), chosen);
    let click: Action = serde_json::from_str(r#"{"type":"click","at":{"x":1,"y":2},"count":1}"#).unwrap();
    assert!(click.is_input());
}

#[test]
fn what_is_being_tried_out_is_off_and_pictures_travel_as_text() {
    let config: Config = toml::from_str("[general]\nonboarded = true").unwrap();
    assert!(!config.lab.inside_apps && !Config::default().lab.inside_apps);
    assert!(!config.lab.text_first && !Config::default().lab.text_first);
    let from_json: Config = serde_json::from_str("{}").unwrap();
    assert!(!from_json.lab.text_first && !from_json.lab.inside_apps);
    let from_partial: Config = serde_json::from_str(r#"{"lab":{}}"#).unwrap();
    assert!(!from_partial.lab.text_first);
    let enabled: Config = serde_json::from_str(r#"{"lab":{"text_first":true}}"#).unwrap();
    assert!(enabled.lab.text_first && !enabled.lab.inside_apps);

    let plain = Element {
        role: "button".into(),
        name: "Save".into(),
        bounds: None,
        focused: false,
        enabled: true,
        state: None,
    };
    let plain_json = serde_json::to_string(&plain).unwrap();
    assert!(!plain_json.contains("state"), "{plain_json}");
    assert_eq!(serde_json::from_str::<Element>(&plain_json).unwrap(), plain);
    let stateful = Element { state: Some("\"Bern\"".into()), ..plain };
    let stateful_json = serde_json::to_string(&stateful).unwrap();
    assert!(stateful_json.contains(r#""state":"\"Bern\"""#), "{stateful_json}");
    assert_eq!(serde_json::from_str::<Element>(&stateful_json).unwrap(), stateful);

    let picture = Picture { width: 2, height: 1, jpeg: Arc::from([0xff, 0xd8, 0xff]) };
    let event = Event::InsidePicture { picture };
    let text = serde_json::to_string(&event).unwrap();
    assert_eq!(text, r#"{"type":"inside_picture","picture":{"width":2,"height":1,"jpeg":"/9j/"}}"#);
    assert_eq!(serde_json::from_str::<Event>(&text).unwrap(), event);
    let inside = Event::Inside { app: Some("Notes".into()), waiting: false };
    assert_eq!(serde_json::to_string(&inside).unwrap(), r#"{"type":"inside","app":"Notes","waiting":false}"#);
}

#[test]
fn a_shell_that_does_not_say_that_it_notices_clicks_does_not() {
    let old = r#"{"desktop":"macOS 27.0","detects_takeover":true,"global_escape":true,"hides_own_windows":true,"excludes_apps":true,"overlays":true}"#;
    assert!(!serde_json::from_str::<Capabilities>(old).unwrap().notices_clicks);
    let new = old.replace('}', r#","notices_clicks":true}"#);
    assert!(serde_json::from_str::<Capabilities>(&new).unwrap().notices_clicks);
}

#[test]
fn updates_come_by_themselves_and_are_finished_versions() {
    let config: Config = toml::from_str("[general]\nonboarded = true").unwrap();
    assert_eq!(config.updates, Updates { automatic: true, channel: UpdateChannel::Stable });
    let chosen: Config = toml::from_str("[updates]\nautomatic = false\nchannel = \"nightly\"").unwrap();
    assert_eq!(chosen.updates, Updates { automatic: false, channel: UpdateChannel::Nightly });
}

#[test]
fn risk_only_escalates() {
    assert!(Risk::Navigate < Risk::Communicate && Risk::Communicate < Risk::Privileged);
    assert_eq!(Risk::Delete.max(Risk::Observe), Risk::Delete);
}

#[test]
fn irreversible_risks_are_never_allowed_by_default() {
    let safety = Safety::default();
    for risk in [Risk::Communicate, Risk::Agree, Risk::Delete, Risk::Purchase, Risk::Security] {
        assert_eq!(safety.decide(risk), Decision::Automatic, "{risk:?}");
    }
    for risk in [Risk::Credential, Risk::Privileged] {
        assert_eq!(safety.decide(risk), Decision::Deny, "{risk:?}");
    }
}

#[test]
fn neighbouring_displays_do_not_share_an_edge() {
    let (left, right) = (Rect::new(0.0, 0.0, 100.0, 50.0), Rect::new(100.0, 0.0, 100.0, 50.0));
    let edge = Point::new(100.0, 10.0);
    assert!(!left.contains(edge) && right.contains(edge));
}

mod erased {
    pub trait Json {
        fn json(&self) -> String;
    }
    impl<T: serde::Serialize> Json for T {
        fn json(&self) -> String {
            serde_json::to_string(self).unwrap()
        }
    }
}
