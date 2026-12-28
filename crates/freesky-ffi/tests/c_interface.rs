//! Uses the exported functions the way the Swift application does.

use std::{
    ffi::{CStr, CString, c_char, c_void},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering::SeqCst},
    },
    time::{Duration, Instant},
};

use freesky_ffi::{
    FreeSky, freesky_emergency_stop, freesky_motion_sheet, freesky_push_frame, freesky_reply, freesky_send,
    freesky_shutdown, freesky_start, host::FreeSkyHost,
};

#[derive(Default)]
struct Shell {
    core: AtomicPtr<FreeSky>,
    events: Mutex<Vec<String>>,
    requests: Mutex<Vec<String>>,
    capturing: AtomicBool,
    closed: AtomicBool,
    late: AtomicU32,
}

fn shell<'a>(context: *mut c_void) -> &'a Shell {
    let shell = unsafe { &*context.cast::<Shell>() };
    if shell.closed.load(SeqCst) {
        shell.late.fetch_add(1, SeqCst);
    }
    shell
}

fn text(json: *const c_char) -> String {
    unsafe { CStr::from_ptr(json) }.to_str().unwrap().into()
}

extern "C" fn event(context: *mut c_void, json: *const c_char) {
    shell(context).events.lock().unwrap().push(text(json));
}

