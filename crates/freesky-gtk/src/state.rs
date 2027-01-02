//! Pure view-model state updated by `freesky_api::Event`s.
//!
//! Kept strictly free of GTK types so all state transitions, guards, and
//! presentation rules are covered by fast unit tests.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use freesky_api::{
    Action, Command, Config, Event, Point, Rect, Risk, SessionState,
    config::{ModelRef, UsageLevel},
    model::ModelInfo,
    platform::{Capabilities, Permission, PermissionStatus},
    protocol::{ActionOutcome, ConnectStep, Hearing, MemoryEntry, OverlayItem, OverlayShape, Picture, Speaker},
    speech::OnDevice,
    telemetry::{Diagnostics, Signal},
};

use freesky_update::{Status, rest::Use};

use crate::{ai, strings};

/// Maximum number of recent messages kept in memory (latest turn is shown
/// inline; older turns collapse behind the "Earlier" control).
pub const MAX_STORED_MESSAGES: usize = 20;

/// Confirmation cards ignore input during this window to prevent stray
/// keystrokes meant for another application from accepting or denying an action.
pub const CONFIRMATION_INPUT_GUARD_MS: u64 = 400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelMessage {
    pub id: u64,
    pub speaker: Speaker,
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingConfirmation {
    pub id: u64,
    pub message: String,
    pub risk: Risk,
    pub opened_at_ms: u64,
}

impl PendingConfirmation {
    /// Whether it is red, also at the bar.
    pub fn is_high_risk(&self) -> bool {
        matches!(self.risk, Risk::Delete | Risk::Purchase | Risk::Credential | Risk::Security | Risk::Privileged)
    }
}

/// What the user wanted to know, written on the desktop until it has been read, they close it, or go on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Canvas {
    /// Tells it from the same words written again.
    pub id: u64,
    pub text: String,
}

/// What the agent has to say without having been asked. It must not cover what the user is looking at,
/// so it stands in the label below the bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    /// It waits for the answer. Anything else goes by itself.
    pub is_question: bool,
    pub text: String,
    until: Option<u64>,
}

/// Long enough to notice a text and read it.
fn reading_ms(notice: u64, text: &str) -> u64 {
    (notice + 500 * text.split_whitespace().count() as u64).min(180_000)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarMode {
    Idle,
    /// The microphone is on.
    Listening,
    Working,
    /// The user has the desktop, and the task waits.
    Paused,
    /// The task waits for a yes or no.
    Asking,
}

/// Whatever else there is to tell, the bar itself says or nobody has to know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptionKind {
    Problem,
    /// What the agent needs to know, or why it could not do what it was asked for.
    Word,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caption {
    pub kind: CaptionKind,
    pub text: String,
    pub detail: Option<String>,
    /// Makes this computer listen, or tries that again.
    pub button: Option<&'static str>,
    /// What it is about. While this stays the same, a screen reader need not hear of it again.
    pub subject: String,
}

/// All there is to see of the bar: one line, and at times a small label below it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarView {
    pub mode: BarMode,
    /// Stands in the text field while it is empty.
    pub hint: &'static str,
    /// What the small bar says while the agent works.
    pub status: String,
    pub caption: Option<Caption>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestResult {
    pub error: Option<String>,
    pub latency_ms: u32,
}

/// Whether a receiver for the user's own measurements answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelemetryTest {
    pub endpoint: String,
    /// `None` while it is under way.
    pub result: Option<Result<(), String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProblemNotice {
    pub message: String,
    pub hint: Option<String>,
}

/// Desired keyboard interactivity for the floating panel surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKeyboardPolicy {
    /// Never takes keyboard focus (e.g. while agent runs and `keep_focus` is false).
    None,
    /// Takes keyboard focus only when clicked or explicitly activated.
    OnDemand,
}

/// Side-effect hints produced when applying an `Event`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct StateEffects {
    pub confirmation_opened: bool,
    pub confirmation_closed: bool,
    pub config_changed: bool,
    pub capabilities_changed: bool,
    pub overlays_changed: bool,
    pub cursor_changed: bool,
    pub capture_changed: bool,
    /// The task has ended while the bar was closed, and nothing is left to do.
    pub session_over: bool,
    /// For a screen reader only: whoever sees the screen sees it.
    pub say: Option<&'static str>,
}

/// The application the agent works inside, behind what the user does.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Inside {
    pub app: Option<String>,
    /// Somebody is being asked whether it may.
    pub waiting: bool,
    /// What it saw there last.
    pub picture: Option<Picture>,
}

#[derive(Debug, Clone)]
pub struct ViewState {
    pub session: SessionState,
    pub panel_visible: bool,
    /// The user's settings have arrived. Until then `config` holds the defaults.
    pub configured: bool,
    /// What is known about the user.
    pub memory: Vec<MemoryEntry>,
    /// Why the user's last change to that was refused.
    pub memory_refused: Option<String>,
    /// How often the core has told that. It repeats itself when it refuses a change.
    pub times_remembered: u32,
    /// The computer must stay on although nobody touches it.
    pub stays_awake: bool,
    pub draft_text: String,
    pub messages: Vec<PanelMessage>,
    pub last_task_summary: Option<String>,
    /// What it did in that task, for whoever looks for it. By the number of the action.
    last_steps: Vec<(u64, String)>,
    running_step: Option<(u64, String)>,
    /// The task has not done anything yet.
    is_new_task: bool,
    pub canvas: Option<Canvas>,
    /// When it goes by itself. Not while the pointer is on it.
    canvas_until: Option<u64>,
    /// To show it again after it was closed.
    pub last_answer: Option<String>,
    pub word: Option<Word>,
    pub overlays: Vec<OverlayItem>,
    pub agent_cursor: Option<Point>,
    pub inside: Inside,
    pub confirmation: Option<PendingConfirmation>,
    pub capturing_screen: bool,
    pub capturing_mic: bool,
    /// Whether the user is heard, and heard out.
    pub hearing: Hearing,
    pub capabilities: Capabilities,
    pub layer_shell_available: bool,
    pub gnome_overlay_notice_pending: bool,
    pub gnome_overlay_notice_dismissed: bool,
    pub config: Config,
    /// How often the core has told the settings. It repeats the old ones when it refuses a change.
    pub times_configured: u32,
    pub permissions: HashMap<Permission, PermissionStatus>,
    /// By provider and model. `None` while the test is under way.
    pub tests: BTreeMap<(String, String), Option<TestResult>>,
    /// What each provider offers, best first, or why that is not known.
    pub models: BTreeMap<String, Result<Vec<ModelInfo>, String>>,
    /// Whose list has been asked for and has not come yet.
    pub listing: BTreeSet<String>,
    /// Who needs a key and has none.
    pub without_key: BTreeSet<String>,
    /// How far listening on this computer is.
    pub on_device: OnDevice,
    /// The user has wanted the microphone, and waits for that.
    pub wants_ears: bool,
    /// How far the last attempt to connect a provider has come.
    pub connecting: Option<ConnectStep>,
    /// What the environment decides over the settings: how much FreeSky's makers get...
    pub usage_overruled: Option<UsageLevel>,
    /// ...and where the user's own measurements go. Empty for nowhere.
    pub receivers_overruled: BTreeMap<Signal, String>,
    /// ...and what the receivers want to see.
    pub token_overruled: bool,
    pub telemetry_tests: BTreeMap<Signal, TelemetryTest>,
    /// How often the core has answered to a new token, and why it refused the last one.
    pub token_answers: u32,
    pub token_refused: Option<String>,
    /// As it was told last. Nobody tells it while the page is closed.
    pub diagnostics: Diagnostics,
    /// How far the next version is.
    pub updates: Status,
    pub problem: Option<ProblemNotice>,
    pub own_windows: Vec<Rect>,
    pub demo_mode: bool,
}

impl Default for ViewState {
    fn default() -> Self {
        Self::new(true, false)
    }
}

