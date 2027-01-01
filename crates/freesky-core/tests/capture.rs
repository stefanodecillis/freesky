//! On-demand screen capture: only record when a picture is actually needed,
//! without weakening click checks, settle timing, exclusions, or stop safety.

mod common;

use std::{sync::atomic::Ordering::SeqCst, time::Duration};

use common::*;
use freesky_api::{
    Command, Event, Point, SessionState,
    config::{Decision, ModelRef},
    model::{ModelError, Part, Turn},
    platform::{HumanActivity, Permission, PlatformError},
};
use serde_json::json;
use tokio::time::{Instant, sleep};

#[tokio::test(start_paused = true)]
async fn idle_and_listening_never_capture() {
    let mut cfg = config();
    cfg.transcriber = Some(ModelRef { provider: "mock".into(), model: "ears".into(), coordinates: None });
    cfg.voice.listen_on_open = true;
    let mut rig = Rig::with(cfg, [vec![finish()]]);

    // Idle before activation.
    sleep(Duration::from_secs(5)).await;
    assert!(rig.desktop.captures.lock().unwrap().is_empty());
    assert!(!rig.desktop.capturing.load(SeqCst));

    // Listening with bar open and microphone active.
    rig.core.send(Command::Activate);
    rig.state(SessionState::Listening).await;
    rig.eventually("microphone starts", |r| r.audio.microphone.lock().unwrap().is_some()).await;
    sleep(Duration::from_secs(10)).await;
    assert!(rig.desktop.captures.lock().unwrap().is_empty(), "listening must not capture the screen");
    assert!(!rig.desktop.capturing.load(SeqCst));
    assert!(!rig.seen.iter().any(|e| matches!(e, Event::Capturing { screen: true, .. })));

    // After a task finishes and returns to Listening, capture is off again.
    rig.instruct("check");
    rig.finished().await;
    rig.state(SessionState::Listening).await;
    assert!(!rig.desktop.capturing.load(SeqCst));
    let starts_after_task = rig.desktop.captures.lock().unwrap().len();
    sleep(Duration::from_secs(10)).await;
    assert_eq!(rig.desktop.captures.lock().unwrap().len(), starts_after_task);
    assert!(!rig.desktop.capturing.load(SeqCst));
    assert_eq!(rig.desktop.stops.load(SeqCst), 0, "session stays open while bar is open");

    rig.core.send(Command::Deactivate);
    rig.state(SessionState::Idle).await;
    rig.eventually("full stop", |r| r.desktop.stops.load(SeqCst) == 1).await;
}

#[tokio::test(start_paused = true)]
async fn nothing_is_captured_while_waiting_for_the_model() {
    let mut rig = Rig::new([
        vec![Say::Pause(5_000), click(100, 100), Say::Pause(15_000), click(200, 100)],
        vec![Say::Pause(5_000), finish()],
    ]);
    rig.begin("do two clicks");

    // Waiting for the first model reply (5 s pause).
    rig.eventually("first request sent", |r| r.requests() == 1).await;
    assert!(!rig.desktop.capturing.load(SeqCst), "capture must be off before waiting on model");
    sleep(Duration::from_secs(3)).await;
    assert!(!rig.desktop.capturing.load(SeqCst), "capture must stay off during model wait");

    // First click runs; during the 15 s pause before the second streamed call, capture settles and pauses.
    rig.eventually("first click done", |r| r.desktop.clicks().len() == 1).await;
    sleep(Duration::from_secs(3)).await;
    assert!(!rig.desktop.capturing.load(SeqCst), "capture must pause during long streaming gaps");

    // Waiting for the second model reply (5 s pause).
    rig.eventually("second request sent", |r| r.requests() == 2).await;
    assert!(!rig.desktop.capturing.load(SeqCst), "capture must be off during second model wait");
    sleep(Duration::from_secs(3)).await;
    assert!(!rig.desktop.capturing.load(SeqCst));

    rig.finished().await;
    assert!(!rig.desktop.capturing.load(SeqCst));
    // Over ~25 s of model waits, active recording time should be a small fraction.
    assert!(rig.desktop.recorded() < Duration::from_secs(4), "recorded {:?}", rig.desktop.recorded());
}

