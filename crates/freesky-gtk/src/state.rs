//! Pure view-model state updated by `freesky_api::Event`s.
//!
//! Kept strictly free of GTK types so all state transitions, guards, and
//! presentation rules are covered by fast unit tests.

use std::collections::{BTreeMap, HashMap};

use freesky_api::{
    Action, Config, Event, Point, Rect, Risk, SessionState,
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

/// Non-redundant status row shown below the latest reply only when an action is
/// on hold or finished with a notable outcome. Never duplicates `"Working: ..."`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionBanner {
    /// Task is paused waiting for confirmation or human control (no busy icon).
    OnHold { text: String, show_resume: bool },
    /// Completed with a notable outcome (failed, refused, or stopped).
    Outcome { text: String, is_error: bool },
}

/// Compact activity split for the floating bar so it stays a command bar rather
/// than a chat log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityView {
    pub latest_request: Option<String>,
    pub latest_reply: Option<String>,
    pub earlier: Vec<PanelMessage>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasKind {
    /// What the user wanted to know. Stays until they close it or ask for something else.
    Answer,
    /// The agent waits for a word from the user.
    Question,
    /// How it went. Goes away by itself.
    Note,
}

/// What is written on the desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Canvas {
    /// Tells it from the same words said again.
    pub id: u64,
    pub kind: CanvasKind,
    pub text: String,
}

impl Canvas {
    /// As long as it takes to notice and read it.
    pub fn lasts_ms(&self) -> Option<u64> {
        (self.kind == CanvasKind::Note).then(|| (3000 + 60 * self.text.chars().count() as u64).clamp(5000, 14_000))
    }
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
}