impl ViewState {
    pub fn new(layer_shell_available: bool, demo_mode: bool) -> Self {
        let mut permissions = HashMap::new();
        for p in
            [Permission::ScreenCapture, Permission::InputControl, Permission::Microphone, Permission::Accessibility]
        {
            permissions.insert(p, PermissionStatus::NotDetermined);
        }
        Self {
            session: SessionState::Idle,
            panel_visible: false,
            configured: false,
            memory: Vec::new(),
            memory_refused: None,
            times_remembered: 0,
            stays_awake: false,
            draft_text: String::new(),
            messages: Vec::new(),
            last_task_summary: None,
            last_steps: Vec::new(),
            running_step: None,
            is_new_task: false,
            canvas: None,
            last_answer: None,
            canvas_until: None,
            word: None,
            overlays: Vec::new(),
            agent_cursor: None,
            inside: Inside::default(),
            confirmation: None,
            capturing_screen: false,
            capturing_mic: false,
            hearing: Hearing::default(),
            capabilities: Capabilities {
                desktop: String::new(),
                detects_takeover: true,
                global_escape: true,
                hides_own_windows: false,
                excludes_apps: false,
                overlays: layer_shell_available,
                own_keyboard: false,
                inside_apps: false,
                notices_clicks: false,
            },
            layer_shell_available,
            gnome_overlay_notice_pending: false,
            gnome_overlay_notice_dismissed: false,
            config: Config::default(),
            times_configured: 0,
            permissions,
            tests: BTreeMap::new(),
            models: BTreeMap::new(),
            without_key: BTreeSet::new(),
            listing: BTreeSet::new(),
            on_device: OnDevice::default(),
            wants_ears: false,
            connecting: None,
            usage_overruled: None,
            receivers_overruled: BTreeMap::new(),
            token_overruled: false,
            telemetry_tests: BTreeMap::new(),
            token_answers: 0,
            token_refused: None,
            diagnostics: Diagnostics::default(),
            updates: Status::NotOurs,
            problem: None,
            own_windows: Vec::new(),
            demo_mode,
        }
    }

    /// What the windows show as under way before the core has said anything about it.
    pub fn sent(&mut self, command: &Command) {
        match command {
            // How an earlier attempt has ended says nothing about this one.
            Command::Connect { .. } => self.connecting = None,
            Command::ListModels { provider } => {
                self.models.remove(provider);
                self.listing.insert(provider.clone());
            }
            Command::TestProvider { provider, model } => {
                self.tests.insert((provider.clone(), model.clone()), None);
            }
            Command::TestTelemetry { signal, endpoint } => {
                self.telemetry_tests.insert(*signal, TelemetryTest { endpoint: endpoint.clone(), result: None });
            }
            _ => {}
        }
    }

    /// The providers to ask for their models when a window opens that shows them.
    pub fn unknown_lists(&self) -> Vec<String> {
        let known = |id: &String| self.models.get(id).is_some_and(Result::is_ok) || self.listing.contains(id);
        self.config.providers.iter().map(|provider| provider.id.clone()).filter(|id| !known(id)).collect()
    }

    /// Updates state in response to one protocol `Event`.
    pub fn apply_event(&mut self, event: Event, now_ms: u64) -> StateEffects {
        let mut effects = StateEffects::default();

        match event {
            Event::State { state } => {
                let was_active = self.is_task_active();
                // What is known of the one before stays until this one has done something.
                self.is_new_task |= state == SessionState::Executing && !was_active;
                if state == SessionState::HumanControl && self.session == SessionState::Executing {
                    effects.say = Some(strings::HINT_PAUSED);
                }
                // Also catches an activate that finishes after the bar was already closed.
                effects.session_over = state == SessionState::Listening && !self.panel_visible;
                self.session = state;
                if state == SessionState::Executing {
                    // About something earlier. What is still wrong will be said again.
                    self.problem = None;
                    self.canvas = None;
                    self.word = None;
                    self.wants_ears = false;
                }
                if state == SessionState::Idle {
                    self.agent_cursor = None;
                    effects.cursor_changed = true;
                }
            }
            Event::Message { id, speaker, text, done } => {
                if let Some(existing) = self.messages.iter_mut().find(|m| m.id == id) {
                    existing.text = text;
                    existing.done = done;
                } else {
                    self.messages.push(PanelMessage { id, speaker, text, done });
                    if self.messages.len() > MAX_STORED_MESSAGES {
                        let excess = self.messages.len() - MAX_STORED_MESSAGES;
                        self.messages.drain(0..excess);
                    }
                }
            }
            Event::Inside { app, waiting } => self.inside = Inside { app, waiting, picture: None },
            Event::InsidePicture { picture } => self.inside.picture = Some(picture),
            // The pointer shows it.
            Event::ActionStarted { id, action, summary } => {
                const MOST: usize = 12;
                // Nothing has become of the others.
                let counts = matches!(
                    action,
                    Action::Click { .. }
                        | Action::Drag { .. }
                        | Action::Type { .. }
                        | Action::Keypress { .. }
                        | Action::OpenApp { .. }
                );
                if counts {
                    self.begin_record();
                    // Until it is over, it has not been done.
                    self.last_steps.push((id, strings::step_interrupted(&shortened(&summary, STEP))));
                    let excess = self.last_steps.len().saturating_sub(MOST);
                    self.last_steps.drain(..excess);
                    self.running_step = Some((id, shortened(&summary, STEP)));
                }
            }
            Event::ActionFinished { id, outcome } => {
                if let Some((_, summary)) = self.running_step.take_if(|(running, _)| *running == id)
                    && let Some((_, step)) = self.last_steps.iter_mut().find(|(known, _)| *known == id)
                {
                    *step = match outcome {
                        ActionOutcome::Done => summary,
                        ActionOutcome::Failed { .. } => strings::step_failed(&summary),
                        ActionOutcome::Refused { .. } => strings::step_refused(&summary),
                        ActionOutcome::Cancelled => strings::step_interrupted(&summary),
                    };
                }
            }
            Event::Overlays { items } => {
                if !self.layer_shell_available && !items.is_empty() && !self.gnome_overlay_notice_dismissed {
                    self.gnome_overlay_notice_pending = true;
                }
                self.overlays = items;
                effects.overlays_changed = true;
            }
            Event::AgentCursor { at } => {
                self.agent_cursor = Some(at);
                effects.cursor_changed = true;
            }
            Event::ConfirmationNeeded { id, message, risk } => {
                self.confirmation = Some(PendingConfirmation { id, message, risk, opened_at_ms: now_ms });
                self.session = SessionState::AwaitingConfirmation;
                effects.confirmation_opened = true;
            }
            Event::ConfirmationClosed { id } => {
                if self.confirmation.as_ref().is_some_and(|c| c.id == id) {
                    self.confirmation = None;
                    effects.confirmation_closed = true;
                }
            }
            Event::Capturing { screen, microphone } => {
                if self.capturing_screen != screen || self.capturing_mic != microphone {
                    self.capturing_screen = screen;
                    self.capturing_mic = microphone;
                    self.wants_ears &= !microphone;
                    effects.capture_changed = true;
                }
            }
            // For the log of the Mac application.
            Event::Transcribed { .. } => {}
            // Straight to the bar.
            Event::MicrophoneLevel { .. } => {}
            Event::Hearing { hearing } => self.hearing = hearing,
            Event::Question { text } => {
                self.word = Some(Word { is_question: true, text, until: None });
            }
            Event::TaskFinished { summary, note, answer, .. } => {
                let something = |text: &String| !text.trim().is_empty();
                if let Some(text) = answer.filter(something) {
                    self.last_answer = Some(text.clone());
                    self.write(text, now_ms);
                } else if let Some(text) = note.filter(something) {
                    let until = Some(now_ms + reading_ms(8_000, &text));
                    self.word = Some(Word { is_question: false, text, until });
                } else {
                    effects.say = Some(strings::FINISHED);
                }
                // Words that were not meant for FreeSky end here too, and leave nothing.
                if !self.is_new_task || !summary.trim().is_empty() {
                    self.begin_record();
                    self.last_task_summary = Some(summary);
                }
                self.agent_cursor = None;
                effects.cursor_changed = true;
            }
            Event::Permission { permission, status } => {
                self.permissions.insert(permission, status);
            }
            Event::Capabilities { capabilities } => {
                self.capabilities = capabilities;
                effects.capabilities_changed = true;
            }
            Event::ConfigChanged { config } => {
                self.configured = true;
                self.times_configured += 1;
                self.config = *config;
                let connected = |id: &String| self.config.providers.iter().any(|provider| provider.id == *id);
                self.models.retain(|id, _| connected(id));
                self.listing.retain(connected);
                self.tests.retain(|(id, _), _| connected(id) || id == ModelRef::ON_DEVICE);
                // Somebody else listens.
                self.wants_ears &= ai::listens_here(&self.config) || self.config.transcriber.is_none();
                effects.config_changed = true;
            }
            // Whether a key works, the list of models tells.
            Event::KeyStatus { provider, present: true } => drop(self.without_key.remove(&provider)),
            Event::KeyStatus { provider, present: false } => drop(self.without_key.insert(provider)),
            Event::ProviderTested { provider, model, error, latency_ms } => {
                self.tests.insert((provider, model), Some(TestResult { error, latency_ms }));
            }
            Event::SessionForgotten => {
                (self.canvas, self.last_answer, self.word) = (None, None, None);
                self.is_new_task = true;
                self.begin_record();
                self.messages.clear();
            }
            Event::StayAwake { on } => self.stays_awake = on,
            Event::Connecting { step } => {
                if let ConnectStep::Done { provider } = &step {
                    // It may have another key now.
                    self.tests.retain(|(id, _), _| id != provider);
                }
                self.connecting = Some(step);
            }
            Event::Models { provider, models, error } => {
                self.listing.remove(&provider);
                self.models.insert(provider, error.map_or(Ok(models), Err));
            }
            Event::Memory { entries, refused } => {
                (self.memory, self.memory_refused) = (entries, refused);
                self.times_remembered += 1;
            }
            Event::TelemetryOverruled { usage, receivers, token } => {
                (self.usage_overruled, self.receivers_overruled, self.token_overruled) = (usage, receivers, token);
            }
            Event::TelemetryToken { error } => {
                self.token_answers += 1;
                if error.is_none() {
                    // What a receiver has said about another token no longer counts.
                    self.telemetry_tests.clear();
                }
                self.token_refused = error;
            }
            Event::TelemetryTested { signal, endpoint, error } => {
                // The user may have tested another one since.
                if let Some(test) = self.telemetry_tests.get_mut(&signal).filter(|test| test.endpoint == endpoint) {
                    test.result = Some(error.map_or(Ok(()), Err));
                }
            }
            Event::Diagnostics { report } => self.diagnostics = *report,
            Event::OnDevice { setup } => {
                self.on_device = setup;
                // Another download is another matter.
                if !setup.is_ready() {
                    self.tests.retain(|(id, _), _| id != ModelRef::ON_DEVICE);
                }
            }
            Event::OnDeviceNeeded => (self.wants_ears, self.problem) = (true, None),
            Event::Problem { message, hint } => {
                self.problem = Some(ProblemNotice { message, hint });
            }
        }

        effects
    }