#[tokio::test(start_paused = true)]
async fn nothing_is_captured_during_confirmation_automatic_check_wait_backoff_or_human_control() {
    // 1. Confirmation dialog (waiting for yes/no).
    let send = Say::Call("click", json!({"x": 50, "y": 50, "why": "Send"}));
    let mut rig = Rig::new([vec![send], vec![finish()]]);
    rig.desktop.under_pointer("button", "Send");
    rig.begin("send");
    let (id, _) = rig.confirmation().await;
    rig.state(SessionState::AwaitingConfirmation).await;
    assert!(!rig.desktop.capturing.load(SeqCst), "must not capture while awaiting confirmation");
    sleep(Duration::from_secs(10)).await;
    assert!(!rig.desktop.capturing.load(SeqCst));
    rig.core.send(Command::Answer { id, approve: true });
    rig.finished().await;
    assert_eq!(rig.desktop.clicks().len(), 1);
    assert!(!rig.desktop.capturing.load(SeqCst));

    // 2. Automatic safety check (`is_asked_for`, takes 1 s in mock).
    let mut cfg = config();
    cfg.safety.communicate = Decision::Automatic;
    let mut rig = Rig::with(cfg, [vec![Say::Call("click", json!({"x": 50, "y": 50, "why": "Send"}))], vec![finish()]]);
    *rig.models.verdict.lock().unwrap() = "GO";
    rig.desktop.under_pointer("button", "Send");
    rig.begin("send it");
    rig.eventually("safety check in flight", |r| !r.models.checks.lock().unwrap().is_empty()).await;
    assert!(!rig.desktop.capturing.load(SeqCst), "must not capture during automatic safety check");
    rig.finished().await;
    assert_eq!(rig.desktop.clicks().len(), 1);

    // 3. A wait that the screen cannot end: the time itself is meant.
    let exactly = Say::Call("wait", json!({"ms": 5000, "exact": true}));
    let mut rig = Rig::new([vec![click(10, 10), exactly], vec![finish()]]);
    rig.begin("click and wait");
    rig.until("wait started", |e| {
        matches!(e, Event::ActionStarted { action: freesky_api::Action::Wait { .. }, .. }).then_some(())
    })
    .await;
    sleep(Duration::from_millis(500)).await;
    assert!(!rig.desktop.capturing.load(SeqCst), "must not capture while the time itself is meant");
    rig.finished().await;

    // 4. Retry backoff after transient rate limit (even when capture was active after a click).
    let limited = Say::Fail(ModelError::RateLimited { retry_after: Some(Duration::from_secs(5)) });
    let mut rig = Rig::new([vec![click(10, 10), Say::Pause(200), limited], vec![finish()]]);
    rig.begin("go");
    rig.eventually("click before error", |r| r.desktop.clicks().len() == 1).await;
    sleep(Duration::from_secs(2)).await;
    assert!(!rig.desktop.capturing.load(SeqCst), "must not capture during retry backoff");
    rig.finished().await;

    // 5. Pause and user takeover (HumanControl).
    let mut rig = Rig::new([vec![click(10, 10), Say::Hang], vec![finish()]]);
    rig.begin("go");
    rig.eventually("click", |r| r.desktop.clicks().len() == 1).await;
    rig.core.send(Command::Pause);
    rig.state(SessionState::HumanControl).await;
    rig.eventually("paused capture", |r| !r.desktop.capturing.load(SeqCst)).await;
    sleep(Duration::from_secs(10)).await;
    assert!(!rig.desktop.capturing.load(SeqCst), "must not capture during HumanControl");
    assert_eq!(rig.desktop.stops.load(SeqCst), 0, "HumanControl keeps portal session open");
    rig.core.send(Command::Resume);
    rig.finished().await;
    assert!(!rig.desktop.capturing.load(SeqCst));
}

