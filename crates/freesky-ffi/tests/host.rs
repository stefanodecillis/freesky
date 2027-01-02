use std::{
    ffi::{CStr, c_char, c_void},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use freesky_api::{
    Frame, PixelFormat, Point,
    audio::AudioIo,
    platform::{Capabilities, CaptureOptions, InputEvent, Permission, Platform, PlatformError, SecretStore},
    telemetry::Held,
};
use freesky_ffi::host::{FreeSkyHost, HostPlatform};

/// Plays the Swift side: `answer` maps a request to its reply, `None` stays silent.
struct Shell {
    platform: OnceLock<Arc<HostPlatform>>,
    answer: fn(&str) -> Option<&'static str>,
    input_result: i32,
    seen: Mutex<Vec<String>>,
}

fn shell(context: *mut c_void) -> &'static Shell {
    unsafe { &*context.cast::<Shell>() }
}

fn text(pointer: *const c_char) -> String {
    unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned()
}

extern "C" fn event(context: *mut c_void, json: *const c_char) {
    shell(context).seen.lock().unwrap().push(text(json));
}

extern "C" fn request(context: *mut c_void, id: u64, json: *const c_char) {
    let shell = shell(context);
    let request = text(json);
    if let Some(reply) = (shell.answer)(&request) {
        shell.platform.get().unwrap().reply(id, reply);
    }
    shell.seen.lock().unwrap().push(request);
}

extern "C" fn input(context: *mut c_void, json: *const c_char) -> i32 {
    shell(context).seen.lock().unwrap().push(text(json));
    shell(context).input_result
}

extern "C" fn release_all(context: *mut c_void) {
    shell(context).seen.lock().unwrap().push("release_all".into());
}

extern "C" fn play(_: *mut c_void, _: u32, _: *const i16, _: usize) {}

fn start(answer: fn(&str) -> Option<&'static str>, input_result: i32) -> (&'static Shell, Arc<HostPlatform>) {
    let shell: &'static Shell =
        Box::leak(Box::new(Shell { platform: OnceLock::new(), answer, input_result, seen: Mutex::default() }));
    let host =
        FreeSkyHost { context: std::ptr::from_ref(shell).cast_mut().cast(), event, request, input, release_all, play };
    let capabilities = Capabilities {
        desktop: "test".into(),
        detects_takeover: true,
        global_escape: true,
        hides_own_windows: true,
        excludes_apps: true,
        overlays: true,
        own_keyboard: false,
        inside_apps: false,
        notices_clicks: false,
    };
    let platform = Arc::new(HostPlatform::new(host, capabilities));
    let _ = shell.platform.set(platform.clone());
    (shell, platform)
}

fn frame(display: u32, seq: u64) -> Frame {
    Frame {
        display,
        seq,
        captured_at: Instant::now(),
        width: 1,
        height: 1,
        stride: 4,
        format: PixelFormat::Bgra8,
        data: Arc::from([0u8; 4]),
        cursor: None,
    }
}

const OPTIONS: CaptureOptions = CaptureOptions { max_fps: 30, excluded_apps: Vec::new() };

