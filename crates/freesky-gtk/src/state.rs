//! Pure view-model state updated by `freesky_api::Event`s.
//!
//! Kept strictly free of GTK types so all state transitions, guards, and
//! presentation rules are covered by fast unit tests.

use std::collections::{BTreeMap, HashMap};

use freesky_api::{
    Action, Command, Config, Event, Point, Rect, Risk, SessionState,
    platform::{Capabilities, Permission, PermissionStatus},
    protocol::{ActionOutcome, OverlayItem, OverlayShape, Speaker},
};

use crate::strings;

/// Maximum number of recent messages kept in memory (latest turn is shown
/// inline; older turns collapse behind the "Earlier" control).
pub const MAX_STORED_MESSAGES: usize = 20;

/// Confirmation cards ignore input during this window to prevent stray
/// keystrokes meant for another application from accepting or denying an action.
pub const CONFIRMATION_INPUT_GUARD_MS: u64 = 400;

/// Shown below the bar when an action is on hold. Never duplicates `"Working: ..."`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionBanner {
    /// Task is paused waiting for confirmation or human control (no busy icon).
    OnHold { text: String, show_resume: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelMessage {
    pub id: u64,
    pub speaker: Speaker,
    pub text: String,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunningAction {
    pub id: u64,
    pub action: Action,
    pub summary: String,
    pub outcome: Option<ActionOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingConfirmation {
    pub id: u64,
    pub message: String,
    pub risk: Risk,
    pub opened_at_ms: u64,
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

/// What the user has said, for the label below the bar: they see that it was understood.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    pub at_ms: u64,
    pub text: String,
}

impl Heard {
    /// As long as it takes to notice and read it.
    fn is_over(&self, now_ms: u64) -> bool {
        self.at_ms + (2500 + 55 * self.text.chars().count() as u64).clamp(4000, 12_000) <= now_ms
    }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptionKind {
    Problem,
    /// What the agent needs to know, or what the user would not expect and cannot see.
    Word,
    /// What the user has asked for, as it was understood.
    Request,
    Hold,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caption {
    pub kind: CaptionKind,
    pub text: String,
    pub detail: Option<String>,
}

/// All there is to see of the bar: one line, and at times a small label below it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarView {
    pub mode: BarMode,
    /// Stands in the text field while it is empty.
    pub hint: String,
    pub caption: Option<Caption>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderTestResult {
    pub provider: String,
    pub model: String,
    pub error: Option<String>,
    pub latency_ms: u32,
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
}

#[derive(Debug, Clone)]
pub struct ViewState {
    pub session: SessionState,
    pub panel_visible: bool,
    /// The user's settings have arrived. Until then `config` holds the defaults.
    pub configured: bool,
    /// How often the notes were deleted, as confirmed by the core.
    pub times_forgotten: u32,
    /// The computer must stay on although nobody touches it.
    pub stays_awake: bool,
    pub draft_text: String,
    pub messages: Vec<PanelMessage>,
    pub current_action: Option<RunningAction>,
    pub last_task_summary: Option<String>,
    pub canvas: Option<Canvas>,
    /// When it goes by itself. Not while the pointer is on it.
    canvas_until: Option<u64>,
    /// To show it again after it was closed.
    pub last_answer: Option<String>,
    pub word: Option<Word>,
    pub heard: Option<Heard>,
    /// The present task has led to something. A stray word that has not is not worth showing.
    has_acted: bool,
    /// What was typed last. The user knows it without being told.
    typed: String,
    pub overlays: Vec<OverlayItem>,
    pub agent_cursor: Option<Point>,
    pub confirmation: Option<PendingConfirmation>,
    pub capturing_screen: bool,
    pub capturing_mic: bool,
    pub mic_level: f32,
    pub human_control_remaining_secs: Option<u32>,
    pub capabilities: Capabilities,
    pub layer_shell_available: bool,
    pub gnome_overlay_notice_pending: bool,
    pub gnome_overlay_notice_dismissed: bool,
    pub config: Config,
    pub key_present: BTreeMap<String, bool>,
    pub permissions: HashMap<Permission, PermissionStatus>,
    pub provider_test: Option<ProviderTestResult>,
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
            times_forgotten: 0,
            stays_awake: false,
            draft_text: String::new(),
            messages: Vec::new(),
            current_action: None,
            last_task_summary: None,
            canvas: None,
            last_answer: None,
            canvas_until: None,
            word: None,
            heard: None,
            has_acted: false,
            typed: String::new(),
            overlays: Vec::new(),
            agent_cursor: None,
            confirmation: None,
            capturing_screen: false,
            capturing_mic: false,
            mic_level: 0.0,
            human_control_remaining_secs: None,
            capabilities: Capabilities {
                desktop: String::new(),
                detects_takeover: true,
                global_escape: true,
                hides_own_windows: false,
                excludes_apps: false,
                overlays: layer_shell_available,
            },
            layer_shell_available,
            gnome_overlay_notice_pending: false,
            gnome_overlay_notice_dismissed: false,
            config: Config::default(),
            key_present: BTreeMap::new(),
            permissions,
            provider_test: None,
            problem: None,
            own_windows: Vec::new(),
            demo_mode,
        }
    }

    /// Updates state in response to one protocol `Event`.
    pub fn apply_event(&mut self, event: Event, now_ms: u64) -> StateEffects {
        let mut effects = StateEffects::default();

        match event {
            Event::State { state } => {
                effects.session_over = self.is_task_active() && state == SessionState::Listening && !self.panel_visible;
                self.session = state;
                if state == SessionState::Executing {
                    // About something earlier. What is still wrong will be said again.
                    self.problem = None;
                    self.canvas = None;
                    self.word = None;
                } else {
                    self.has_acted &= self.is_task_active();
                }
                match state {
                    SessionState::HumanControl => {
                        self.human_control_remaining_secs = self.config.control.resume_after_secs;
                    }
                    SessionState::Idle => {
                        self.human_control_remaining_secs = None;
                        self.agent_cursor = None;
                        effects.cursor_changed = true;
                        if let Some(action) = &mut self.current_action
                            && action.outcome.is_none()
                        {
                            action.outcome = Some(ActionOutcome::Cancelled);
                        }
                    }
                    SessionState::Listening | SessionState::Executing | SessionState::AwaitingConfirmation => {
                        self.human_control_remaining_secs = None;
                    }
                }
            }
            Event::Message { id, speaker, text, done } => {
                // What the agent says while it works is for itself.
                if speaker == Speaker::User {
                    let new = done && text != self.typed;
                    self.heard = new.then(|| Heard { at_ms: now_ms, text: text.clone() });
                }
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
            Event::ActionStarted { id, action, summary } => {
                self.has_acted = true;
                self.current_action = Some(RunningAction { id, action, summary, outcome: None });
            }
            Event::ActionFinished { id, outcome } => {
                if let Some(action) = &mut self.current_action
                    && action.id == id
                {
                    action.outcome = Some(outcome);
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
                    if !microphone {
                        self.mic_level = 0.0;
                    }
                    effects.capture_changed = true;
                }
            }
            // For the log of the Mac application.
            Event::Transcribed { .. } => {}
            Event::MicrophoneLevel { level } => {
                self.mic_level = level.clamp(0.0, 1.0);
            }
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
                }
                self.last_task_summary = Some(summary);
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
                self.config = *config;
                effects.config_changed = true;
            }
            Event::KeyStatus { provider, present } => {
                self.key_present.insert(provider, present);
            }
            Event::ProviderTested { provider, model, error, latency_ms } => {
                self.provider_test = Some(ProviderTestResult { provider, model, error, latency_ms });
            }
            Event::SessionForgotten => {
                (self.canvas, self.last_answer, self.word) = (None, None, None);
                self.messages.clear();
            }
            Event::StayAwake { on } => self.stays_awake = on,
            // The settings window claims it by itself for now.
            Event::MemoryCleared => self.times_forgotten += 1,
            Event::Problem { message, hint } => {
                self.problem = Some(ProblemNotice { message, hint });
            }
        }

        effects
    }

    /// Ticks the 1-second human-control countdown. Returns true if the display changed.
    pub fn tick_human_control_second(&mut self) -> bool {
        if self.session != SessionState::HumanControl {
            return false;
        }
        if let Some(remaining) = self.human_control_remaining_secs
            && remaining > 1
        {
            self.human_control_remaining_secs = Some(remaining - 1);
            return true;
        }
        false
    }

    pub fn bar(&self) -> BarView {
        let mode = match self.session {
            SessionState::Listening if self.capturing_mic => BarMode::Listening,
            SessionState::Idle | SessionState::Listening => BarMode::Idle,
            SessionState::Executing => BarMode::Working,
            SessionState::HumanControl => BarMode::Paused,
            SessionState::AwaitingConfirmation => BarMode::Asking,
        };
        let hint = match mode {
            BarMode::Idle => strings::HINT_IDLE.to_string(),
            BarMode::Listening => strings::HINT_LISTENING.to_string(),
            BarMode::Working => match &self.current_action {
                Some(action) if action.outcome.is_none() => strings::working(&action.summary),
                _ => strings::STATUS_WORKING.to_string(),
            },
            BarMode::Paused => match self.human_control_remaining_secs {
                Some(secs) if secs > 0 => strings::status_human_control_resuming(secs),
                _ => strings::STATUS_HUMAN_CONTROL.to_string(),
            },
            BarMode::Asking => strings::STATUS_AWAITING_CONFIRMATION.to_string(),
        };
        BarView { mode, hint, caption: self.caption(mode) }
    }

    fn caption(&self, mode: BarMode) -> Option<Caption> {
        let caption = |kind, text: &str| Some(Caption { kind, text: text.into(), detail: None });
        if let Some(problem) = &self.problem {
            let (text, detail) = (problem.message.clone(), problem.hint.clone());
            return Some(Caption { kind: CaptionKind::Problem, text, detail });
        }
        // The question says it already.
        if mode == BarMode::Asking {
            return None;
        }
        if let Some(ActionBanner::OnHold { text, .. }) = self.action_banner() {
            return caption(CaptionKind::Hold, &text);
        }
        if let Some(word) = &self.word {
            return caption(CaptionKind::Word, &word.text);
        }
        let heard = self.heard.as_ref().filter(|_| mode == BarMode::Working && self.has_acted)?;
        caption(CaptionKind::Request, &heard.text)
    }

    /// Only when something is on hold. Never duplicates the running status line.
    pub fn action_banner(&self) -> Option<ActionBanner> {
        match self.session {
            SessionState::Idle | SessionState::Listening | SessionState::Executing => None,
            SessionState::AwaitingConfirmation => self
                .current_action
                .as_ref()
                .filter(|a| a.outcome.is_none() && !a.summary.trim().is_empty())
                .map(|a| ActionBanner::OnHold { text: strings::action_on_hold(&a.summary), show_resume: false }),
            SessionState::HumanControl => {
                let text = match &self.current_action {
                    Some(a) if a.outcome.is_none() && !a.summary.trim().is_empty() => {
                        strings::action_on_hold(&a.summary)
                    }
                    _ => strings::ON_HOLD_PAUSED.to_string(),
                };
                Some(ActionBanner::OnHold { text, show_resume: true })
            }
        }
    }

    /// Whether a task or capture session is currently running and Stop must be reachable.
    pub fn is_task_active(&self) -> bool {
        matches!(
            self.session,
            SessionState::Executing | SessionState::HumanControl | SessionState::AwaitingConfirmation
        )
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
        if self.problem.take().is_none() {
            self.word = None;
        }
    }

    fn write(&mut self, text: String, now_ms: u64) {
        self.canvas = Some(Canvas { id: now_ms, text });
        self.hover_canvas(false, now_ms);
    }

    pub fn show_last_answer(&mut self, now_ms: u64) {
        if let Some(text) = self.last_answer.clone() {
            self.write(text, now_ms);
        }
    }

    /// Whoever has the pointer on it is still reading.
    pub fn hover_canvas(&mut self, on: bool, now_ms: u64) {
        let read = self.canvas.as_ref().filter(|_| !on);
        self.canvas_until = read.map(|canvas| now_ms + reading_ms(30_000, &canvas.text));
    }

    pub fn note_typed(&mut self, text: &str) {
        self.typed = text.into();
    }

    /// The canvas goes with the panel, and comes back with it.
    pub fn visible_canvas(&self) -> Option<&Canvas> {
        self.canvas.as_ref().filter(|_| self.panel_visible)
    }

    /// `true` if something has been there long enough and is gone now.
    pub fn expire(&mut self, now_ms: u64) -> bool {
        let read = self.canvas_until.take_if(|until| *until <= now_ms).is_some() && self.canvas.take().is_some();
        let word = self.word.take_if(|word| word.until.is_some_and(|until| until <= now_ms)).is_some();
        self.heard.take_if(|heard| heard.is_over(now_ms)).is_some() | read | word
    }

    /// Nobody expects something they have closed to go on listening. A task that runs may finish,
    /// but it does so without the microphone, and the session ends with it.
    pub fn panel_hidden(&mut self) -> Vec<Command> {
        self.panel_visible = false;
        // Whoever puts FreeSky away has read it. A question is asked again when it is opened.
        self.word.take_if(|word| !word.is_question);
        match self.session {
            SessionState::Idle => vec![],
            SessionState::Listening => vec![Command::Deactivate],
            _ => vec![Command::SetMicrophone { on: false }],
        }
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

/// Computes the exact logical desktop rectangle of a top-center anchored layer surface.
pub fn top_center_layer_rect(monitor: Rect, margin_top: f64, width: f64, height: f64) -> Rect {
    Rect::new(monitor.x + (monitor.w - width) / 2.0, monitor.y + margin_top, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use freesky_api::model::Usage;

    #[test]
    fn the_bar_says_what_is_going_on() {
        let mut s = ViewState::new(true, false);
        let shows = |s: &ViewState| (s.bar().mode, s.bar().hint);
        assert_eq!(shows(&s), (BarMode::Idle, "Ask FreeSky".into()));
        assert!(s.escape_should_minimise());

        s.apply_event(Event::State { state: SessionState::Listening }, 100);
        assert_eq!(s.bar().mode, BarMode::Idle, "nobody is listening while the microphone is off");
        assert!(s.escape_should_minimise());
        s.apply_event(Event::Capturing { screen: true, microphone: true }, 110);
        assert_eq!(shows(&s), (BarMode::Listening, "Talk or type".into()));
        s.apply_event(Event::Capturing { screen: true, microphone: false }, 120);

        s.apply_event(Event::State { state: SessionState::Executing }, 200);
        s.apply_event(
            Event::ActionStarted {
                id: 1,
                action: Action::OpenApp { name: "Files".into() },
                summary: "opening Files".into(),
            },
            210,
        );
        assert_eq!(shows(&s), (BarMode::Working, "Opening Files".into()));
        assert!(s.is_task_active());

        s.apply_event(Event::State { state: SessionState::HumanControl }, 300);
        assert_eq!(shows(&s), (BarMode::Paused, "Paused for 3 s".into()));
        assert!(s.tick_human_control_second());
        assert_eq!(s.bar().hint, "Paused for 2 s");

        s.apply_event(Event::ConfirmationNeeded { id: 9, message: "Delete file".into(), risk: Risk::Delete }, 400);
        assert_eq!(shows(&s), (BarMode::Asking, "Waiting for your answer".into()));
        assert_eq!(s.bar().caption, None, "the question itself is enough");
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
    fn action_banner_never_duplicates_working_and_shows_on_hold() {
        let mut s = ViewState::new(true, false);
        s.apply_event(Event::State { state: SessionState::Executing }, 10);
        s.apply_event(
            Event::ActionStarted {
                id: 1,
                action: Action::OpenApp { name: "Files".into() },
                summary: "opening Files".into(),
            },
            20,
        );
        // The running action is in the bar, never a second time below it.
        assert_eq!(s.bar().hint, "Opening Files");
        assert_eq!(s.action_banner(), None);

        // During confirmation, the row says On hold without a busy state.
        s.apply_event(
            Event::ActionStarted {
                id: 2,
                action: Action::Keypress { keys: vec!["delete".into()] },
                summary: "remove old screenshots".into(),
            },
            30,
        );
        s.apply_event(
            Event::ConfirmationNeeded { id: 9, message: "Move screenshots to trash.".into(), risk: Risk::Delete },
            40,
        );
        assert_eq!(
            s.action_banner(),
            Some(ActionBanner::OnHold { text: "On hold: remove old screenshots".into(), show_resume: false })
        );

        // During takeover, the row says On hold and exposes Resume.
        s.apply_event(Event::State { state: SessionState::HumanControl }, 50);
        assert_eq!(
            s.action_banner(),
            Some(ActionBanner::OnHold { text: "On hold: remove old screenshots".into(), show_resume: true })
        );
    }

    #[test]
    fn the_label_below_shows_one_thing_and_the_most_important_first() {
        let mut s = ViewState::new(true, false);
        let caption = |s: &ViewState| s.bar().caption.map(|caption| (caption.kind, caption.text));
        assert_eq!(caption(&s), None);
        s.apply_event(Event::Message { id: 1, speaker: Speaker::User, text: "open it".into(), done: true }, 10);
        assert_eq!(caption(&s), None);
        s.apply_event(Event::State { state: SessionState::Executing }, 20);
        assert_eq!(caption(&s), None, "a stray word leads to nothing, and is not shown");
        let open = Action::OpenApp { name: "Mail".into() };
        s.apply_event(Event::ActionStarted { id: 1, action: open, summary: "opening Mail".into() }, 25);
        assert_eq!(caption(&s), Some((CaptionKind::Request, "open it".into())), "as it was understood");
        s.apply_event(Event::Message { id: 2, speaker: Speaker::Agent, text: "On it".into(), done: true }, 40);
        assert_eq!(caption(&s), Some((CaptionKind::Request, "open it".into())), "the agent does not chat");

        s.apply_event(Event::Problem { message: "No sound".into(), hint: None }, 60);
        assert_eq!(caption(&s), Some((CaptionKind::Problem, "No sound".into())));
        s.dismiss_caption();
        assert_eq!(caption(&s), Some((CaptionKind::Request, "open it".into())));
        assert!(!s.expire(4000) && s.expire(4010));
        assert_eq!(caption(&s), None);

        s.note_typed("close it");
        s.apply_event(Event::Message { id: 3, speaker: Speaker::User, text: "close it".into(), done: true }, 5000);
        assert_eq!(caption(&s), None, "whoever has typed it knows it");
    }

    #[test]
    fn what_is_written_on_the_desktop_goes_by_itself_once_it_has_been_read() {
        let mut s = ViewState::new(true, false);
        s.panel_visible = true;
        s.write("It is 12.".into(), 0);
        assert!(!s.expire(31_000));
        s.hover_canvas(true, 31_000);
        assert!(!s.expire(500_000), "still being read");
        s.hover_canvas(false, 500_000);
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
    fn mic_level_clamps_and_resets_when_mic_stops() {
        let mut s = ViewState::new(true, false);
        s.apply_event(Event::Capturing { screen: false, microphone: true }, 10);
        s.apply_event(Event::MicrophoneLevel { level: 1.5 }, 20);
        assert_eq!(s.mic_level, 1.0);
        s.apply_event(Event::MicrophoneLevel { level: -0.4 }, 30);
        assert_eq!(s.mic_level, 0.0);
        s.apply_event(Event::MicrophoneLevel { level: 0.6 }, 40);
        s.apply_event(Event::Capturing { screen: false, microphone: false }, 50);
        assert_eq!(s.mic_level, 0.0);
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

        state(&mut s, SessionState::Listening);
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
    fn defaults_are_not_mistaken_for_the_users_settings() {
        let mut s = ViewState::new(true, false);
        assert!(!s.configured, "nothing may be decided from the settings yet");
        let mut config = Config::default();
        config.general.onboarded = true;
        s.apply_event(Event::ConfigChanged { config: Box::new(config) }, 0);
        assert!(s.configured && !s.needs_onboarding());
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