#[tokio::test(start_paused = true)]
async fn click_checks_a_fresh_picture_and_never_clicks_blind() {
    // Case A: screen rewrites while capture is paused during model wait -> click is held back!
    let mut rig = Rig::new([vec![Say::Pause(2_000), click(100, 100)], vec![finish()]]);
    rig.desktop.rewrites.store(true, SeqCst);
    rig.begin("click it");
    rig.eventually("model asked", |r| r.requests() == 1).await;
    assert!(!rig.desktop.capturing.load(SeqCst));
    // Screen changes while capture is off, and capture takes its time to start again.
    rig.desktop.paint();
    rig.desktop.dialog_ms.store(1500, SeqCst);
    rig.finished().await;
    assert!(rig.desktop.clicks().is_empty(), "click must be held back when screen changed while paused");
    assert!(rig.told().contains("Something else is at that place"), "{}", rig.told());

    // Case B: capture fails right before the click -> click must be held back, never waved through!
    let mut rig = Rig::new([vec![Say::Pause(1_000), click(100, 100)], vec![finish()]]);
    rig.begin("click it");
    rig.eventually("model asked", |r| r.requests() == 1).await;
    *rig.desktop.fail_capture.lock().unwrap() =
        Some(PlatformError::PermissionDenied { permission: Permission::ScreenCapture });
    assert!(rig.problem().await.contains("cannot be seen"));
    assert!(rig.desktop.clicks().is_empty(), "must not click when fresh picture cannot be captured");
    // The next task tries again.
    *rig.desktop.fail_capture.lock().unwrap() = None;
    rig.state(SessionState::Listening).await;
    rig.instruct("again");
    rig.finished().await;

    // Case C: excluded app comes in front while paused before click -> click must be held back!
    let mut rig = Rig::new([vec![Say::Pause(1_000), click(100, 100)], vec![finish()]]);
    rig.desktop.capabilities.lock().unwrap().excludes_apps = false;
    rig.begin("click it");
    rig.eventually("model asked", |r| r.requests() == 1).await;
    *rig.desktop.window.lock().unwrap() = Some(window("com.bitwarden.desktop"));
    assert!(rig.problem().await.contains("bitwarden"));
    assert!(rig.desktop.clicks().is_empty(), "must not click while excluded app is in front");
    *rig.desktop.window.lock().unwrap() = Some(window("org.example.Editor"));
    rig.finished().await;
    assert!(rig.desktop.clicks().is_empty());
}

/// The first picture shows how it was before, so that the effect can be told from it.
#[tokio::test(start_paused = true)]
async fn an_input_waits_for_the_recording_and_the_next_picture_for_its_effect() {
    let mut rig = Rig::new([vec![Say::Pause(3000), type_text("a")], vec![finish()]]);
    rig.begin("write");
    rig.eventually("the model thinks", |r| r.requests() == 1 && !r.desktop.capturing.load(SeqCst)).await;
    rig.desktop.reacts.store(false, SeqCst);
    rig.desktop.dialog_ms.store(700, SeqCst);
    rig.eventually("the input", |r| !r.desktop.inputs().is_empty()).await;
    assert!(rig.desktop.capturing.load(SeqCst), "nobody would have seen what it does");
    let typed = Instant::now();
    sleep(Duration::from_millis(600)).await;
    assert_eq!(rig.requests(), 1, "the application has not reacted yet");
    rig.desktop.paint();
    rig.eventually("the next request", |r| r.requests() == 2).await;
    assert!(typed.elapsed() > Duration::from_millis(600), "{:?}", typed.elapsed());
    rig.finished().await;
}