#[tokio::test]
async fn answers_reach_the_caller() {
    let (shell, platform) = start(
        |request| match request {
            r#"{"type":"displays"}"# => Some(
                r#"{"ok":[{"id":1,"name":"Built-in","bounds":{"x":0,"y":0,"w":1512,"h":982},"scale":2,"primary":true}]}"#,
            ),
            r#"{"type":"get_secret","name":"openai"}"# => Some(r#"{"ok":null}"#),
            _ => Some(r#"{"error":{"kind":"permission_denied","permission":"microphone"}}"#),
        },
        0,
    );
    assert_eq!(platform.displays().await.unwrap()[0].scale, 2.0);
    assert_eq!(platform.get("openai").await.unwrap(), None);
    let refused = platform.start_input(24_000).await.unwrap_err();
    assert!(matches!(refused, PlatformError::PermissionDenied { permission: Permission::Microphone }));
    assert_eq!(shell.seen.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn input_is_handed_over_before_it_returns() {
    let (shell, platform) = start(|_| None, 0);
    platform.input(InputEvent::Text { grapheme: "è".into() }).await.unwrap();
    platform.release_all().await;
    assert_eq!(*shell.seen.lock().unwrap(), [r#"{"type":"text","grapheme":"è"}"#, "release_all"]);
}

#[tokio::test]
async fn a_missing_permission_is_named() {
    let (_, platform) = start(|_| None, 1);
    let error = platform.input(InputEvent::PointerMove { to: Point::new(1.0, 1.0) }).await.unwrap_err();
    assert!(matches!(error, PlatformError::PermissionDenied { permission: Permission::InputControl }));
}

#[tokio::test]
async fn an_application_the_user_has_taken_is_told_from_one_that_does_not_react() {
    for (code, words) in [(2, "did not accept"), (3, "using this application themselves"), (4, "call whole_screen")] {
        let (_, platform) = start(|_| None, code);
        let error = platform.input(InputEvent::Text { grapheme: "a".into() }).await.unwrap_err();
        assert!(error.to_string().contains(words), "{error}");
    }
}

#[tokio::test]
async fn a_silent_shell_cannot_hold_up_a_click() {
    let (_, platform) = start(|_| None, 0);
    let before = Instant::now();
    assert_eq!(platform.element_at(Point::new(5.0, 5.0)).await, None);
    assert!(before.elapsed() < Duration::from_millis(200));
    // Too late: must be ignored, not panic or reach a later request.
    platform.reply(1, r#"{"ok":null}"#);
}

#[tokio::test]
async fn the_window_under_the_pointer_is_known() {
    let (shell, platform) = start(
        |request| {
            (request == r#"{"type":"window_at","at":{"x":5.0,"y":6.0}}"#).then_some(
                r#"{"ok":{"app_id":"dev.freesky.FreeSky","app_name":"FreeSky","title":"Settings","bounds":null}}"#,
            )
        },
        0,
    );
    let window = platform.window_at(Point::new(5.0, 6.0)).await.unwrap();
    assert_eq!(window.app_id, freesky_api::platform::APP_ID);
    // A shell that does not know the question leaves it open.
    assert_eq!(platform.window_at(Point::new(1.0, 1.0)).await, None);
    assert_eq!(shell.seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn the_default_browser_is_known_if_the_shell_says_so() {
    let ask = |reply| async move { start(reply, 0).1.default_browser().await };
    let knows = |request: &str| (request == r#"{"type":"default_browser"}"#).then_some(r#"{"ok":"Helium"}"#);
    assert_eq!(ask(knows).await.as_deref(), Some("Helium"));
    assert_eq!(ask(|_| Some(r#"{"ok":null}"#)).await, None);
    assert_eq!(ask(|_| Some(r#"{"error":{"kind":"failed","message":"what?"}}"#)).await, None);
}

#[tokio::test]
async fn what_is_still_held_is_known_if_the_shell_says_so() {
    let ask = |reply| async move { start(reply, 0).1.held().await };
    let knows = |request: &str| (request == r#"{"type":"held"}"#).then_some(r#"{"ok":["voice_processing","kettle"]}"#);
    assert_eq!(ask(knows).await, [Held::VoiceProcessing]);
    assert_eq!(ask(|_| Some(r#"{"ok":[]}"#)).await, []);
    assert_eq!(ask(|_| Some(r#"{"error":{"kind":"failed","message":"what?"}}"#)).await, []);
}

#[tokio::test]
async fn a_malformed_reply_is_an_error() {
    let (_, platform) = start(|_| Some("nonsense"), 0);
    assert!(matches!(platform.displays().await, Err(PlatformError::Failed { .. })));
}

#[tokio::test]
async fn a_slow_reader_gets_the_newest_frame() {
    let (_, platform) = start(|_| Some(r#"{"ok":null}"#), 0);
    let mut frames = platform.start_capture(OPTIONS).await.unwrap();
    for seq in 1..=50 {
        platform.push_frame(frame(1, seq));
    }
    assert_eq!(frames.recv().await.unwrap().seq, 50);
}

#[tokio::test]
async fn frames_from_an_earlier_session_are_not_replayed() {
    let (_, platform) = start(|_| Some(r#"{"ok":null}"#), 0);
    drop(platform.start_capture(OPTIONS).await.unwrap());
    platform.stop_capture().await;
    platform.push_frame(frame(1, 7));
    let mut frames = platform.start_capture(OPTIONS).await.unwrap();
    platform.push_frame(frame(1, 8));
    assert_eq!(frames.recv().await.unwrap().seq, 8);
}

#[tokio::test]
async fn microphone_audio_stops_with_the_receiver() {
    let (_, platform) = start(|_| Some(r#"{"ok":null}"#), 0);
    let mut audio = platform.start_input(16_000).await.unwrap();
    platform.push_audio(&[1, 2, 3]);
    assert_eq!(audio.recv().await.unwrap(), [1, 2, 3]);
    drop(audio);
    platform.push_audio(&[4]);
    platform.push_audio(&[5]);
}

#[tokio::test]
async fn the_shell_is_told_where_the_agent_goes() {
    let (shell, platform) = start(
        |request| match request {
            r#"{"type":"work_inside","app":"Mail"}"# => {
                Some(r#"{"ok":{"app_id":"com.apple.mail","app_name":"Mail","title":"Inbox","bounds":null}}"#)
            }
            r#"{"type":"work_inside","app":"None"}"# => Some(r#"{"error":{"kind":"failed","message":"no window"}}"#),
            _ => Some(r#"{"ok":null}"#),
        },
        0,
    );
    assert_eq!(platform.work_inside("Mail").await.unwrap().app_id, "com.apple.mail");
    assert_eq!(platform.work_inside("None").await.unwrap_err().to_string(), "no window");
    platform.leave_app().await;
    assert_eq!(shell.seen.lock().unwrap().last().unwrap(), r#"{"type":"leave_app"}"#);
}

#[tokio::test]
async fn visible_windows_and_element_states_come_from_the_shell() {
    let (shell, platform) = start(
        |request| {
            (request == r#"{"type":"in_sight","limit":400}"#).then_some(
                r#"{"ok":[{"window":{"app_id":"com.apple.Safari","app_name":"Safari","title":"Docs","bounds":{"x":0,"y":25,"w":1200,"h":800}},"elements":[{"role":"text_field","name":"Search","bounds":{"x":20,"y":40,"w":200,"h":28},"focused":true,"enabled":true,"state":"\"rust\""}]}]}"#,
            )
        },
        0,
    );
    let seen = platform.in_sight(400).await;
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0.app_name, "Safari");
    assert_eq!(seen[0].1.len(), 1);
    assert_eq!(seen[0].1[0].state.as_deref(), Some("\"rust\""));
    assert_eq!(shell.seen.lock().unwrap().as_slice(), [r#"{"type":"in_sight","limit":400}"#]);

    let (_, failing) = start(|_| Some(r#"{"error":{"kind":"failed","message":"busy"}}"#), 0);
    assert!(failing.in_sight(400).await.is_empty());
}