extern "C" fn request(context: *mut c_void, id: u64, json: *const c_char) {
    let shell = shell(context);
    let request = text(json);
    let reply = if request.contains(r#""displays""#) {
        r#"{"ok":[{"id":1,"name":"","bounds":{"x":0,"y":0,"w":64,"h":64},"scale":1,"primary":true}]}"#
    } else {
        match request.as_str() {
            r#"{"type":"stop_capture"}"# => shell.capturing.store(false, SeqCst),
            r if r.starts_with(r#"{"type":"start_capture"#) => shell.capturing.store(true, SeqCst),
            _ => {}
        }
        if request.contains("permission") { r#"{"ok":"granted"}"# } else { r#"{"ok":null}"# }
    };
    shell.requests.lock().unwrap().push(request);
    // Like Swift, answer later and from another thread. The handle may not be stored yet.
    let context = context as usize;
    std::thread::spawn(move || {
        let shell = unsafe { &*(context as *const Shell) };
        while shell.core.load(SeqCst).is_null() {
            std::thread::yield_now();
        }
        let reply = CString::new(reply).unwrap();
        unsafe { freesky_reply(shell.core.load(SeqCst), id, reply.as_ptr()) };
    });
}

extern "C" fn input(context: *mut c_void, _: *const c_char) -> i32 {
    shell(context);
    0
}

extern "C" fn release_all(context: *mut c_void) {
    shell(context);
}

extern "C" fn play(context: *mut c_void, _: u32, _: *const i16, _: usize) {
    shell(context);
}

const CAPABILITIES: &CStr = c"{\"desktop\":\"test\",\"detects_takeover\":true,\"global_escape\":true,\"hides_own_windows\":true,\"excludes_apps\":true,\"overlays\":true}";

fn host(shell: &'static Shell) -> FreeSkyHost {
    let context = std::ptr::from_ref(shell).cast_mut().cast();
    FreeSkyHost { context, event, request, input, release_all, play }
}

fn directory() -> CString {
    static DIR: OnceLock<tempfile::TempDir> = OnceLock::new();
    let base = DIR.get_or_init(|| tempfile::tempdir().unwrap()).path();
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let directory = base.join(NEXT.fetch_add(1, SeqCst).to_string());
    std::fs::create_dir(&directory).unwrap();
    // A model that nobody has to answer for: the screen is looked at before the first request.
    let config = "[agent]\nprovider = \"none\"\nmodel = \"none\"\n[[providers]]\nid = \"none\"\nstyle = \"openai\"\n\
                  base_url = \"http://127.0.0.1:9/v1\"\nkeyless = true\n";
    std::fs::write(directory.join("config.toml"), config).unwrap();
    CString::new(directory.to_str().unwrap()).unwrap()
}

fn begin() -> (&'static Shell, *mut FreeSky) {
    let shell: &'static Shell = Box::leak(Box::default());
    let core = unsafe { freesky_start(directory().as_ptr(), CAPABILITIES.as_ptr(), std::ptr::null(), host(shell)) };
    assert!(!core.is_null());
    shell.core.store(core, SeqCst);
    (shell, core)
}

fn eventually(what: &str, check: impl Fn() -> bool) {
    let limit = Instant::now() + Duration::from_secs(5);
    while !check() {
        assert!(Instant::now() < limit, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn saw(shell: &Shell, part: &str) -> bool {
    shell.events.lock().unwrap().iter().any(|event| event.contains(part))
}

#[test]
fn a_session_opens_stops_and_shuts_down() {
    let (shell, core) = begin();
    assert!(unsafe { freesky_send(core, c"{\"type\":\"activate\"}".as_ptr()) });
    eventually("listening", || saw(shell, r#""state":"listening""#));
    assert!(!shell.capturing.load(SeqCst), "nobody needs a picture yet");
    assert!(unsafe { freesky_send(core, c"{\"type\":\"instruct\",\"text\":\"go\"}".as_ptr()) });
    eventually("capture", || shell.capturing.load(SeqCst));
    let pixels = [0u8; 64 * 64 * 4];
    unsafe {
        freesky_push_frame(core, 1, 1, 64, 64, 256, pixels.as_ptr(), pixels.len(), f64::NAN, f64::NAN);
        // Says more rows than it brings: must be ignored, not read out of bounds.
        freesky_push_frame(core, 1, 2, 64, 6400, 256, pixels.as_ptr(), pixels.len(), 0.0, 0.0);
        freesky_emergency_stop(core);
    }
    eventually("idle", || {
        shell.events.lock().unwrap().last().is_some_and(|e| e.contains("idle")) || saw(shell, "idle")
    });
    eventually("capture ends", || !shell.capturing.load(SeqCst));
    unsafe { freesky_shutdown(core) };
    shell.closed.store(true, SeqCst);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(shell.late.load(SeqCst), 0);
}

#[test]
fn shutting_down_in_the_middle_lets_go_of_the_screen() {
    let (shell, core) = begin();
    unsafe {
        freesky_send(core, c"{\"type\":\"activate\"}".as_ptr());
        freesky_send(core, c"{\"type\":\"instruct\",\"text\":\"go\"}".as_ptr());
    }
    eventually("capture", || shell.capturing.load(SeqCst));
    let begun = Instant::now();
    unsafe { freesky_shutdown(core) };
    shell.closed.store(true, SeqCst);
    assert!(!shell.capturing.load(SeqCst), "still capturing");
    assert!(begun.elapsed() < Duration::from_millis(900), "{:?}", begun.elapsed());
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(shell.late.load(SeqCst), 0);
}

#[test]
fn calls_that_arrive_after_a_shutdown_do_nothing() {
    let (_, core) = begin();
    let core = core as usize;
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(move || {
                let (core, pixels) = (core as *mut FreeSky, [0u8; 64]);
                for id in 0..20_000 {
                    unsafe {
                        freesky_reply(core, id, c"{\"ok\":null}".as_ptr());
                        freesky_push_frame(core, 1, id, 4, 4, 16, pixels.as_ptr(), 64, 0.0, 0.0);
                        freesky_emergency_stop(core);
                    }
                }
            });
        }
        unsafe { freesky_shutdown(core as *mut FreeSky) };
    });
    let core = core as *mut FreeSky;
    assert!(!unsafe { freesky_send(core, c"{\"type\":\"stop\"}".as_ptr()) });
    unsafe { freesky_shutdown(core) };
}

#[test]
fn nonsense_is_refused() {
    let shell: &'static Shell = Box::leak(Box::default());
    unsafe {
        assert!(freesky_start(directory().as_ptr(), c"{}".as_ptr(), std::ptr::null(), host(shell)).is_null());
        assert!(freesky_start(std::ptr::null(), CAPABILITIES.as_ptr(), std::ptr::null(), host(shell)).is_null());
        freesky_shutdown(std::ptr::null_mut());
        assert!(!freesky_send(std::ptr::null(), c"{}".as_ptr()));
    }
    let (_, core) = begin();
    assert!(!unsafe { freesky_send(core, c"{\"type\":\"fly\"}".as_ptr()) });
    unsafe { freesky_shutdown(core) };
}

#[test]
fn an_animation_is_drawn_without_a_core() {
    let size = 16;
    let mut pixels = vec![0; (16 * size * 15 * size * 4) as usize];
    let mut draw = |name: &CStr, short: usize| unsafe {
        freesky_motion_sheet(name.as_ptr(), size, pixels.as_mut_ptr(), pixels.len() - short)
    };
    assert!(!draw(c"dragon", 0), "nobody knows this one");
    assert!(!draw(c"cloud", 4), "not the size of the sheet");
    assert!(draw(c"cloud", 0));
    assert!(pixels.iter().any(|byte| *byte > 0));
}

/// The header is written by hand, so check that it declares exactly what is exported.
#[test]
fn the_header_matches() {
    let names = |text: &str, before: &str| {
        let mut names: Vec<_> = text
            .split(before)
            .skip(1)
            .filter_map(|rest| rest.split('(').next())
            .filter(|name| name.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
            .map(String::from)
            .collect();
        names.sort();
        names.dedup();
        names
    };
    let header = include_str!("../include/freesky.h");
    let numbers = format!(
        "FREESKY_MOTION_COLUMNS = {}, FREESKY_MOTION_ROWS = {}, FREESKY_MOTION_FRAMES_PER_SECOND = {}",
        freesky_motion::COLUMNS,
        freesky_motion::ROWS,
        freesky_motion::FRAMES_PER_SECOND
    );
    assert!(header.contains(&numbers), "{numbers}");
    let code: String = header.lines().filter(|l| !l.trim().starts_with("//")).collect();
    assert_eq!(names(&code, "freesky_"), names(include_str!("../src/lib.rs"), "extern \"C\" fn freesky_"));
}