#[tokio::test(start_paused = true)]
async fn after_an_input_the_model_never_gets_a_pre_reaction_picture() {
    // Simulate an app that reacts 450 ms after a click, plus a stray screen change (like a clock
    // tick) that happened while capture was paused during the model wait.
    let mut rig = Rig::new([vec![Say::Pause(1_000), click(100, 100)], vec![finish()]]);
    rig.desktop.reacts.store(false, SeqCst);
    rig.begin("click slow app");
    rig.eventually("model asked", |r| r.requests() == 1).await;
    assert!(!rig.desktop.capturing.load(SeqCst));

    // A clock tick changes the screen while capture is paused (same shapes, different shade so
    // whereabouts still allows the click, but changed_tiles would differ from turn 1's frame).
    rig.desktop.paint();
    let desktop = rig.desktop.clone();
    tokio::spawn(async move {
        // Wait for the click, then paint the application's real reaction 450 ms later.
        while desktop.clicks().is_empty() {
            sleep(Duration::from_millis(5)).await;
        }
        sleep(Duration::from_millis(450)).await;
        desktop.rewrites.store(true, SeqCst);
        desktop.paint();
    });

    let before_click = Instant::now();
    rig.eventually("second request sent", |r| r.requests() == 2).await;
    let elapsed = before_click.elapsed();
    // 1000 ms model pause + 450 ms reaction + at least 500 ms quiet (450 * 2.5 clamped to 800 ms)
    // = >= 2200 ms. If the pre-click clock tick had tricked settle, turn 2 would go out ~1500 ms.
    assert!(
        elapsed >= Duration::from_millis(2100),
        "second request went out too early ({elapsed:?}), before the app finished reacting"
    );
    // And the second request's image must be different from turn 1 (not the pre-reaction screen).
    {
        let requests = rig.models.requests.lock().unwrap();
        let image = |req: &freesky_api::model::ModelRequest| {
            req.turns.iter().rev().find_map(|t| {
                let parts = match t {
                    Turn::User(parts) => parts,
                    Turn::ToolResults { then, .. } => then,
                    Turn::Assistant { .. } => return None,
                };
                parts.iter().find_map(|p| match p {
                    Part::Image(img) => Some(img.data.clone()),
                    _ => None,
                })
            })
        };
        assert_ne!(image(&requests[0]), image(&requests[1]), "model received a pre-reaction picture");
    }
    rig.finished().await;
}

#[tokio::test(start_paused = true)]
async fn excluded_app_never_appears_in_first_frame_or_mid_capture() {
    // Case A: excluded app in front before start_capture -> start_capture is never even called.
    let mut rig = Rig::new([vec![finish()]]);
    rig.desktop.capabilities.lock().unwrap().excludes_apps = false;
    *rig.desktop.window.lock().unwrap() = Some(window("com.bitwarden.desktop"));
    rig.begin("go");
    assert!(rig.problem().await.contains("bitwarden"));
    sleep(Duration::from_secs(2)).await;
    assert!(rig.desktop.captures.lock().unwrap().is_empty(), "must not start capture while excluded app is in front");
    *rig.desktop.window.lock().unwrap() = Some(window("org.example.Editor"));
    rig.finished().await;
    assert_eq!(rig.desktop.captures.lock().unwrap().len(), 1);

    // Case B: excluded app comes to the front while start_capture is in flight -> no frame accepted,
    // capture pauses immediately.
    let mut rig = Rig::new([vec![finish()]]);
    rig.desktop.capabilities.lock().unwrap().excludes_apps = false;
    rig.desktop.dialog_ms.store(300, SeqCst);
    rig.begin("go");
    sleep(Duration::from_millis(100)).await;
    *rig.desktop.window.lock().unwrap() = Some(window("com.bitwarden.desktop"));
    assert!(rig.problem().await.contains("bitwarden"));
    assert_eq!(rig.requests(), 0, "no picture of the excluded app may reach the model");
    rig.eventually("capture paused", |r| !r.desktop.capturing.load(SeqCst)).await;
    rig.desktop.dialog_ms.store(0, SeqCst);
    *rig.desktop.window.lock().unwrap() = Some(window("org.example.Editor"));
    rig.finished().await;

    // Case C: excluded app comes to the front mid-capture (during settle after a click).
    let mut rig = Rig::new([vec![click(10, 10)], vec![finish()]]);
    rig.desktop.capabilities.lock().unwrap().excludes_apps = false;
    rig.desktop.reacts.store(false, SeqCst);
    rig.begin("go");
    rig.eventually("click done", |r| r.desktop.clicks().len() == 1).await;
    *rig.desktop.window.lock().unwrap() = Some(window("com.bitwarden.desktop"));
    assert!(rig.problem().await.contains("bitwarden"));
    rig.eventually("capture paused", |r| !r.desktop.capturing.load(SeqCst)).await;
    assert_eq!(rig.requests(), 1, "must not send a picture while Bitwarden is in front");
    *rig.desktop.window.lock().unwrap() = Some(window("org.example.Editor"));
    rig.finished().await;
}

