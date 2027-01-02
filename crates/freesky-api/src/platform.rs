//! What an operating system has to provide.
//!
//! Input is deliberately primitive. The core breaks a click into move, press and
//! release and checks for a stop before each one, so nothing below this trait can
//! keep acting after the user has said no.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc};

use crate::{
    action::MouseButton,
    frame::Frame,
    geometry::{DisplayInfo, Point, Rect},
    telemetry::Held,
};

/// FreeSky's own bundle identifier and Wayland app id. The agent may not type into it.
pub const APP_ID: &str = "dev.freesky.FreeSky";

/// Key names accepted in actions, beside any single printable character.
/// `mod` is Command on macOS and Control elsewhere.
pub const KEY_NAMES: &[&str] = &[
    "mod",
    "ctrl",
    "alt",
    "shift",
    "super",
    "enter",
    "tab",
    "escape",
    "space",
    "backspace",
    "delete",
    "insert",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "page_up",
    "page_down",
    "caps_lock",
    "print_screen",
    "menu",
    "f1",
    "f2",
    "f3",
    "f4",
    "f5",
    "f6",
    "f7",
    "f8",
    "f9",
    "f10",
    "f11",
    "f12",
];

#[derive(Debug, Clone, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlatformError {
    #[error("{permission:?} permission is missing")]
    PermissionDenied { permission: Permission },
    #[error("not supported here: {what}")]
    Unsupported { what: String },
    #[error("the desktop session ended: {reason}")]
    SessionLost { reason: String },
    #[error("{message}")]
    Failed { message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    ScreenCapture,
    InputControl,
    Microphone,
    /// Reading the names of controls.
    Accessibility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionStatus {
    Granted,
    Denied,
    /// The system will ask when it is first used.
    NotDetermined,
    /// This desktop has no such capability.
    Unavailable,
}

/// One indivisible input event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InputEvent {
    PointerMove {
        to: Point,
    },
    /// `click_count` lets the OS recognise double and triple clicks.
    Button {
        button: MouseButton,
        down: bool,
        at: Point,
        click_count: u8,
    },
    /// Wheel notches, same signs as [`crate::Action::Scroll`].
    Scroll {
        dx: f64,
        dy: f64,
    },
    /// A name from [`KEY_NAMES`] or one printable character.
    Key {
        key: String,
        down: bool,
    },
    /// One grapheme, typed regardless of keyboard layout.
    Text {
        grapheme: String,
    },
}

/// The user touched the machine. Never sent for events FreeSky injected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HumanActivity {
    Pointer,
    Keyboard,
    /// Escape pressed twice within a second.
    EmergencyStop,
}

/// In [`Element::name`] when a window has more content below what is visible.
pub const GOES_ON_BELOW: &str = "(there is more further down — scroll down to see it)";
/// In [`Element::name`] when a window has more content above what is visible.
pub const GOES_ON_ABOVE: &str = "(there is more further up — scroll up to see it)";

/// A control, as described by the accessibility tree.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Element {
    /// Toolkit-neutral, lower case: `button`, `text_field`, `password_field`, `link`…
    pub role: String,
    pub name: String,
    /// `None` when the desktop does not reveal window positions.
    pub bounds: Option<Rect>,
    pub focused: bool,
    pub enabled: bool,
    /// What the control holds or is set to (a field's value, `"on"`/`"off"`, `"selected"`, `"open"`),
    /// if the desktop exposes it. Never set for password fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct WindowInfo {
    /// Bundle identifier on macOS, app id on Linux.
    pub app_id: String,
    pub app_name: String,
    pub title: String,
    pub bounds: Option<Rect>,
}

/// What this desktop can do, so the core and the UI can adapt and say so.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Capabilities {
    /// For people: "GNOME 48 (Wayland)".
    pub desktop: String,
    /// Manual mouse or keyboard use is noticed. It pauses the agent only if they have to share these,
    /// see `own_keyboard`.
    pub detects_takeover: bool,
    /// Escape twice works while another application has the keyboard.
    pub global_escape: bool,
    /// FreeSky's own windows are left out of captured frames.
    pub hides_own_windows: bool,
    /// Excluded applications can be blanked without stopping the whole capture.
    pub excludes_apps: bool,
    pub overlays: bool,
    /// The agent has a pointer and a keyboard of its own: its clicks and keys reach the application it
    /// works in, whatever the user clicks on or types to. So the user is never in its way, and does not
    /// pause it by using theirs.
    #[serde(default)]
    pub own_keyboard: bool,
    /// The agent can also work inside one application, see [`Platform::work_inside`].
    #[serde(default)]
    pub inside_apps: bool,
    /// What the user clicks while something is drawn on the screen is reported, with
    /// [`crate::Command::Touched`]. Without it, only their own words tell the agent that they are done.
    #[serde(default)]
    pub notices_clicks: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureOptions {
    pub max_fps: u32,
    /// App ids that must never appear in a frame.
    pub excluded_apps: Vec<String>,
}