    pub fn bar(&self) -> BarView {
        let mode = match self.session {
            SessionState::Listening if self.capturing_mic => BarMode::Listening,
            SessionState::Idle | SessionState::Listening => BarMode::Idle,
            SessionState::Executing => BarMode::Working,
            SessionState::HumanControl => BarMode::Paused,
            SessionState::AwaitingConfirmation => BarMode::Asking,
        };
        let hint = match (self.hearing, mode) {
            (Hearing::Speech, _) => strings::HINT_SPEECH,
            (Hearing::Understanding, _) => strings::HINT_UNDERSTANDING,
            (Hearing::Nothing, BarMode::Idle) => strings::HINT_IDLE,
            (Hearing::Nothing, BarMode::Paused) => strings::HINT_PAUSED,
            // Nobody hears whoever talks to a microphone that is off.
            // What is typed during a question does not answer it, but starts anew with a correction.
            (Hearing::Nothing, BarMode::Working | BarMode::Asking) if !self.capturing_mic => strings::HINT_TYPE,
            (Hearing::Nothing, _) => strings::HINT_TALK,
        };
        // Otherwise nothing would show that it does anything.
        let status = match &self.inside.app {
            Some(app) if self.inside.waiting => strings::status_waiting(app),
            Some(app) => strings::status_inside(app),
            None => strings::STATUS_WORKING.into(),
        };
        BarView { mode, hint, status, caption: self.caption(mode) }
    }

    fn caption(&self, mode: BarMode) -> Option<Caption> {
        if let Some(problem) = &self.problem {
            let (text, detail) = (problem.message.clone(), problem.hint.clone());
            let subject = text.clone();
            return Some(Caption { kind: CaptionKind::Problem, text, detail, button: None, subject });
        }
        // The question says it already.
        if mode == BarMode::Asking {
            return None;
        }
        if self.wants_ears {
            return Some(self.about_ears());
        }
        let text = self.word.as_ref()?.text.clone();
        Some(Caption { kind: CaptionKind::Word, subject: text.clone(), text, detail: None, button: None })
    }

    /// Follows how far listening on this computer is.
    fn about_ears(&self) -> Caption {
        let (mut kind, mut button, mut subject) = (CaptionKind::Word, None, strings::GETTING_READY);
        let (text, detail) = match self.on_device {
            setup if !ai::listens_here(&self.config) => {
                (button, subject) = (Some(strings::SET_UP), strings::NOBODY_LISTENS);
                (strings::NOBODY_LISTENS.into(), strings::could_listen(setup))
            }
            OnDevice::Unsupported | OnDevice::Absent { .. } => {
                (strings::getting_ready(0, 1), strings::TYPE_MEANWHILE.into())
            }
            OnDevice::Downloading { done, bytes, waiting } => {
                let detail = if waiting { strings::CONTINUES_BY_ITSELF } else { strings::TYPE_MEANWHILE };
                (strings::getting_ready(done, bytes), detail.into())
            }
            OnDevice::Ready { .. } => {
                subject = strings::CAN_LISTEN;
                (format!("{subject}."), strings::TURN_ON.into())
            }
            OnDevice::Failed { .. } => {
                (kind, button, subject) = (CaptionKind::Problem, Some(strings::TRY_AGAIN), strings::NO_SETUP);
                (strings::NO_SETUP.into(), ai::about_here(self))
            }
        };
        // The core changes nothing of it during a task.
        let button = button.filter(|_| !self.is_task_active());
        Caption { kind, text, detail: Some(detail), button, subject: subject.into() }
    }

    /// Whether a task or capture session is currently running and Stop must be reachable.
    pub fn is_task_active(&self) -> bool {
        matches!(
            self.session,
            SessionState::Executing | SessionState::HumanControl | SessionState::AwaitingConfirmation
        )
    }

    /// The version that a restart brings.
    pub fn ready_version(&self) -> Option<&str> {
        match &self.updates {
            Status::Ready { version, .. } => Some(version),
            _ => None,
        }
    }

    /// Whether the menus offer to look for a new version.
    pub fn can_look_for_updates(&self) -> bool {
        matches!(self.updates, Status::UpToDate { .. } | Status::Failed { .. })
    }

    /// What somebody does with FreeSky at this moment.
    pub fn in_use(&self, window_open: bool, copied: bool) -> Use {
        Use {
            session: self.session,
            asks: self.confirmation.is_some() || self.word.as_ref().is_some_and(|word| word.is_question),
            bar_open: self.panel_visible,
            drafts: !self.draft_text.trim().is_empty(),
            window_open,
            records: self.is_capturing(),
            connects: matches!(self.connecting, Some(ConnectStep::Browser { .. } | ConnectStep::Checking)),
            // One that waits for the connection goes on after a restart as well as before.
            downloads: matches!(self.on_device, OnDevice::Downloading { waiting: false, .. }),
            copied,
        }
    }

    /// Esc minimises the panel only when idle.
    pub fn escape_should_minimise(&self) -> bool {
        matches!(self.session, SessionState::Idle | SessionState::Listening)
    }

    /// Whether screen or microphone capture is currently active.
    pub fn is_capturing(&self) -> bool {
        self.capturing_screen || self.capturing_mic
    }