#[tokio::test(start_paused = true)]
async fn stop_deactivate_and_pause_during_a_hanging_start_capture() {
    for how in ["stop", "deactivate", "pause", "takeover"] {
        let mut rig = Rig::new([vec![finish()]]);
        rig.desktop.hang_capture.store(true, SeqCst);
        rig.begin("go");
        rig.state(SessionState::Executing).await;
        // Let the coordinator enter the hanging start_capture.
        sleep(Duration::from_millis(500)).await;
        assert_eq!(rig.requests(), 0);
        match how {
            "stop" => {
                rig.core.send(Command::Stop);
                rig.state(SessionState::Idle).await;
                rig.eventually("stop_capture called", |r| r.desktop.stops.load(SeqCst) == 1).await;
            }
            "deactivate" => {
                rig.core.send(Command::Deactivate);
                rig.state(SessionState::Idle).await;
                rig.eventually("stop_capture called", |r| r.desktop.stops.load(SeqCst) == 1).await;
            }
            "pause" => {
                rig.core.send(Command::Pause);
                rig.state(SessionState::HumanControl).await;
                rig.eventually("pause_capture called", |r| r.desktop.pauses.load(SeqCst) == 1).await;
                assert_eq!(rig.desktop.stops.load(SeqCst), 0);
                // Resuming once the desktop responds works cleanly.
                rig.desktop.hang_capture.store(false, SeqCst);
                rig.core.send(Command::Resume);
                rig.finished().await;
            }
            _ => {
                // EmergencyStop hotkey works even before the first frame arrives.
                rig.desktop.human.send(HumanActivity::EmergencyStop).unwrap();
                rig.state(SessionState::Idle).await;
                rig.eventually("stop_capture called", |r| r.desktop.stops.load(SeqCst) == 1).await;
            }
        }
        assert!(!rig.desktop.capturing.load(SeqCst), "{how}");
    }
}

#[tokio::test(start_paused = true)]
async fn pause_keeps_portal_session_alive_and_stop_closes_it() {
    let think = || Say::Pause(500);
    let mut rig = Rig::new([vec![think(), click(10, 10)], vec![think(), finish()], vec![think(), finish()]]);
    rig.begin("task one");
    rig.finished().await;
    rig.state(SessionState::Listening).await;
    assert!(rig.desktop.pauses.load(SeqCst) >= 2, "paused between steps and after task");
    assert_eq!(rig.desktop.stops.load(SeqCst), 0, "portal session stays alive between tasks");

    // Second task in the same open session reuses it without ever calling stop_capture.
    rig.instruct("task two");
    rig.finished().await;
    assert_eq!(rig.desktop.stops.load(SeqCst), 0);

    // Only Stop / Deactivate closes the session completely.
    rig.core.send(Command::Stop);
    rig.state(SessionState::Idle).await;
    rig.eventually("stop_capture called", |r| r.desktop.stops.load(SeqCst) == 1).await;
}