#[derive(Debug, Clone)]
pub struct ViewState {
    pub session: SessionState,
    pub panel_visible: bool,
    /// The user's settings have arrived. Until then `config` holds the defaults.
    pub configured: bool,
    /// How often the notes were deleted, as confirmed by the core.
    pub times_forgotten: u32,
    pub draft_text: String,
    pub messages: Vec<PanelMessage>,
    pub current_action: Option<RunningAction>,
    pub last_task_summary: Option<String>,
    pub canvas: Option<Canvas>,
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
            draft_text: String::new(),
            messages: Vec::new(),
            current_action: None,
            last_task_summary: None,
            canvas: None,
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
                self.session = state;
                if state == SessionState::Executing {
                    // About something earlier. What is still wrong will be said again.
                    self.problem = None;
                    self.canvas = None;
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
            Event::MicrophoneLevel { level } => {
                self.mic_level = level.clamp(0.0, 1.0);
            }
            Event::Question { text } => self.write(CanvasKind::Question, text, now_ms),
            Event::TaskFinished { summary, answer, .. } => {
                let (kind, text) =
                    answer.map_or((CanvasKind::Note, summary.clone()), |answer| (CanvasKind::Answer, answer));
                self.write(kind, text, now_ms);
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

    /// Single status line shown in the floating bar header.
    pub fn status_line(&self) -> String {
        match self.session {
            SessionState::Idle => strings::STATUS_READY.to_string(),
            SessionState::Listening if self.capturing_mic => strings::STATUS_LISTENING.to_string(),
            SessionState::Listening => strings::STATUS_READY.to_string(),
            SessionState::Executing => match &self.current_action {
                Some(action) if action.outcome.is_none() => strings::status_working(&action.summary),
                _ => strings::STATUS_WORKING.to_string(),
            },
            SessionState::HumanControl => match self.human_control_remaining_secs {
                Some(secs) if secs > 0 => strings::status_human_control_resuming(secs),
                _ => strings::STATUS_HUMAN_CONTROL.to_string(),
            },
            SessionState::AwaitingConfirmation => strings::STATUS_AWAITING_CONFIRMATION.to_string(),
        }
    }

    /// Splits stored messages into the latest request (one dimmed line), the
    /// latest reply (plain text), and earlier turns behind the "Earlier" toggle.
    pub fn activity_view(&self) -> ActivityView {
        let latest_user_idx = self.messages.iter().rposition(|m| m.speaker == Speaker::User);
        let latest_agent_idx = match latest_user_idx {
            Some(u) => self.messages.iter().rposition(|m| m.speaker == Speaker::Agent).filter(|&a| a > u),
            None => self.messages.iter().rposition(|m| m.speaker == Speaker::Agent),
        };
        let latest_request = latest_user_idx.map(|i| self.messages[i].text.clone());
        let latest_reply = latest_agent_idx.map(|i| self.messages[i].text.clone());
        let earlier = self
            .messages
            .iter()
            .enumerate()
            .filter(|(idx, _)| Some(*idx) != latest_user_idx && Some(*idx) != latest_agent_idx)
            .map(|(_, m)| m.clone())
            .collect();
        ActivityView { latest_request, latest_reply, earlier }
    }

    /// Secondary row shown below the latest reply only when something is on hold
    /// or finished with an error/cancellation. Never duplicates the running status line.
    pub fn action_banner(&self) -> Option<ActionBanner> {
        match self.session {
            SessionState::Executing => None,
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
            SessionState::Idle | SessionState::Listening => match self.current_action.as_ref()?.outcome.as_ref()? {
                ActionOutcome::Failed { message } => {
                    Some(ActionBanner::Outcome { text: strings::outcome_failed(message), is_error: true })
                }
                ActionOutcome::Refused { message } => {
                    Some(ActionBanner::Outcome { text: strings::outcome_refused(message), is_error: true })
                }
                ActionOutcome::Cancelled if self.session == SessionState::Idle => {
                    Some(ActionBanner::Outcome { text: strings::OUTCOME_CANCELLED.to_string(), is_error: false })
                }
                ActionOutcome::Done | ActionOutcome::Cancelled => None,
            },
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

    /// Inline capture badge lives inside the open panel so only one Stop button is on screen.
    pub fn show_inline_capture_indicator(&self) -> bool {
        self.is_capturing() && self.panel_visible
    }

    /// Separate floating capture pill appears only when the panel is minimised,
    /// keeping capture status and Stop reachable at all times.
    pub fn show_floating_capture_pill(&self) -> bool {
        self.is_capturing() && !self.panel_visible
    }

    /// Capture indicator label (always accompanied by an icon; never colour alone).
    pub fn capture_indicator_label(&self) -> &'static str {
        match (self.capturing_screen, self.capturing_mic) {
            (true, true) => strings::CAPTURING_BOTH,
            (true, false) => strings::CAPTURING_SCREEN,
            (false, true) => strings::CAPTURING_MIC,
            (false, false) => "",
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

    /// Dismisses the current problem banner.
    pub fn dismiss_problem(&mut self) {
        self.problem = None;
    }

    fn write(&mut self, kind: CanvasKind, text: String, now_ms: u64) {
        self.canvas = (!text.trim().is_empty()).then_some(Canvas { id: now_ms, kind, text });
    }

    /// The canvas goes with the panel, and comes back with it.
    pub fn visible_canvas(&self) -> Option<&Canvas> {
        self.canvas.as_ref().filter(|_| self.panel_visible)
    }

    /// `true` if something has been there long enough and is gone now.
    pub fn expire_canvas(&mut self, now_ms: u64) -> bool {
        self.canvas.take_if(|canvas| canvas.lasts_ms().is_some_and(|ms| canvas.id + ms <= now_ms)).is_some()
    }

    /// Whoever puts FreeSky away has read how it went.
    pub fn panel_hidden(&mut self) {
        self.panel_visible = false;
        self.canvas.take_if(|canvas| canvas.kind == CanvasKind::Note);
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
    /// Whether the session should end when the panel is hidden. Nobody expects to be
    /// recorded by something they closed, but a running task or an open microphone is
    /// a reason to go on, and then the indicator shows it.
    pub fn ends_when_hidden(&self) -> bool {
        self.session == SessionState::Listening && !self.capturing_mic
    }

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

/// Computes the exact logical desktop rectangle of a top-right anchored layer surface.
pub fn top_right_layer_rect(monitor: Rect, margin_top: f64, margin_right: f64, width: f64, height: f64) -> Rect {
    Rect::new(monitor.x + monitor.w - margin_right - width, monitor.y + margin_top, width, height)
}

/// Computes the exact logical desktop rectangle of a top-center anchored layer surface.
pub fn top_center_layer_rect(monitor: Rect, margin_top: f64, width: f64, height: f64) -> Rect {
    Rect::new(monitor.x + (monitor.w - width) / 2.0, monitor.y + margin_top, width, height)
}

/// Computes the exact logical desktop rectangle of a centered window on a monitor.
pub fn centered_rect(monitor: Rect, width: f64, height: f64) -> Rect {
    Rect::new(monitor.x + (monitor.w - width) / 2.0, monitor.y + (monitor.h - height) / 2.0, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use freesky_api::model::Usage;

    #[test]
    fn status_line_tracks_session_states() {
        let mut s = ViewState::new(true, false);
        assert_eq!(s.status_line(), "Ready");
        assert!(s.escape_should_minimise());

        s.apply_event(Event::State { state: SessionState::Listening }, 100);
        assert_eq!(s.status_line(), "Ready", "nobody is listening while the microphone is off");
        assert!(s.escape_should_minimise());
        s.apply_event(Event::Capturing { screen: true, microphone: true }, 110);
        assert_eq!(s.status_line(), "Listening");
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
        assert_eq!(s.status_line(), "Working: opening Files");
        assert!(s.is_task_active());

        s.apply_event(Event::State { state: SessionState::HumanControl }, 300);
        assert_eq!(s.status_line(), "You have control, resuming in 3 s");
        assert!(s.tick_human_control_second());
        assert_eq!(s.status_line(), "You have control, resuming in 2 s");

        s.apply_event(Event::ConfirmationNeeded { id: 9, message: "Delete file".into(), risk: Risk::Delete }, 400);
        assert_eq!(s.status_line(), "Waiting for your answer");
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
        // Running action is in the status line, never duplicated below it.
        assert_eq!(s.status_line(), "Working: opening Files");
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
    fn messages_replace_in_place_and_split_into_latest_and_earlier() {
        let mut s = ViewState::new(true, false);
        s.apply_event(Event::Message { id: 1, speaker: Speaker::User, text: "first task".into(), done: true }, 10);
        s.apply_event(Event::Message { id: 2, speaker: Speaker::Agent, text: "first reply".into(), done: true }, 20);
        s.apply_event(Event::Message { id: 3, speaker: Speaker::User, text: "second task".into(), done: true }, 30);
        s.apply_event(Event::Message { id: 4, speaker: Speaker::Agent, text: "working...".into(), done: false }, 40);
        s.apply_event(Event::Message { id: 4, speaker: Speaker::Agent, text: "second reply".into(), done: true }, 50);

        let view = s.activity_view();
        assert_eq!(view.latest_request.as_deref(), Some("second task"));
        assert_eq!(view.latest_reply.as_deref(), Some("second reply"));
        assert_eq!(view.earlier.len(), 2);
        assert_eq!(view.earlier[0].text, "first task");
        assert_eq!(view.earlier[1].text, "first reply");

        // Bounded total storage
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
        assert!(!s.show_inline_capture_indicator());
        assert!(!s.show_floating_capture_pill());

        // While panel is open, indicator is inside the panel and the floating pill stays hidden.
        s.apply_event(Event::Capturing { screen: true, microphone: false }, 10);
        assert!(s.show_inline_capture_indicator());
        assert!(!s.show_floating_capture_pill());
        assert_eq!(s.capture_indicator_label(), "Screen shared");

        // Minimising the panel brings up the floating pill so capture stays visible.
        s.panel_visible = false;
        assert!(!s.show_inline_capture_indicator());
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
        assert_eq!(top_right_layer_rect(mon, 16.0, 16.0, 420.0, 120.0), Rect::new(844.0, 16.0, 420.0, 120.0));
        assert_eq!(top_center_layer_rect(mon, 10.0, 200.0, 32.0), Rect::new(540.0, 10.0, 200.0, 32.0));
        assert_eq!(centered_rect(mon, 400.0, 220.0), Rect::new(440.0, 290.0, 400.0, 220.0));

        let mut s = ViewState::new(true, false);
        let rects = vec![Rect::new(844.0, 16.0, 420.0, 120.0)];
        assert!(s.update_own_windows(rects.clone()).is_some());
        assert!(s.update_own_windows(rects).is_none());
    }

    #[test]
    fn the_canvas_goes_with_the_panel_and_with_the_next_request() {
        let finished = |answer: Option<&str>| Event::TaskFinished {
            summary: "Sent.".into(),
            answer: answer.map(String::from),
            usage: Usage::default(),
        };
        let mut s = ViewState::new(true, false);
        s.panel_visible = true;
        s.apply_event(finished(Some("- One")), 10);
        let kind = |s: &ViewState| s.visible_canvas().map(|canvas| (canvas.kind, canvas.text.clone()));
        assert_eq!(kind(&s), Some((CanvasKind::Answer, "- One".into())));
        s.panel_hidden();
        assert_eq!(kind(&s), None);
        s.panel_visible = true;
        assert!(kind(&s).is_some() && !s.expire_canvas(1_000_000), "an answer waits to be read");
        s.apply_event(Event::State { state: SessionState::Executing }, 20);
        assert_eq!(kind(&s), None);

        s.apply_event(Event::Question { text: "Which one?".into() }, 30);
        assert_eq!(kind(&s), Some((CanvasKind::Question, "Which one?".into())));

        s.apply_event(finished(None), 1000);
        assert_eq!(kind(&s), Some((CanvasKind::Note, "Sent.".into())));
        assert!(!s.expire_canvas(5900) && s.expire_canvas(6000));
        s.apply_event(finished(None), 7000);
        s.panel_hidden();
        s.panel_visible = true;
        assert_eq!(kind(&s), None, "how it went is old news by now");
    }

    #[test]
    fn task_finished_clears_agent_cursor() {
        let mut s = ViewState::new(true, false);
        s.apply_event(Event::AgentCursor { at: Point::new(100.0, 200.0) }, 10);
        assert!(s.agent_cursor.is_some());
        let effects =
            s.apply_event(Event::TaskFinished { summary: "Done".into(), answer: None, usage: Usage::default() }, 20);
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
    fn hiding_the_panel_ends_only_a_session_with_nothing_to_do() {
        let mut s = ViewState::new(true, false);
        assert!(!s.ends_when_hidden());
        s.apply_event(Event::State { state: SessionState::Listening }, 0);
        assert!(s.ends_when_hidden());
        s.apply_event(Event::Capturing { screen: true, microphone: true }, 1);
        assert!(!s.ends_when_hidden(), "the user is talking to it");
        s.apply_event(Event::Capturing { screen: true, microphone: false }, 2);
        for state in [SessionState::Executing, SessionState::HumanControl, SessionState::AwaitingConfirmation] {
            s.apply_event(Event::State { state }, 3);
            assert!(!s.ends_when_hidden(), "{state:?}");
        }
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
        s.dismiss_problem();
        assert!(s.problem.is_none());
    }
}