    /// While the bar is closed: that something is recorded, and a way to stop what still runs.
    pub fn show_floating_capture_pill(&self) -> bool {
        (self.is_capturing() || self.is_task_active()) && !self.panel_visible
    }

    /// Capture indicator label (always accompanied by an icon; never colour alone).
    pub fn capture_indicator_label(&self) -> &'static str {
        match (self.capturing_screen, self.capturing_mic) {
            (true, true) => strings::CAPTURING_BOTH,
            (true, false) => strings::CAPTURING_SCREEN,
            (false, true) => strings::CAPTURING_MIC,
            (false, false) => strings::NOT_CAPTURING,
        }
    }

    /// Whether the confirmation card has passed its 400 ms accidental-input guard.
    pub fn can_respond_to_confirmation(&self, now_ms: u64) -> bool {
        self.confirmation.as_ref().is_some_and(|c| now_ms.saturating_sub(c.opened_at_ms) >= CONFIRMATION_INPUT_GUARD_MS)
    }

    /// Remaining milliseconds before confirmation input unlocks.
    pub fn confirmation_guard_remaining_ms(&self, now_ms: u64) -> u64 {
        self.confirmation
            .as_ref()
            .map(|c| CONFIRMATION_INPUT_GUARD_MS.saturating_sub(now_ms.saturating_sub(c.opened_at_ms)))
            .unwrap_or(0)
    }

    /// Notes shown inside the panel when layer-shell overlays are unavailable (GNOME).
    pub fn panel_fallback_notes(&self) -> Vec<(u64, &str)> {
        if self.layer_shell_available {
            return Vec::new();
        }
        self.overlays
            .iter()
            .filter_map(|item| match &item.shape {
                OverlayShape::Note { text, .. } => Some((item.id, text.as_str())),
                _ => None,
            })
            .collect()
    }

    /// Dismisses the one-time GNOME fallback notice so it is only shown once.
    pub fn dismiss_gnome_overlay_notice(&mut self) {
        self.gnome_overlay_notice_pending = false;
        self.gnome_overlay_notice_dismissed = true;
    }

    /// Takes away what the label below the bar says, if the user may.
    pub fn dismiss_caption(&mut self) {
        if self.problem.take().is_none() && !std::mem::take(&mut self.wants_ears) {
            self.word = None;
        }
    }

    fn write(&mut self, text: String, now_ms: u64) {
        self.canvas = Some(Canvas { id: now_ms, text });
        self.read_canvas(false, now_ms);
    }

    pub fn show_last_answer(&mut self, now_ms: u64) {
        if let Some(text) = self.last_answer.clone().filter(|_| self.can_show_last_answer()) {
            self.write(text, now_ms);
        }
    }

    fn begin_record(&mut self) {
        if std::mem::take(&mut self.is_new_task) {
            (self.last_task_summary, self.last_steps, self.running_step) = (None, Vec::new(), None);
        }
    }

    /// How the last task ended and what was done in it, for whoever looks for it. Nobody is told on their own.
    pub fn last_task(&self) -> Option<Vec<String>> {
        let summary = self.last_task_summary.as_deref().map(str::trim);
        if self.is_task_active() || (summary.unwrap_or_default().is_empty() && self.last_steps.is_empty()) {
            return None;
        }
        let end = match summary {
            None => strings::TASK_ENDED_EARLY.into(),
            Some("") => strings::FINISHED.into(),
            Some(text) => shortened(text, 90),
        };
        Some(std::iter::once(end).chain(self.last_steps.iter().map(|(_, step)| step.clone())).collect())
    }

    /// While it works, a screen full of text would be in its way.
    pub fn can_show_last_answer(&self) -> bool {
        self.last_answer.is_some() && self.session != SessionState::Executing
    }

    /// Whoever has the pointer on it, or the keyboard in it, is still reading.
    pub fn read_canvas(&mut self, on: bool, now_ms: u64) {
        let read = self.canvas.as_ref().filter(|_| !on);
        self.canvas_until = read.map(|canvas| now_ms + reading_ms(30_000, &canvas.text));
    }

    /// The canvas goes with the panel, and comes back with it.
    pub fn visible_canvas(&self) -> Option<&Canvas> {
        self.canvas.as_ref().filter(|_| self.panel_visible)
    }

    /// `true` if something has been there long enough and is gone now.
    pub fn expire(&mut self, now_ms: u64) -> bool {
        let read = self.canvas_until.take_if(|until| *until <= now_ms).is_some() && self.canvas.take().is_some();
        let word = self.word.take_if(|word| word.until.is_some_and(|until| until <= now_ms)).is_some();
        read | word
    }

    /// Nobody expects something they have closed to go on listening. A task that runs may finish,
    /// but it does so without the microphone, and the session ends with it.
    pub fn panel_hidden(&mut self) -> Vec<Command> {
        self.panel_visible = false;
        // Whoever puts FreeSky away has read it. A question is asked again when it is opened.
        self.word.take_if(|word| !word.is_question);
        self.wants_ears = false;
        match self.session {
            SessionState::Idle => vec![],
            SessionState::Listening => vec![Command::Deactivate],
            _ => vec![Command::SetMicrophone { on: false }],
        }
    }

    /// For the shortcut, which is heard whether the bar is open or not. A closed one does not listen.
    pub fn microphone_toggled(&self) -> Option<Command> {
        self.panel_visible.then_some(Command::SetMicrophone { on: !self.capturing_mic })
    }

    /// Drawings go with the panel, the pointer of a working agent does not.
    pub fn visible_overlays(&self) -> &[OverlayItem] {
        if self.panel_visible { &self.overlays } else { &[] }
    }

    /// Whether the overlay windows need to be visible on screen.
    pub fn has_visual_overlays(&self) -> bool {
        self.layer_shell_available && (!self.visible_overlays().is_empty() || self.agent_cursor.is_some())
    }

    /// Determines panel keyboard interactivity without stealing focus from target apps.
    pub fn panel_keyboard_policy(&self) -> PanelKeyboardPolicy {
        if self.session == SessionState::Executing && !self.config.control.keep_focus {
            PanelKeyboardPolicy::None
        } else {
            PanelKeyboardPolicy::OnDemand
        }
    }

    /// Whether onboarding should open on normal launch.
    pub fn needs_onboarding(&self) -> bool {
        !self.demo_mode && !self.config.general.onboarded
    }

    /// Updates tracked own-window rectangles. Returns `Some(rects)` only if changed.
    pub fn update_own_windows(&mut self, rects: Vec<Rect>) -> Option<Vec<Rect>> {
        if self.own_windows == rects {
            return None;
        }
        self.own_windows = rects.clone();
        Some(rects)
    }

    /// Sets draft text (preserved across minimising and Stop).
    pub fn set_draft(&mut self, text: String) {
        self.draft_text = text;
    }

    /// Consumes the trimmed draft when sending an instruction.
    pub fn take_submission(&mut self) -> Option<String> {
        let trimmed = self.draft_text.trim().to_string();
        if trimmed.is_empty() {
            return None;
        }
        self.draft_text.clear();
        Some(trimmed)
    }
}

/// So many letters of a step are shown.
const STEP: usize = 60;

fn shortened(text: &str, longest: usize) -> String {
    match text.char_indices().nth(longest) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.into(),
    }
}

/// Computes the exact logical desktop rectangle of a top-center anchored layer surface.
pub fn top_center_layer_rect(monitor: Rect, margin_top: f64, width: f64, height: f64) -> Rect {
    Rect::new(monitor.x + (monitor.w - width) / 2.0, monitor.y + margin_top, width, height)
}

#[cfg(test)]
mod tests {
    use freesky_api::speech::SetupFault;

    use super::*;
    use freesky_api::model::Usage;