#[tokio::test(start_paused = true)]
async fn capture_failure_and_stream_drop_end_cleanly() {
    // Failure on start_capture.
    let mut rig = Rig::new([vec![finish()]]);
    *rig.desktop.fail_capture.lock().unwrap() =
        Some(PlatformError::PermissionDenied { permission: Permission::ScreenCapture });
    rig.begin("go");
    assert!(rig.problem().await.contains("cannot be seen"));
    rig.state(SessionState::Listening).await;
    assert!(!rig.desktop.capturing.load(SeqCst));

    // Stream drops mid-capture (before first frame arrives).
    let mut rig = Rig::new([vec![finish()]]);
    rig.desktop.no_frames.store(true, SeqCst);
    rig.begin("go");
    rig.eventually("capture started", |r| r.desktop.capturing.load(SeqCst)).await;
    rig.desktop.drop_frames();
    assert!(rig.problem().await.contains("cannot be seen"));
    rig.state(SessionState::Listening).await;
    assert!(!rig.desktop.capturing.load(SeqCst));
}

#[tokio::test(start_paused = true)]
async fn display_hotplug_while_paused_is_handled() {
    // Display 2 is plugged in while paused -> next turn sees both displays.
    let mut rig = Rig::new([vec![Say::Pause(1_000), click(10, 10)], vec![finish()]]);
    rig.begin("go");
    rig.eventually("first request", |r| r.requests() == 1).await;
    assert!(!rig.desktop.capturing.load(SeqCst));
    rig.desktop.displays.lock().unwrap().push(display(2, 640.0));
    rig.finished().await;
    {
        let requests = rig.models.requests.lock().unwrap();
        assert!(format!("{:?}", requests[1].turns).contains("[Display 2]"));
    }

    // Display 2 is unplugged while paused -> click aimed at display 2 is held back promptly
    // (within OTHER_DISPLAYS_LIMIT, not 60 s) instead of clicking blind.
    let mut rig = Rig::new([vec![Say::Pause(500), click(700, 100)], vec![finish()]]);
    rig.desktop.displays.lock().unwrap().push(display(2, 640.0));
    rig.begin("go");
    rig.eventually("first request", |r| r.requests() == 1).await;
    // Display 2 disappears while capture is paused.
    rig.desktop.displays.lock().unwrap().retain(|d| d.id == 1);
    let begun = Instant::now();
    rig.finished().await;
    assert!(rig.desktop.clicks().is_empty(), "must not click a disconnected display");
    assert!(begun.elapsed() < Duration::from_secs(5), "took too long: {:?}", begun.elapsed());
}

#[tokio::test(start_paused = true)]
async fn ten_step_task_records_only_when_needed_without_flicker() {
    // Typical 10-step task: 9 clicks (1.5 s model wait each) + finish (1.5 s model wait).
    let mut script: Vec<Vec<Say>> = (0..9).map(|i| vec![Say::Pause(1_500), click(100 + i * 20, 100)]).collect();
    script.push(vec![Say::Pause(1_500), finish()]);

    let mut rig = Rig::new(script);
    let begun = Instant::now();
    rig.begin("complete ten steps");
    rig.finished().await;
    let total = begun.elapsed();
    let recorded = rig.desktop.recorded();

    assert_eq!(rig.desktop.clicks().len(), 9);
    assert!(!rig.desktop.capturing.load(SeqCst));

    // Indicator events must strictly alternate true/false, end false, and pulse once per capture
    // window (initial screenshot + 9 action steps = 10 pulses, zero flicker).
    let lights: Vec<bool> = rig
        .seen
        .iter()
        .filter_map(|e| match e {
            Event::Capturing { screen, .. } => Some(*screen),
            _ => None,
        })
        .collect();
    assert!(!lights.is_empty());
    assert!(lights.first() == Some(&true) && lights.last() == Some(&false), "{lights:?}");
    assert!(lights.windows(2).all(|w| w[0] != w[1]), "duplicate indicator transitions: {lights:?}");
    let pulses = lights.iter().filter(|on| **on).count();
    assert_eq!(pulses, 10, "expected 10 clean capture pulses (1 initial + 9 steps), got {pulses}");
    // Total task takes ~22 s (15 s model waits + settle); recording should stay under half.
    assert!(recorded < total / 2, "recorded too much of the task: recorded={recorded:?}, total={total:?}");
    assert_eq!(rig.desktop.clicks().last(), Some(&Point::new(260.0, 100.0)));
}
