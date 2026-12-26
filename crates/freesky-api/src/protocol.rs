//! Messages between a UI shell and the core. The GTK shell uses the Rust types,
//! the Swift shell the same messages as JSON.

use serde::{Deserialize, Serialize};

use crate::{
    action::{Action, Risk},
    config::Config,
    geometry::{Point, Rect},
    model::Usage,
    platform::{Capabilities, Permission, PermissionStatus},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    /// Nothing is captured and nothing is sent.
    #[default]
    Idle,
    Listening,
    Executing,
    HumanControl,
    AwaitingConfirmation,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// Opens a session: capture may start.
    Activate,
    /// Ends the session and every capture.
    Deactivate,
    /// A new task, or a correction to the running one.
    Instruct {
        text: String,
    },
    Stop,
    Pause,
    Resume,
    Answer {
        id: u64,
        approve: bool,
    },
    SetMicrophone {
        on: bool,
    },
    SetConfig {
        config: Box<Config>,
    },
    SetKey {
        provider: String,
        key: Option<String>,
    },
    TestProvider {
        provider: String,
        model: String,
    },
    /// Where FreeSky's own windows are. The agent may not click there.
    SetOwnWindows {
        rects: Vec<Rect>,
    },
    DismissOverlay {
        id: u64,
    },
    /// The user has pressed or scrolled there while something is drawn on the screen.
    Touched {
        at: Point,
        scrolled: bool,
    },
    RequestPermission {
        permission: Permission,
    },
    ResetMemory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speaker {
    User,
    Agent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayItem {
    pub id: u64,
    pub shape: OverlayShape,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OverlayShape {
    Highlight { bounds: Rect, label: Option<String> },
    Arrow { from: Point, to: Point, label: Option<String> },
    Note { at: Point, text: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ActionOutcome {
    Done,
    Failed {
        message: String,
    },
    /// Stopped by the user, a takeover or a newer instruction.
    Cancelled,
    /// Refused by the safety policy or by the user.
    Refused {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    State {
        state: SessionState,
    },
    /// `text` replaces the previous text of the same `id`.
    Message {
        id: u64,
        speaker: Speaker,
        text: String,
        done: bool,
    },
    ActionStarted {
        id: u64,
        action: Action,
        summary: String,
    },
    ActionFinished {
        id: u64,
        outcome: ActionOutcome,
    },
    /// The full set of overlays now on screen.
    Overlays {
        items: Vec<OverlayItem>,
    },
    /// Where the agent is pointing, for the visible agent cursor.
    AgentCursor {
        at: Point,
    },
    /// Input stays frozen until this is answered.
    ConfirmationNeeded {
        id: u64,
        message: String,
        risk: Risk,
    },
    ConfirmationClosed {
        id: u64,
    },
    /// Drives the indicator that must be visible whenever either is true.
    Capturing {
        screen: bool,
        microphone: bool,
    },
    MicrophoneLevel {
        level: f32,
    },
    /// Something was said, or sounded like it, and has been written down. Not what: this is for
    /// the log, to see whether words get lost.
    Transcribed {
        speech_ms: u32,
        characters: u32,
        took_ms: u32,
    },
    /// The agent has stopped because it needs to know something. The next instruction is the
    /// answer. The same text is in the conversation, as a message.
    Question {
        text: String,
    },
    TaskFinished {
        summary: String,
        /// What the user has to know and cannot see: what could not be done, or what went
        /// differently. That something is done they see for themselves, so it is not said.
        #[serde(default)]
        note: Option<String>,
        /// What the user wanted to know: shown large, for long enough to read it. `None` if there
        /// was nothing to tell.
        #[serde(default)]
        answer: Option<String>,
        usage: Usage,
    },
    Permission {
        permission: Permission,
        status: PermissionStatus,
    },
    Capabilities {
        capabilities: Capabilities,
    },
    ConfigChanged {
        config: Box<Config>,
    },
    KeyStatus {
        provider: String,
        present: bool,
    },
    ProviderTested {
        provider: String,
        model: String,
        error: Option<String>,
        latency_ms: u32,
    },
    /// The session was closed some time ago, and what was said and answered in it is gone.
    SessionForgotten,
    /// Whether the display and the computer must stay on although nobody touches them, because of a
    /// long task. Off until this says otherwise.
    StayAwake {
        on: bool,
    },
    /// The notes really are gone, after [`Command::ResetMemory`].
    MemoryCleared,
    /// `hint` says what the user can do about it.
    Problem {
        message: String,
        hint: Option<String>,
    },
}