    #[test]
    fn the_bar_only_ever_asks_for_words_and_shows_what_can_be_done() {
        let mut s = ViewState::new(true, false);
        let shows = |s: &ViewState| (s.bar().mode, s.bar().hint);
        assert_eq!(shows(&s), (BarMode::Idle, "Ask FreeSky"));
        assert!(s.escape_should_minimise());

        s.apply_event(Event::State { state: SessionState::Listening }, 100);
        assert_eq!(s.bar().mode, BarMode::Idle, "nobody is listening while the microphone is off");
        assert!(s.escape_should_minimise());
        s.apply_event(Event::Capturing { screen: true, microphone: true }, 110);
        assert_eq!(shows(&s), (BarMode::Listening, "Talk or type"));
        s.apply_event(Event::Capturing { screen: true, microphone: false }, 120);

        s.apply_event(Event::State { state: SessionState::Executing }, 200);
        let wait = Event::ActionStarted { id: 1, action: Action::Wait { ms: 500 }, summary: "Wait".into() };
        s.apply_event(wait, 210);
        assert_eq!(shows(&s), (BarMode::Working, "Type a correction"), "no step has a label");
        assert!(s.is_task_active());

        s.apply_event(Event::State { state: SessionState::HumanControl }, 300);
        assert_eq!(shows(&s), (BarMode::Paused, "Paused"));

        s.apply_event(Event::ConfirmationNeeded { id: 9, message: "Delete file".into(), risk: Risk::Delete }, 400);
        assert_eq!(shows(&s), (BarMode::Asking, "Type a correction"));
        assert_eq!(s.bar().caption, None, "the question itself is enough");
    }

    #[test]
    fn it_knows_when_somebody_uses_it() {
        let mut s = ViewState::new(true, false);
        assert!(s.in_use(false, false).is_none());
        assert!(!s.in_use(true, false).is_none(), "the settings are open");
        assert!(!s.in_use(false, true).is_none(), "the last answer waits to be pasted");
        s.panel_visible = true;
        assert!(!s.in_use(false, false).is_none());
        s.panel_visible = false;
        s.set_draft("No, the other".into());
        assert!(!s.in_use(false, false).is_none(), "half a sentence waits in the closed bar");
        s.set_draft(" ".into());
        let step = |step| Event::Connecting { step };
        let down = |waiting| Event::OnDevice { setup: OnDevice::Downloading { done: 1, bytes: 2, waiting } };
        let state = |state| Event::State { state };
        // Each with what ends it.
        for (begins, ends) in [
            (state(SessionState::Executing), state(SessionState::Idle)),
            (state(SessionState::HumanControl), state(SessionState::Idle)),
            (step(ConnectStep::Browser { url: String::new() }), step(ConnectStep::Cancelled)),
            (step(ConnectStep::Checking), step(ConnectStep::Done { provider: "a".into() })),
            (down(false), down(true)),
            (Event::Question { text: "Which one?".into() }, Event::SessionForgotten),
            (
                Event::Capturing { screen: false, microphone: true },
                Event::Capturing { screen: false, microphone: false },
            ),
        ] {
            let what = format!("{begins:?}");
            s.apply_event(begins, 0);
            assert!(!s.in_use(false, false).is_none(), "{what}");
            s.apply_event(ends, 0);
            assert!(s.in_use(false, false).is_none(), "after {what}");
        }
    }

    #[test]
    fn a_restart_is_offered_only_once_a_version_is_ready() {
        let mut s = ViewState::new(true, false);
        let load = Status::Downloading { version: "0.1.1".into(), done: 1, bytes: 2, waiting: false };
        let ready = Status::Ready { version: "0.1.1".into(), notes: String::new() };
        let failed = Status::Failed { why: freesky_update::Fault::NotPlaced };
        for (status, version, can_look) in [
            (Status::NotOurs, None, false),
            (Status::UpToDate { checked: None }, None, true),
            (Status::Checking, None, false),
            (load, None, false),
            (ready, Some("0.1.1"), false),
            (failed, None, true),
        ] {
            s.updates = status;
            assert_eq!((s.ready_version(), s.can_look_for_updates()), (version, can_look), "{:?}", s.updates);
        }
    }

    #[test]
    fn what_was_done_can_be_looked_up_and_is_not_told() {
        let mut s = ViewState::new(true, false);
        s.panel_visible = true;
        let state = |state| Event::State { state };
        let step = |id, summary: &str, outcome: Option<ActionOutcome>| {
            let action = Action::Type { text: String::new() };
            let started = Event::ActionStarted { id, action, summary: summary.into() };
            std::iter::once(started).chain(outcome.map(|outcome| Event::ActionFinished { id, outcome }))
        };
        let done = |answer: Option<&str>| Event::TaskFinished {
            summary: "Sorted the downloads.".into(),
            note: None,
            answer: answer.map(String::from),
            usage: Usage::default(),
        };
        assert_eq!(s.last_task(), None);
        s.apply_event(state(SessionState::Executing), 0);
        let refused = ActionOutcome::Refused { message: "no".into() };
        let failed = ActionOutcome::Failed { message: "no".into() };
        let steps = [("Open Files", ActionOutcome::Done), ("Delete a", refused), ("Click", failed)];
        for (id, (summary, outcome)) in (1..).zip(steps) {
            for event in step(id, summary, Some(outcome)) {
                s.apply_event(event, 1);
            }
        }
        let wait = Event::ActionStarted { id: 9, action: Action::Wait { ms: 1 }, summary: "Wait".into() };
        s.apply_event(wait, 1);
        assert_eq!(s.apply_event(state(SessionState::HumanControl), 2).say, Some("Paused"));
        s.apply_event(state(SessionState::Executing), 3);
        assert_eq!(s.last_task(), None, "it is not over yet");
        assert_eq!(s.apply_event(done(None), 4).say, Some(strings::FINISHED));
        s.apply_event(state(SessionState::Listening), 5);
        assert_eq!(
            s.last_task().unwrap(),
            ["Sorted the downloads.", "Open Files", "Delete a (not allowed)", "Click (failed)"]
        );
        assert_eq!(s.bar().caption, None);

        s.apply_event(state(SessionState::Executing), 6);
        s.apply_event(state(SessionState::Listening), 6);
        assert!(s.last_task().unwrap()[0].starts_with("Sorted"), "a task that did nothing takes nothing away");
        s.apply_event(state(SessionState::Executing), 6);
        assert_eq!(s.apply_event(done(Some("42")), 7).say, None, "the answer itself is read out");
        s.apply_event(state(SessionState::Listening), 8);
        assert!(s.can_show_last_answer());
        s.apply_event(state(SessionState::Executing), 9);
        assert!(!s.can_show_last_answer());
        s.show_last_answer(10);
        assert_eq!(s.visible_canvas(), None, "it would lie over what the agent works on");
        for event in step(20, &"x".repeat(70), None) {
            s.apply_event(event, 11);
        }
        s.apply_event(state(SessionState::Idle), 12);
        assert_eq!(
            s.last_task().unwrap(),
            [strings::TASK_ENDED_EARLY.into(), format!("{}… (interrupted)", "x".repeat(60))]
        );
        s.apply_event(Event::SessionForgotten, 13);
        assert_eq!(s.last_task(), None, "it goes with everything else that was said and done");
    }

    #[test]
    fn the_bar_says_where_it_works_out_of_sight() {
        let mut s = ViewState::new(true, false);
        s.apply_event(Event::State { state: SessionState::Executing }, 0);
        assert_eq!(s.bar().status, "Working");
        s.apply_event(Event::Inside { app: Some("Chromium".into()), waiting: true }, 0);
        assert_eq!(s.bar().status, "Waiting for Chromium");
        s.apply_event(Event::Inside { app: Some("Chromium".into()), waiting: false }, 0);
        let picture = Picture { width: 1, height: 1, jpeg: Vec::new().into() };
        s.apply_event(Event::InsidePicture { picture }, 0);
        assert_eq!(s.bar().status, "Working in Chromium");
        assert!(s.inside.picture.is_some());
        s.apply_event(Event::Inside { app: None, waiting: false }, 0);
        assert_eq!((s.bar().status, s.inside), ("Working".into(), Inside::default()));
    }

