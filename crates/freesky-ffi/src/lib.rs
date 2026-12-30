//! Hosts the FreeSky core inside a native application. See `include/freesky.h`.

pub mod host;

use std::{
    ffi::{CStr, c_char},
    path::PathBuf,
    sync::{Arc, RwLock},
    time::{Duration, Instant},
};

use freesky_api::{
    Command, Frame, PixelFormat, Point,
    platform::{Capabilities, HumanActivity},
};
use freesky_app::CoreHandle;
use freesky_motion::WorkingAnimation;
use tokio::{runtime::Runtime, task::JoinHandle};

use host::{FreeSkyHost, HostPlatform};

const SHUTDOWN_LIMIT: Duration = Duration::from_secs(1);

/// Never freed, only emptied. The shell answers from threads of its own, and one of them
/// may be on its way into a call while another shuts down. Keeping these few bytes makes
/// that harmless instead of a use after free.
pub struct FreeSky {
    platform: Arc<HostPlatform>,
    running: RwLock<Option<Running>>,
}

struct Running {
    runtime: Runtime,
    core: CoreHandle,
    events: JoinHandle<()>,
}

impl FreeSky {
    fn core(&self) -> Option<CoreHandle> {
        self.running.read().unwrap().as_ref().map(|running| running.core.clone())
    }
}

/// # Safety
/// `text` must be NULL or a NUL-terminated string.
unsafe fn read<'a>(text: *const c_char) -> Option<&'a str> {
    if text.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(text) }.to_str().ok()
}

fn start(config_dir: &str, capabilities: &str, version: Option<&str>, host: FreeSkyHost) -> Result<FreeSky, String> {
    let capabilities: Capabilities = serde_json::from_str(capabilities).map_err(|e| format!("capabilities: {e}"))?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .thread_name("freesky")
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let platform = Arc::new(HostPlatform::new(host, capabilities));
    let _inside = runtime.enter();
    let (core, mut events) = freesky_app::start(
        platform.clone(),
        platform.clone(),
        platform.clone(),
        PathBuf::from(config_dir),
        // On macOS this is the place for both.
        PathBuf::from(config_dir),
        version.map(String::from),
    );
    let shell = platform.clone();
    let events = runtime.spawn(async move {
        while let Some(event) = events.recv().await {
            shell.emit(&event);
        }
    });
    drop(_inside);
    Ok(FreeSky { platform, running: RwLock::new(Some(Running { runtime, core, events })) })
}

/// # Safety
/// The strings must be NUL-terminated, and `host` must stay valid until `freesky_shutdown`. Only `version` may
/// be NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn freesky_start(
    config_dir: *const c_char,
    capabilities: *const c_char,
    version: *const c_char,
    host: FreeSkyHost,
) -> *mut FreeSky {
    let (Some(config_dir), Some(capabilities)) = (unsafe { read(config_dir) }, unsafe { read(capabilities) }) else {
        eprintln!("freesky_start: an argument is missing or not UTF-8");
        return std::ptr::null_mut();
    };
    match start(config_dir, capabilities, unsafe { read(version) }, host) {
        Ok(core) => Box::into_raw(Box::new(core)),
        Err(error) => {
            eprintln!("freesky_start: {error}");
            std::ptr::null_mut()
        }
    }
}

/// # Safety
/// `core` must come from `freesky_start`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn freesky_shutdown(core: *const FreeSky) {
    let Some(shell) = (unsafe { core.as_ref() }) else { return };
    let Some(Running { runtime, core, events }) = shell.running.write().unwrap().take() else { return };
    core.send(Command::Deactivate);
    drop(core);
    // The event stream ends when the core has let go of the screen and the microphone.
    let _ = runtime.block_on(async { tokio::time::timeout(SHUTDOWN_LIMIT, events).await });
    shell.platform.disconnect();
    runtime.shutdown_background();
}

/// # Safety
/// `core` must come from `freesky_start`; `command` must be NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn freesky_send(core: *const FreeSky, command: *const c_char) -> bool {
    let (Some(core), Some(command)) = (unsafe { core.as_ref() }, unsafe { read(command) }) else { return false };
    match serde_json::from_str(command) {
        Ok(command) => {
            let core = core.core();
            if let Some(core) = &core {
                core.send(command);
            }
            core.is_some()
        }
        // Without the text: it may hold a key or what the user wrote.
        Err(error) => {
            eprintln!("freesky_send: malformed command at column {}", error.column());
            false
        }
    }
}

/// # Safety
/// `core` must come from `freesky_start`; `reply` must be NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn freesky_reply(core: *const FreeSky, id: u64, reply: *const c_char) {
    if let Some(core) = unsafe { core.as_ref() } {
        core.platform.reply(id, unsafe { read(reply) }.unwrap_or_default());
    }
}

/// # Safety
/// `core` must come from `freesky_start`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn freesky_emergency_stop(core: *const FreeSky) {
    if let Some(core) = unsafe { core.as_ref() }.and_then(FreeSky::core) {
        core.emergency_stop();
    }
}

/// # Safety
/// `core` must come from `freesky_start`; `pixels` must hold `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn freesky_push_frame(
    core: *const FreeSky,
    display: u32,
    seq: u64,
    width: u32,
    height: u32,
    stride: u32,
    pixels: *const u8,
    length: usize,
    cursor_x: f64,
    cursor_y: f64,
) {
    let Some(core) = (unsafe { core.as_ref() }) else { return };
    if pixels.is_null() || (length as u64) < u64::from(stride) * u64::from(height) {
        return;
    }
    let data = Arc::from(unsafe { std::slice::from_raw_parts(pixels, length) });
    let cursor = (cursor_x.is_finite() && cursor_y.is_finite()).then(|| Point::new(cursor_x, cursor_y));
    let (captured_at, format) = (Instant::now(), PixelFormat::Bgra8);
    core.platform.push_frame(Frame { display, seq, captured_at, width, height, stride, format, data, cursor });
}

/// # Safety
/// `core` must come from `freesky_start`; `samples` must hold `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn freesky_push_audio(core: *const FreeSky, samples: *const i16, count: usize) {
    if let Some(core) = unsafe { core.as_ref() }
        && !samples.is_null()
    {
        core.platform.push_audio(unsafe { std::slice::from_raw_parts(samples, count) });
    }
}

/// # Safety
/// `core` must come from `freesky_start`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn freesky_human_activity(core: *const FreeSky, kind: i32) {
    let Some(core) = (unsafe { core.as_ref() }) else { return };
    match kind {
        0 => core.platform.human_activity(HumanActivity::Pointer),
        1 => core.platform.human_activity(HumanActivity::Keyboard),
        2 => {
            // At once, not when the core next looks at its messages.
            if let Some(core) = core.core() {
                core.emergency_stop();
            }
            core.platform.human_activity(HumanActivity::EmergencyStop);
        }
        _ => {}
    }
}

/// # Safety
/// `animation` must be NUL-terminated; `pixels` must have room for `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn freesky_motion_sheet(
    animation: *const c_char,
    size: u32,
    pixels: *mut u8,
    length: usize,
) -> bool {
    let name = unsafe { read(animation) }.unwrap_or_default();
    let Ok(animation) = serde_json::from_value::<WorkingAnimation>(name.into()) else { return false };
    if pixels.is_null() || length != freesky_motion::sheet_length(size) {
        return false;
    }
    freesky_motion::draw_sheet(animation, size, unsafe { std::slice::from_raw_parts_mut(pixels, length) })
}