#[async_trait]
pub trait Platform: Send + Sync {
    fn capabilities(&self) -> Capabilities;
    async fn permission(&self, permission: Permission) -> PermissionStatus;
    /// Shows the system prompt or opens the right settings page.
    async fn request_permission(&self, permission: Permission) -> Result<PermissionStatus, PlatformError>;

    async fn displays(&self) -> Result<Vec<DisplayInfo>, PlatformError>;

    /// Streams frames of every display until the receiver is dropped or
    /// [`Platform::stop_capture`] returns. A slow reader loses old frames, not new ones.
    async fn start_capture(&self, options: CaptureOptions) -> Result<mpsc::Receiver<Frame>, PlatformError>;
    async fn stop_capture(&self);
    /// Nothing is recorded any more, but [`Platform::start_capture`] will follow within the same
    /// task and should be quick. Whatever the user has agreed to stays. If they take it back
    /// meanwhile, the next start fails instead of asking them again.
    async fn pause_capture(&self) {
        self.stop_capture().await;
    }

    /// Performs one event and returns once the OS has accepted it.
    async fn input(&self, event: InputEvent) -> Result<(), PlatformError>;
    /// Lets go of every button and key still held. Must be safe to call at any time.
    async fn release_all(&self);

    /// Starts watching for the user. Subscribing twice gives two receivers.
    fn human_activity(&self) -> broadcast::Receiver<HumanActivity>;

    async fn active_window(&self) -> Option<WindowInfo>;
    /// The topmost window at a position. `None` if there is none or the desktop does not say.
    async fn window_at(&self, _at: Point) -> Option<WindowInfo> {
        None
    }
    /// Must answer within 50 ms or return `None`: it runs before a click.
    async fn element_at(&self, at: Point) -> Option<Element>;
    async fn focused_element(&self) -> Option<Element>;
    /// Visible, actionable controls of the active window, at most `limit`.
    async fn elements(&self, limit: usize) -> Vec<Element>;
    /// Every visible window with its controls, the active one first.
    async fn in_sight(&self, limit: usize) -> Vec<(WindowInfo, Vec<Element>)> {
        match self.active_window().await {
            Some(window) => vec![(window, self.elements(limit).await)],
            None => Vec::new(),
        }
    }

    async fn open_app(&self, name: &str) -> Result<(), PlatformError>;

    /// From now on displays, capture, input, windows and controls are those of one window of this
    /// application, wherever it is and whatever lies over it. There is one display, and it is that window.
    /// Neither the user's pointer nor their keyboard nor the order of their windows is touched. What the
    /// user does and what they have permitted is still about the whole computer, and so is
    /// [`Platform::capabilities`]. The caller has stopped recording and let go of everything before.
    ///
    /// May take as long as the user needs to agree. If it fails, nothing has changed. The answer says
    /// which application it has become.
    async fn work_inside(&self, _app: &str) -> Result<WindowInfo, PlatformError> {
        Err(PlatformError::Unsupported { what: "working inside one application".into() })
    }

    /// Back to the whole computer. Cannot fail, and is quick.
    async fn leave_app(&self) {}

    /// What the agent should know about where it works and cannot see in the picture. Only asked while it
    /// is inside an application.
    async fn app_notes(&self) -> Option<String> {
        None
    }

    /// Gives up what was kept so that the user need not agree again. The agent has left before.
    async fn forget_apps(&self) {}

    /// What the user has chosen to open web pages with, by a name that [`Platform::open_app`] knows.
    /// `None` if they have not chosen or the desktop does not say.
    async fn default_browser(&self) -> Option<String> {
        None
    }

    /// What of the system FreeSky still holds, as the system sees it and not as FreeSky remembers it.
    async fn held(&self) -> Vec<Held> {
        vec![]
    }
}

/// Keeps API keys in the system's credential store.
#[async_trait]
pub trait SecretStore: Send + Sync {
    async fn get(&self, name: &str) -> Result<Option<String>, PlatformError>;
    async fn set(&self, name: &str, value: &str) -> Result<(), PlatformError>;
    async fn delete(&self, name: &str) -> Result<(), PlatformError>;
}