    #[test]
    fn confirmation_guard_blocks_input_for_400_ms() {
        let mut s = ViewState::new(true, false);
        s.apply_event(
            Event::ConfirmationNeeded { id: 42, message: "Send email".into(), risk: Risk::Communicate },
            1000,
        );
        assert!(!s.can_respond_to_confirmation(1000));
        assert!(!s.can_respond_to_confirmation(1399));
        assert_eq!(s.confirmation_guard_remaining_ms(1250), 150);
        assert!(s.can_respond_to_confirmation(1400));
        assert_eq!(s.confirmation_guard_remaining_ms(1400), 0);

        let effects = s.apply_event(Event::ConfirmationClosed { id: 42 }, 1500);
        assert!(effects.confirmation_closed);
        assert!(s.confirmation.is_none());
    }

    #[test]
    fn below_the_bar_is_only_what_the_user_has_to_know() {
        let mut s = ViewState::new(true, false);
        let caption = |s: &ViewState| s.bar().caption.map(|caption| (caption.kind, caption.text));
        let say = |id, speaker, text: &str| Event::Message { id, speaker, text: text.into(), done: true };
        s.apply_event(say(1, Speaker::User, "open it"), 10);
        s.apply_event(Event::State { state: SessionState::Executing }, 20);
        let open = Action::OpenApp { name: "Mail".into() };
        s.apply_event(Event::ActionStarted { id: 1, action: open, summary: "opening Mail".into() }, 25);
        s.apply_event(say(2, Speaker::Agent, "On it"), 40);
        assert_eq!(caption(&s), None);
        s.apply_event(Event::State { state: SessionState::HumanControl }, 50);
        assert_eq!((caption(&s), s.bar().mode), (None, BarMode::Paused), "the bar says it already");
        s.apply_event(Event::State { state: SessionState::Listening }, 55);
        assert_eq!(caption(&s), None);

        s.apply_event(Event::Question { text: "Which one?".into() }, 60);
        s.apply_event(Event::Problem { message: "No sound".into(), hint: None }, 60);
        assert_eq!(caption(&s), Some((CaptionKind::Problem, "No sound".into())));
        s.dismiss_caption();
        assert_eq!(caption(&s), Some((CaptionKind::Word, "Which one?".into())));
        s.dismiss_caption();
        assert_eq!(caption(&s), None);
    }

    #[test]
    fn the_bar_tells_whether_it_still_listens() {
        let mut s = ViewState::new(true, false);
        s.apply_event(Event::State { state: SessionState::Listening }, 0);
        s.apply_event(Event::Capturing { screen: false, microphone: true }, 0);
        for (hearing, hint) in [
            (Hearing::Nothing, strings::HINT_TALK),
            (Hearing::Speech, strings::HINT_SPEECH),
            (Hearing::Understanding, strings::HINT_UNDERSTANDING),
            (Hearing::Nothing, strings::HINT_TALK),
        ] {
            s.apply_event(Event::Hearing { hearing }, 10);
            assert_eq!((s.bar().mode, s.bar().hint), (BarMode::Listening, hint));
        }
    }

    #[test]
    fn nobody_is_asked_to_talk_to_a_microphone_that_is_off() {
        let mut s = ViewState::new(true, false);
        for state in [SessionState::Executing, SessionState::AwaitingConfirmation] {
            s.apply_event(Event::State { state }, 0);
            for (microphone, hint) in [(false, strings::HINT_TYPE), (true, strings::HINT_TALK)] {
                s.apply_event(Event::Capturing { screen: true, microphone }, 0);
                assert_eq!(s.bar().hint, hint, "{state:?}");
            }
        }
    }

    #[test]
    fn what_is_written_on_the_desktop_goes_by_itself_once_it_has_been_read() {
        let mut s = ViewState::new(true, false);
        s.panel_visible = true;
        s.write("It is 12.".into(), 0);
        assert!(!s.expire(31_000));
        s.read_canvas(true, 31_000);
        assert!(!s.expire(500_000), "still being read");
        s.read_canvas(false, 500_000);
        assert!(!s.expire(531_000) && s.expire(532_000));
        assert_eq!(s.visible_canvas(), None);

        s.apply_event(Event::Question { text: "Which one?".into() }, 0);
        assert!(!s.expire(10_000_000), "it waits for the answer");
        s.last_answer = Some("It is 12.".into());
        s.apply_event(Event::SessionForgotten, 20);
        assert_eq!((s.visible_canvas(), &s.last_answer, &s.word), (None, &None, &None));
    }

    #[test]
    fn only_the_latest_messages_are_kept() {
        let mut s = ViewState::new(true, false);
        for id in 5..=30 {
            s.apply_event(Event::Message { id, speaker: Speaker::Agent, text: format!("m{id}"), done: true }, id * 10);
        }
        assert_eq!(s.messages.len(), MAX_STORED_MESSAGES);
    }

    #[test]
    fn draft_survives_minimise_and_stop() {
        let mut s = ViewState::new(true, false);
        s.panel_visible = true;
        s.set_draft("rename the quarterly".into());
        s.panel_visible = false;
        s.apply_event(Event::State { state: SessionState::Idle }, 500);
        assert_eq!(s.draft_text, "rename the quarterly");
        assert_eq!(s.take_submission().as_deref(), Some("rename the quarterly"));
        assert!(s.draft_text.is_empty());
    }

    #[test]
    fn gnome_fallback_shows_notes_and_notice_once() {
        let mut s = ViewState::new(false, false);
        assert!(!s.gnome_overlay_notice_pending);

        let note =
            OverlayItem { id: 7, shape: OverlayShape::Note { at: Point::new(10.0, 20.0), text: "Check".into() } };
        s.apply_event(Event::Overlays { items: vec![note.clone()] }, 100);
        assert!(s.gnome_overlay_notice_pending);
        assert_eq!(s.panel_fallback_notes(), vec![(7, "Check")]);
        assert!(!s.has_visual_overlays());

        s.dismiss_gnome_overlay_notice();
        assert!(!s.gnome_overlay_notice_pending);

        // Subsequent overlays must not re-show the notice.
        s.apply_event(Event::Overlays { items: vec![note] }, 200);
        assert!(!s.gnome_overlay_notice_pending);
    }

    #[test]
    fn capture_indicator_swaps_between_inline_and_floating_pill() {
        let mut s = ViewState::new(true, false);
        s.panel_visible = true;
        assert!(!s.is_capturing());
        assert!(!s.show_floating_capture_pill());

        // While panel is open, indicator is inside the panel and the floating pill stays hidden.
        s.apply_event(Event::Capturing { screen: true, microphone: false }, 10);
        assert!(!s.show_floating_capture_pill());
        assert_eq!(s.capture_indicator_label(), "Screen shared");

        // Minimising the panel brings up the floating pill so capture stays visible.
        s.panel_visible = false;
        assert!(s.show_floating_capture_pill());

        s.apply_event(Event::Capturing { screen: true, microphone: true }, 20);
        assert!(s.show_floating_capture_pill());
        assert_eq!(s.capture_indicator_label(), "Screen and microphone");

        s.apply_event(Event::Capturing { screen: false, microphone: false }, 30);
        assert!(!s.is_capturing());
        assert!(!s.show_floating_capture_pill());
    }

    #[test]
    fn keyboard_policy_honours_keep_focus() {
        let mut s = ViewState::new(true, false);
        s.apply_event(Event::State { state: SessionState::Executing }, 10);
        assert_eq!(s.panel_keyboard_policy(), PanelKeyboardPolicy::None, "the agent types where the keyboard is");

        let mut cfg = s.config.clone();
        cfg.control.keep_focus = true;
        s.apply_event(Event::ConfigChanged { config: Box::new(cfg) }, 20);
        assert_eq!(s.panel_keyboard_policy(), PanelKeyboardPolicy::OnDemand);

        s.apply_event(Event::State { state: SessionState::Idle }, 30);
        assert_eq!(s.panel_keyboard_policy(), PanelKeyboardPolicy::OnDemand);
    }

    #[test]
    fn own_windows_deduplicates_and_geometry_helpers_are_exact() {
        let mon = Rect::new(0.0, 0.0, 1280.0, 800.0);
        assert_eq!(top_center_layer_rect(mon, 10.0, 200.0, 32.0), Rect::new(540.0, 10.0, 200.0, 32.0));

        let mut s = ViewState::new(true, false);
        let rects = vec![Rect::new(844.0, 16.0, 420.0, 120.0)];
        assert!(s.update_own_windows(rects.clone()).is_some());
        assert!(s.update_own_windows(rects).is_none());
    }

