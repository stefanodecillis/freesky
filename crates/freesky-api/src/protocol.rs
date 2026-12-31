//! Messages between a UI shell and the core. The GTK shell uses the Rust types,
//! the Swift shell the same messages as JSON.

use std::{collections::BTreeMap, sync::Arc};

use serde::{Deserialize, Serialize};

use crate::{
    action::{Action, Risk},
    config::{Config, UsageLevel},
    geometry::{Point, Rect},
    model::{ModelInfo, Usage},
    platform::{Capabilities, Permission, PermissionStatus},
    speech::OnDevice,
    telemetry::{Diagnostics, Signal},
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
    /// Finds out whether it works, and only then keeps it. Replaces an attempt that is under way.
    Connect {
        to: Connection,
    },
    CancelConnect,
    /// Forgets the provider with its key or sign-in.
    Disconnect {
        provider: String,
    },
    ListModels {
        provider: String,
    },
    /// Chooses this computer itself for listening, and downloads what that needs, again after a failure.
    ListenOnDevice,
    /// Removes the download, and the choice with it. If that was not ready yet, whoever listened before does so again.
    RemoveOnDevice,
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
    /// Something for the agent to know in every task: a new entry, or another text for an old one.
    SaveMemory {
        id: Option<u64>,
        text: String,
        /// One that FreeSky had written itself comes back after it was removed.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        learned: bool,
    },
    RemoveMemory {
        id: u64,
    },
    /// Removes all of it.
    ResetMemory,
    /// Whether a receiver for OpenTelemetry takes these measurements at this address.
    TestTelemetry {
        signal: Signal,
        endpoint: String,
    },
    /// What the user's receivers want to see before they take anything: a token, or a header such as
    /// `X-Team: 7`. Goes to the credential store. `None` removes it.
    SetTelemetryToken {
        token: Option<String>,
    },
    /// The user is looking at the page with the measurements, or no longer.
    WatchDiagnostics {
        on: bool,
    },
}

/// A JPEG, in base64 where it is written as text.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    #[serde(with = "in_base64")]
    pub jpeg: Arc<[u8]>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}x{}, {} bytes)", self.width, self.height, self.jpeg.len())
    }
}

mod in_base64 {
    use std::sync::Arc;

    use base64::{Engine, engine::general_purpose::STANDARD};
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(data: &Arc<[u8]>, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&STANDARD.encode(data))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Arc<[u8]>, D::Error> {
        STANDARD.decode(String::deserialize(from)?).map(Into::into).map_err(D::Error::custom)
    }
}

/// One thing that is known about the user or the computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryEntry {
    pub id: u64,
    pub text: String,
    /// The agent has written it down, not the user.
    #[serde(default)]
    pub learned: bool,
}

impl MemoryEntry {
    /// Characters.
    pub const LONGEST: usize = 300;
    /// Everything goes along with every request, so there cannot be many.
    pub const MOST: usize = 40;
}

/// A way to get at models.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Connection {
    /// One of the services FreeSky knows, by the id of its preset. Without a key the user signs in
    /// with the browser, or it is a server on this computer.
    Service { service: String, key: Option<String> },
    /// Any other server, found by its address, as people write it.
    Server { address: String, key: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ConnectStep {
    /// The user goes on there.
    Browser {
        url: String,
    },
    Checking,
    /// It is in the settings now, under this id.
    Done {
        provider: String,
    },
    Failed {
        message: String,
        hint: Option<String>,
    },
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Speaker {
    User,
    Agent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hearing {
    /// Nobody speaks.
    #[default]
    Nothing,
    /// The user speaks, or has paused so briefly that they may go on.
    Speech,
    /// They have finished. What they said is being understood.
    Understanding,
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
    /// How far the listening is. The level alone does not tell whether what was said has been taken.
    Hearing {
        hearing: Hearing,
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
    /// How far [`Command::Connect`] is.
    Connecting {
        step: ConnectStep,
    },
    /// What a provider offers, best first.
    Models {
        provider: String,
        models: Vec<ModelInfo>,
        error: Option<String>,
    },
    /// How far listening on this computer is, at the start and after each change.
    OnDevice {
        setup: OnDevice,
    },
    /// The user has wanted the microphone, but nobody could listen before this computer has been set up for it.
    /// How far that is, [`Event::OnDevice`] says.
    OnDeviceNeeded,
    /// The session was closed some time ago, and what was said and answered in it is gone.
    SessionForgotten,
    /// Whether the display and the computer must stay on although nobody touches them, because of a
    /// long task. Off until this says otherwise.
    StayAwake {
        on: bool,
    },
    /// The agent works inside this application, behind what the user does. `None`: on the whole screen.
    Inside {
        app: Option<String>,
        /// It is not there yet: the application or the system may be asking the user.
        waiting: bool,
    },
    /// The last picture the agent has taken inside an application, for questions about it: the user may
    /// not see that window.
    InsidePicture {
        picture: Picture,
    },
    /// Everything that is kept, at the start and after each change.
    Memory {
        entries: Vec<MemoryEntry>,
        /// Why nothing has come of what the user has just wanted to change.
        #[serde(default)]
        refused: Option<String>,
    },
    /// What the environment has decided over the settings, once at the start.
    TelemetryOverruled {
        /// How much goes to FreeSky's makers.
        usage: Option<UsageLevel>,
        /// Where the user's own measurements go, for those it says something about. Empty for nowhere.
        receivers: BTreeMap<Signal, String>,
        /// It also says what the receivers want to see.
        #[serde(default)]
        token: bool,
    },
    /// What has become of [`Command::SetTelemetryToken`]. Whether there is one, the settings say.
    TelemetryToken {
        error: Option<String>,
    },
    TelemetryTested {
        signal: Signal,
        endpoint: String,
        error: Option<String>,
    },
    /// Every two seconds while the user is looking.
    Diagnostics {
        report: Box<Diagnostics>,
    },
    /// `hint` says what the user can do about it.
    Problem {
        message: String,
        hint: Option<String>,
    },
}