    #[test]
    fn only_answers_are_written_on_the_desktop_and_that_it_is_done_nowhere() {
        let finished = |note: Option<&str>, answer: Option<&str>| Event::TaskFinished {
            summary: "Sent.".into(),
            note: note.map(String::from),
            answer: answer.map(String::from),
            usage: Usage::default(),
        };
        let mut s = ViewState::new(true, false);
        s.panel_visible = true;
        let written = |s: &ViewState| s.visible_canvas().map(|canvas| canvas.text.clone());
        let label = |s: &ViewState| s.bar().caption.map(|caption| (caption.kind, caption.text));
        let answer = Some("- One".to_string());

        s.apply_event(Event::Message { id: 1, speaker: Speaker::Agent, text: "Sent it.".into(), done: true }, 5);
        s.apply_event(finished(None, Some(" ")), 10);
        assert_eq!((written(&s), s.bar().caption), (None, None));
        s.apply_event(finished(Some("The name is missing."), None), 10);
        assert_eq!((written(&s), label(&s)), (None, Some((CaptionKind::Word, "The name is missing.".into()))));
        assert!(!s.expire(9_000) && s.expire(12_000));
        assert_eq!(label(&s), None);
        s.apply_event(finished(None, Some("- One")), 20);
        assert_eq!((written(&s), s.bar().caption), (answer.clone(), None));

        // It goes with the bar and comes back with it.
        s.panel_hidden();
        assert_eq!(written(&s), None);
        s.panel_visible = true;
        assert_eq!(written(&s), answer);
        s.apply_event(Event::State { state: SessionState::Executing }, 30);
        assert_eq!(written(&s), None);

        s.apply_event(Event::Message { id: 2, speaker: Speaker::Agent, text: "Which one?".into(), done: true }, 40);
        s.apply_event(Event::Question { text: "Which one?".into() }, 40);
        s.apply_event(Event::State { state: SessionState::Listening }, 40);
        assert_eq!((written(&s), label(&s)), (None, Some((CaptionKind::Word, "Which one?".into()))));
        s.dismiss_caption();
        assert_eq!(label(&s), None);
        s.show_last_answer(50);
        assert_eq!(written(&s), answer);
    }

    #[test]
    fn task_finished_clears_agent_cursor() {
        let mut s = ViewState::new(true, false);
        s.apply_event(Event::AgentCursor { at: Point::new(100.0, 200.0) }, 10);
        assert!(s.agent_cursor.is_some());
        let effects = s.apply_event(
            Event::TaskFinished { summary: "Done".into(), note: None, answer: None, usage: Usage::default() },
            20,
        );
        assert!(effects.cursor_changed);
        assert!(s.agent_cursor.is_none());
    }

    #[test]
    fn onboarding_skipped_in_demo_and_after_completion() {
        let mut normal = ViewState::new(true, false);
        assert!(normal.needs_onboarding());
        let mut cfg = normal.config.clone();
        cfg.general.onboarded = true;
        normal.apply_event(Event::ConfigChanged { config: Box::new(cfg) }, 10);
        assert!(!normal.needs_onboarding());

        let demo = ViewState::new(true, true);
        assert!(!demo.needs_onboarding());
    }

    #[test]
    fn a_closed_bar_does_not_listen() {
        let state = |s: &mut ViewState, state| s.apply_event(Event::State { state }, 10).session_over;
        let mut s = ViewState::new(true, false);
        assert_eq!(s.panel_hidden(), []);

        // Closed before `Activate` finishes: deactivate as soon as `Listening` arrives.
        assert!(state(&mut s, SessionState::Listening));
        s.apply_event(Event::Capturing { screen: true, microphone: true }, 10);
        s.panel_visible = true;
        assert_eq!(s.panel_hidden(), [Command::Deactivate], "even while the microphone is on");

        // A task finishes, but nobody listens meanwhile, and nothing is left when it has.
        s.panel_visible = true;
        state(&mut s, SessionState::Executing);
        assert_eq!(s.panel_hidden(), [Command::SetMicrophone { on: false }]);
        assert!(!state(&mut s, SessionState::AwaitingConfirmation) && !state(&mut s, SessionState::Executing));
        assert!(state(&mut s, SessionState::Listening));

        // Unless the bar has been opened again.
        state(&mut s, SessionState::Executing);
        s.panel_visible = true;
        assert!(!state(&mut s, SessionState::Listening));
    }

    #[test]
    fn the_shortcut_mutes_and_unmutes_only_while_the_bar_is_open() {
        let mut s = ViewState::new(true, false);
        s.apply_event(Event::State { state: SessionState::Executing }, 10);
        assert_eq!(s.microphone_toggled(), None, "a closed bar must not begin to listen");
        s.panel_visible = true;
        assert_eq!(s.microphone_toggled(), Some(Command::SetMicrophone { on: true }));
        s.apply_event(Event::Capturing { screen: false, microphone: true }, 20);
        assert_eq!(s.microphone_toggled(), Some(Command::SetMicrophone { on: false }));
    }

    #[test]
    fn defaults_are_not_mistaken_for_the_users_settings() {
        let mut s = ViewState::new(true, false);
        assert!(!s.configured, "nothing may be decided from the settings yet");
        let mut config = Config::default();
        config.general.onboarded = true;
        s.apply_event(Event::ConfigChanged { config: Box::new(config) }, 0);
        assert!(s.configured && !s.needs_onboarding());
    }

    #[test]
    fn lists_are_asked_for_once_and_again_when_they_failed() {
        let mut s = ViewState::new(true, false);
        let providers = ["openai", "ollama"].into_iter().filter_map(freesky_providers::service).collect();
        let mut config = Config { providers, ..Config::default() };
        s.apply_event(Event::ConfigChanged { config: Box::new(config.clone()) }, 0);
        assert_eq!(s.unknown_lists(), ["openai", "ollama"]);
        for provider in s.unknown_lists() {
            s.sent(&Command::ListModels { provider });
        }
        assert!(s.unknown_lists().is_empty(), "they are on their way");
        let answer = |provider: &str, error: Option<&str>| Event::Models {
            provider: provider.into(),
            models: vec![],
            error: error.map(String::from),
        };
        s.apply_event(answer("openai", None), 1);
        s.apply_event(answer("ollama", Some("It is not running.")), 1);
        assert_eq!(s.unknown_lists(), ["ollama"]);
        s.sent(&Command::ListModels { provider: "ollama".into() });
        assert_eq!(s.models.get("ollama"), None, "the old reason is gone while it is asked again");

        config.providers.remove(0);
        s.apply_event(Event::ConfigChanged { config: Box::new(config) }, 2);
        assert!(s.models.is_empty(), "nothing is left of what is disconnected");
    }

    #[test]
    fn a_new_attempt_to_connect_does_not_begin_with_the_end_of_the_last() {
        let mut s = ViewState::new(true, false);
        let failed = ConnectStep::Failed { message: "No.".into(), hint: None };
        s.apply_event(Event::Connecting { step: failed.clone() }, 0);
        assert_eq!(s.connecting, Some(failed));
        let to = freesky_api::protocol::Connection::Service { service: "ollama".into(), key: None };
        s.sent(&Command::Connect { to });
        assert_eq!(s.connecting, None);
    }

    #[test]
    fn a_test_of_a_receiver_is_about_the_address_that_was_tested() {
        let mut s = ViewState::new(true, false);
        let test = |signal, endpoint: &str| Command::TestTelemetry { signal, endpoint: endpoint.into() };
        let tested = |signal, endpoint: &str, error: Option<&str>| Event::TelemetryTested {
            signal,
            endpoint: endpoint.into(),
            error: error.map(String::from),
        };
        let (traces, logs) = (Signal::Traces, Signal::Logs);
        s.sent(&test(traces, "http://a"));
        s.sent(&test(traces, "http://b"));
        s.sent(&test(logs, "http://a"));
        s.apply_event(tested(traces, "http://a", Some("Nobody answers")), 10);
        assert_eq!(s.telemetry_tests[&traces].result, None, "The answer about the first comes too late");
        assert_eq!(s.telemetry_tests[&logs].result, None, "And is not about the logs");
        // A test saves the address first, and the core confirms that while the test is under way.
        s.apply_event(Event::ConfigChanged { config: Box::new(Config::default()) }, 15);
        s.apply_event(tested(traces, "http://b", None), 20);
        s.apply_event(tested(logs, "http://a", Some("Nobody answers")), 25);
        assert_eq!(s.telemetry_tests[&traces].result, Some(Ok(())));
        assert_eq!(s.telemetry_tests[&logs].result, Some(Err("Nobody answers".into())));
        let receivers = BTreeMap::from([(logs, "http://c".to_string())]);
        let overruled =
            Event::TelemetryOverruled { usage: Some(UsageLevel::Off), receivers: receivers.clone(), token: true };
        s.apply_event(overruled, 40);
        assert!(s.token_overruled);
        s.apply_event(Event::TelemetryToken { error: Some("This is no token".into()) }, 50);
        assert_eq!((s.token_answers, s.telemetry_tests.len()), (1, 2));
        assert_eq!(s.token_refused.as_deref(), Some("This is no token"));
        s.apply_event(Event::TelemetryToken { error: None }, 60);
        assert_eq!((s.token_answers, s.telemetry_tests.len(), &s.token_refused), (2, 0, &None));
        assert_eq!((s.usage_overruled, s.receivers_overruled), (Some(UsageLevel::Off), receivers));
    }

    const ABSENT: OnDevice = OnDevice::Absent { bytes: 279_170_720 };
    const READY: OnDevice = OnDevice::Ready { bytes: 279_170_720 };

    fn downloading(done: u64, waiting: bool) -> OnDevice {
        OnDevice::Downloading { done: done * 1_000_000, bytes: 279_170_720, waiting }
    }

    /// The microphone was wanted, and this computer is not ready.
    fn deaf(chosen: bool, setup: OnDevice) -> ViewState {
        let mut s = ViewState::new(true, false);
        s.panel_visible = true;
        s.config.transcriber = chosen.then(ModelRef::on_device);
        s.session = SessionState::Listening;
        s.apply_event(Event::OnDevice { setup }, 0);
        s.apply_event(Event::OnDeviceNeeded, 0);
        s
    }

    fn words(s: &ViewState) -> (String, String, Option<&'static str>) {
        let caption = s.bar().caption.expect("a caption");
        (caption.text, caption.detail.unwrap_or_default(), caption.button)
    }

    #[test]
    fn the_bar_says_nothing_of_a_download_unless_somebody_wants_to_speak() {
        let mut s = ViewState::new(true, false);
        s.panel_visible = true;
        s.config.transcriber = Some(ModelRef::on_device());
        for setup in [ABSENT, downloading(1, false), downloading(1, true), READY] {
            s.apply_event(Event::OnDevice { setup }, 0);
            assert_eq!(s.bar().caption, None, "{setup:?}");
        }
        let failed = OnDevice::Failed { why: SetupFault::Disk, needed: 0, bytes: 279_170_720 };
        s.apply_event(Event::OnDevice { setup: failed }, 0);
        assert_eq!(s.bar().caption, None);
    }

    #[test]
    fn whoever_wants_to_speak_too_early_sees_how_far_it_is() {
        let words_of = |chosen, setup| words(&deaf(chosen, setup));
        let nobody = "Nothing is set up to listen to you.";
        let offer = "This computer can do it, with one download of 279 MB.";
        let meanwhile = "You can type meanwhile.";
        assert_eq!(words_of(false, ABSENT), (nobody.into(), offer.into(), Some("Set Up")));
        assert_eq!(words_of(false, READY), (nobody.into(), "This computer can do it.".into(), Some("Set Up")));
        assert_eq!(words_of(true, ABSENT), ("Getting ready to listen.".into(), meanwhile.into(), None));
        assert_eq!(
            words_of(true, downloading(112, false)),
            ("Getting ready to listen: 40 %.".into(), meanwhile.into(), None)
        );
        let back = format!("It continues when the connection is back. {meanwhile}");
        assert_eq!(words_of(true, downloading(112, true)), ("Getting ready to listen: 40 %.".into(), back, None));
        assert_eq!(
            words_of(true, READY),
            ("FreeSky can listen now.".into(), "Turn on the microphone and speak.".into(), None)
        );
        let failed = OnDevice::Failed { why: SetupFault::NoRoom, needed: 379_000_000, bytes: 279_170_720 };
        let full = "There is not enough room on this computer. Free 379 MB, then try again.";
        assert_eq!(words_of(true, failed), ("Listening could not be set up.".into(), full.into(), Some("Try Again")));
        for (setup, kind) in [(downloading(1, true), CaptionKind::Word), (failed, CaptionKind::Problem)] {
            assert_eq!(deaf(true, setup).bar().caption.unwrap().kind, kind);
        }
    }

    #[test]
    fn a_screen_reader_does_not_hear_each_per_cent() {
        let subject = |setup| deaf(true, setup).bar().caption.unwrap().subject;
        assert_eq!(subject(downloading(10, false)), subject(downloading(200, true)));
        assert_ne!(subject(downloading(200, false)), subject(READY));
        assert_ne!(deaf(false, ABSENT).bar().caption.unwrap().subject, subject(ABSENT));
    }

    #[test]
    fn what_the_bar_says_of_listening_goes_once_it_no_longer_matters() {
        let gone = |change: &dyn Fn(&mut ViewState)| {
            let mut s = deaf(true, downloading(1, false));
            change(&mut s);
            s.bar().caption.is_none()
        };
        let ear = ModelRef { provider: "gemini".into(), model: "ear".into(), coordinates: None };
        let other = Config { transcriber: Some(ear), ..Config::default() };
        assert!(gone(&|s| s.dismiss_caption()));
        assert!(gone(&|s| _ = s.panel_hidden()));
        assert!(gone(&|s| _ = s.apply_event(Event::State { state: SessionState::Executing }, 0)));
        assert!(gone(&|s| _ = s.apply_event(Event::Capturing { screen: false, microphone: true }, 0)));
        assert!(gone(&|s| _ = s.apply_event(Event::ConfigChanged { config: Box::new(other.clone()) }, 0)));
        assert!(!gone(&|s| _ = s.apply_event(Event::Capturing { screen: false, microphone: false }, 0)));

        // The user has given it up, and may think again.
        let mut s = deaf(true, downloading(1, false));
        s.apply_event(Event::ConfigChanged { config: Box::default() }, 0);
        s.apply_event(Event::OnDevice { setup: ABSENT }, 0);
        assert_eq!(words(&s).2, Some("Set Up"));
    }

    #[test]
    fn during_a_task_the_bar_offers_nothing_that_would_be_refused() {
        let mut s = deaf(false, ABSENT);
        assert_eq!(words(&s).2, Some("Set Up"));
        s.session = SessionState::Executing;
        assert_eq!(words(&s).2, None);
    }

    #[test]
    fn the_latest_of_two_things_is_said_first() {
        let mut s = ViewState::new(true, false);
        s.apply_event(Event::Problem { message: "Old".into(), hint: None }, 0);
        s.apply_event(Event::OnDevice { setup: ABSENT }, 0);
        s.apply_event(Event::OnDeviceNeeded, 0);
        assert_eq!(words(&s).0, "Nothing is set up to listen to you.");
        s.apply_event(Event::Problem { message: "New".into(), hint: None }, 0);
        assert_eq!(words(&s).0, "New");
        s.dismiss_caption();
        assert_eq!(words(&s).0, "Nothing is set up to listen to you.");
    }

    #[test]
    fn problem_banner_sets_and_dismisses() {
        let mut s = ViewState::new(true, false);
        s.apply_event(Event::Problem { message: "No key".into(), hint: Some("Open Settings".into()) }, 10);
        assert_eq!(s.problem.as_ref().unwrap().message, "No key");
        s.dismiss_caption();
        assert!(s.problem.is_none());
    }
}
