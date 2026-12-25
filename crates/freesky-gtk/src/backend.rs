//! Connection point between the GTK shell and the FreeSky core.
//!
//! To connect the real `freesky-core`, replace `StubBackend::new` inside
//! [`create_backend`] with an adapter implementing [`Backend`].

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use freesky_api::{
    Action, Command, Config, Event, Point, Rect, Risk, SessionState,
    config::{ModelRef, Provider},
    model::Usage,
    platform::{Capabilities, Permission, PermissionStatus},
    protocol::{ActionOutcome, OverlayItem, OverlayShape, Speaker},
};
use freesky_providers::Preset;
use futures_util::stream::{self, BoxStream};
use gtk4::glib;
use tokio::{sync::mpsc, task::JoinHandle};

use crate::strings;

/// Role a model can fill in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelRole {
    Agent,
    Voice,
    Transcription,
}

/// Converts a `freesky_providers::Preset` into a persisted `Provider` config entry.
pub fn preset_to_provider(preset: &Preset) -> Provider {
    Provider {
        id: preset.id.to_string(),
        style: preset.style,
        base_url: preset.base_url.to_string(),
        key_env: None,
        keyless: preset.keyless,
    }
}

/// Built-in presets with fixed endpoints (excludes the blank `"custom"` template).
pub fn selectable_presets() -> Vec<&'static Preset> {
    freesky_providers::presets().iter().filter(|p| p.id != "custom").collect()
}

/// Finds a built-in preset matching a provider ID.
pub fn preset_by_id(id: &str) -> Option<&'static Preset> {
    freesky_providers::presets().iter().find(|p| p.id == id)
}

/// Human-readable display name for a configured provider (e.g. `"Anthropic"` instead of `"anthropic"`).
pub fn provider_display_name(provider_id: &str) -> String {
    preset_by_id(provider_id).map(|p| p.name.to_string()).unwrap_or_else(|| provider_id.to_string())
}

/// Suggested models for a role, combining live models from `freesky_providers::list_models`
/// (when available) with built-in preset suggestions from `freesky_providers::presets()`.
pub fn suggested_models_for(provider: Option<&Provider>, role: ModelRole, fetched: Option<&[String]>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let static_list: &[&str] = provider
        .and_then(|p| preset_by_id(&p.id))
        .map(|preset| match role {
            ModelRole::Agent => preset.suggested_models,
            ModelRole::Voice => preset.live_models,
            ModelRole::Transcription => preset.transcription_models,
        })
        .unwrap_or(&[]);

    for item in static_list {
        out.push((*item).to_string());
    }
    if let Some(live) = fetched {
        for model in live {
            if !out.contains(model) {
                out.push(model.clone());
            }
            if out.len() >= 12 {
                break;
            }
        }
    }
    out
}

/// Queries `freesky_providers::list_models` off the UI thread and invokes `on_done`
/// on the GTK main loop.
pub fn fetch_models_async(
    provider: Provider,
    key: Option<String>,
    on_done: impl FnOnce(Result<Vec<String>, String>) + 'static,
) {
    let (tx, rx) = std::sync::mpsc::channel::<Result<Vec<String>, String>>();
    std::thread::Builder::new()
        .name("freesky-list-models".into())
        .spawn(move || {
            let res =
                tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string()).and_then(
                    |rt| {
                        rt.block_on(async move {
                            freesky_providers::list_models(&provider, key).await.map_err(|e| e.to_string())
                        })
                    },
                );
            let _ = tx.send(res);
        })
        .ok();

    let mut cb = Some(on_done);
    glib::timeout_add_local(Duration::from_millis(80), move || match rx.try_recv() {
        Ok(result) => {
            if let Some(f) = cb.take() {
                f(result);
            }
            glib::ControlFlow::Break
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
        Err(std::sync::mpsc::TryRecvError::Disconnected) => glib::ControlFlow::Break,
    });
}

pub type EventStream = BoxStream<'static, Event>;

/// Minimal contract the GTK shell needs from the core.
pub trait Backend: Send + Sync {
    fn send(&self, command: Command);
    fn events(&self) -> EventStream;
}

/// Creates the active backend.
///
/// The integrator wires the real `freesky-core` here for `demo == false`,
/// keeping `DemoBackend` for `freesky --demo`.
pub fn create_backend(demo: bool, layer_shell_supported: bool) -> Box<dyn Backend> {
    if demo {
        Box::new(DemoBackend::new(layer_shell_supported))
    } else {
        Box::new(StubBackend::new(layer_shell_supported))
    }
}

fn detect_capabilities(layer_shell_supported: bool) -> Capabilities {
    let desktop_env = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "Wayland".to_string());
    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "wayland".to_string());
    Capabilities {
        desktop: format!("{desktop_env} ({session})"),
        detects_takeover: true,
        global_escape: true,
        hides_own_windows: false,
        excludes_apps: desktop_env.eq_ignore_ascii_case("sway") || desktop_env.eq_ignore_ascii_case("hyprland"),
        overlays: layer_shell_supported,
    }
}

fn receiver_to_stream(rx: Option<mpsc::UnboundedReceiver<Event>>) -> EventStream {
    match rx {
        Some(rx) => Box::pin(stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|ev| (ev, rx)) })),
        None => Box::pin(stream::empty()),
    }
}

fn build_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_time()
        .thread_name("freesky-backend")
        .build()
        .expect("tokio runtime for backend")
}

/// Scripted fake core used by `freesky --demo` and desktop integration tests.
pub struct DemoBackend {
    cmd_tx: mpsc::UnboundedSender<Command>,
    events_rx: Mutex<Option<mpsc::UnboundedReceiver<Event>>>,
    runtime: Option<tokio::runtime::Runtime>,
}

impl Drop for DemoBackend {
    fn drop(&mut self) {
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_background();
        }
    }
}

impl DemoBackend {
    pub fn new(layer_shell_supported: bool) -> Self {
        let runtime = build_runtime();
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<Command>();
        let (ev_tx, ev_rx) = mpsc::unbounded_channel::<Event>();

        let mut config = Config::default();
        config.general.onboarded = true;
        config.providers =
            ["anthropic", "openai", "ollama"].into_iter().filter_map(preset_by_id).map(preset_to_provider).collect();
        config.agent = ModelRef { provider: "anthropic".into(), model: "claude-sonnet-5-6".into(), coordinates: None };

        let caps = detect_capabilities(layer_shell_supported);
        let _ = ev_tx.send(Event::Capabilities { capabilities: caps });
        let _ = ev_tx.send(Event::ConfigChanged { config: Box::new(config.clone()) });
        let _ = ev_tx.send(Event::KeyStatus { provider: "anthropic".into(), present: true });
        let _ = ev_tx.send(Event::KeyStatus { provider: "openai".into(), present: false });
        for perm in
            [Permission::ScreenCapture, Permission::InputControl, Permission::Microphone, Permission::Accessibility]
        {
            let _ = ev_tx.send(Event::Permission { permission: perm, status: PermissionStatus::Granted });
        }
        let _ = ev_tx.send(Event::State { state: SessionState::Idle });

        runtime.spawn(async move {
            let mut state = DemoState::new(config, ev_tx);
            while let Some(cmd) = cmd_rx.recv().await {
                state.handle(cmd);
            }
        });

        Self { cmd_tx, events_rx: Mutex::new(Some(ev_rx)), runtime: Some(runtime) }
    }
}

impl Backend for DemoBackend {
    fn send(&self, command: Command) {
        let _ = self.cmd_tx.send(command);
    }

    fn events(&self) -> EventStream {
        receiver_to_stream(self.events_rx.lock().expect("events lock").take())
    }
}

struct DemoState {
    config: Config,
    keys: BTreeMap<String, bool>,
    ev_tx: mpsc::UnboundedSender<Event>,
    next_id: u64,
    active_task: Option<JoinHandle<()>>,
    mic_task: Option<JoinHandle<()>>,
    pending_confirm: Option<PendingDemoConfirm>,
    overlays: Arc<Mutex<Vec<OverlayItem>>>,
    own_windows: Vec<Rect>,
    capturing_screen: bool,
    capturing_mic: bool,
}

struct PendingDemoConfirm {
    id: u64,
    action_id: u64,
}

impl DemoState {
    fn new(config: Config, ev_tx: mpsc::UnboundedSender<Event>) -> Self {
        let mut keys = BTreeMap::new();
        keys.insert("anthropic".into(), true);
        Self {
            config,
            keys,
            ev_tx,
            next_id: 1,
            active_task: None,
            mic_task: None,
            pending_confirm: None,
            overlays: Arc::new(Mutex::new(Vec::new())),
            own_windows: Vec::new(),
            capturing_screen: false,
            capturing_mic: false,
        }
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn emit(&self, event: Event) {
        let _ = self.ev_tx.send(event);
    }

    fn cancel_running(&mut self) {
        if let Some(handle) = self.active_task.take() {
            handle.abort();
        }
        if let Some(confirm) = self.pending_confirm.take() {
            self.emit(Event::ConfirmationClosed { id: confirm.id });
            self.emit(Event::ActionFinished { id: confirm.action_id, outcome: ActionOutcome::Cancelled });
        }
        self.overlays.lock().expect("overlays lock").clear();
        self.emit(Event::Overlays { items: Vec::new() });
    }

    fn stop_mic(&mut self) {
        if let Some(handle) = self.mic_task.take() {
            handle.abort();
        }
        self.capturing_mic = false;
    }

    fn emit_capturing(&self) {
        self.emit(Event::Capturing { screen: self.capturing_screen, microphone: self.capturing_mic });
    }

    fn handle(&mut self, cmd: Command) {
        match cmd {
            Command::Activate => {
                if self.config.voice.listen_on_open {
                    self.handle(Command::SetMicrophone { on: true });
                }
            }
            Command::Deactivate => {
                self.cancel_running();
                self.stop_mic();
                self.capturing_screen = false;
                self.emit_capturing();
                self.emit(Event::State { state: SessionState::Idle });
            }
            Command::Instruct { text } => {
                self.cancel_running();
                let user_msg_id = self.alloc_id();
                self.emit(Event::Message { id: user_msg_id, speaker: Speaker::User, text: text.clone(), done: true });

                self.capturing_screen = true;
                self.emit_capturing();
                self.emit(Event::State { state: SessionState::Executing });

                let lower = text.to_ascii_lowercase();
                if lower.contains("delete")
                    || lower.contains("clean")
                    || lower.contains("remove")
                    || lower.contains("confirm")
                {
                    self.run_confirm_script(Risk::Delete, strings::DEMO_CONFIRM_DELETE_MSG);
                } else if lower.contains("send") || lower.contains("email") || lower.contains("post") {
                    self.run_confirm_script(Risk::Communicate, strings::DEMO_CONFIRM_SEND_MSG);
                } else if lower.contains("takeover") || lower.contains("pause") {
                    self.run_takeover_script();
                } else {
                    self.run_standard_script(text);
                }
            }
            Command::Stop => {
                self.cancel_running();
                self.stop_mic();
                self.capturing_screen = false;
                self.emit_capturing();
                self.emit(Event::State { state: SessionState::Idle });
            }
            Command::Pause => {
                if let Some(handle) = self.active_task.take() {
                    handle.abort();
                }
                self.emit(Event::State { state: SessionState::HumanControl });
            }
            Command::Resume => {
                self.capturing_screen = true;
                self.emit_capturing();
                self.emit(Event::State { state: SessionState::Executing });
                let msg_id = self.alloc_id();
                let tx = self.ev_tx.clone();
                let overlays = self.overlays.clone();
                self.active_task = Some(tokio::spawn(async move {
                    let _ = tx.send(Event::Message {
                        id: msg_id,
                        speaker: Speaker::Agent,
                        text: "Resumed from where you left off.".into(),
                        done: true,
                    });
                    tokio::time::sleep(Duration::from_millis(1200)).await;
                    overlays.lock().expect("overlays lock").clear();
                    let _ = tx.send(Event::Overlays { items: Vec::new() });
                    let _ = tx.send(Event::TaskFinished {
                        summary: "Finished after resume.".into(),
                        usage: Usage::default(),
                    });
                    let _ = tx.send(Event::Capturing { screen: false, microphone: false });
                    let _ = tx.send(Event::State { state: SessionState::Idle });
                }));
            }
            Command::Answer { id, approve } => {
                if let Some(confirm) = self.pending_confirm.take()
                    && confirm.id == id
                {
                    self.emit(Event::ConfirmationClosed { id });
                    let msg_id = self.alloc_id();
                    if approve {
                        self.emit(Event::State { state: SessionState::Executing });
                        self.emit(Event::ActionFinished { id: confirm.action_id, outcome: ActionOutcome::Done });
                        self.emit(Event::Message {
                            id: msg_id,
                            speaker: Speaker::Agent,
                            text: "Approved once. Completed the requested action.".into(),
                            done: true,
                        });
                    } else {
                        self.emit(Event::ActionFinished {
                            id: confirm.action_id,
                            outcome: ActionOutcome::Refused { message: "Declined by you".into() },
                        });
                        self.emit(Event::Message {
                            id: msg_id,
                            speaker: Speaker::Agent,
                            text: "Action cancelled as requested.".into(),
                            done: true,
                        });
                    }
                    self.overlays.lock().expect("overlays lock").clear();
                    self.emit(Event::Overlays { items: Vec::new() });
                    self.capturing_screen = false;
                    self.emit_capturing();
                    self.emit(Event::State { state: SessionState::Idle });
                }
            }
            Command::SetMicrophone { on } => {
                if on {
                    self.stop_mic();
                    self.capturing_mic = true;
                    self.emit_capturing();
                    if self.active_task.is_none() && self.pending_confirm.is_none() {
                        self.emit(Event::State { state: SessionState::Listening });
                    }
                    let tx = self.ev_tx.clone();
                    self.mic_task = Some(tokio::spawn(async move {
                        let levels = [0.18_f32, 0.35, 0.62, 0.44, 0.78, 0.51, 0.25, 0.40];
                        let mut idx = 0usize;
                        loop {
                            let _ = tx.send(Event::MicrophoneLevel { level: levels[idx % levels.len()] });
                            idx = idx.wrapping_add(1);
                            tokio::time::sleep(Duration::from_millis(140)).await;
                        }
                    }));
                } else {
                    self.stop_mic();
                    self.emit_capturing();
                    if self.active_task.is_none() && self.pending_confirm.is_none() {
                        self.emit(Event::State { state: SessionState::Idle });
                    }
                }
            }
            Command::SetConfig { config } => {
                self.config = *config;
                self.emit(Event::ConfigChanged { config: Box::new(self.config.clone()) });
            }
            Command::SetKey { provider, key } => {
                let present = key.as_ref().is_some_and(|k| !k.trim().is_empty());
                self.keys.insert(provider.clone(), present);
                self.emit(Event::KeyStatus { provider, present });
            }
            Command::TestProvider { provider, model } => {
                let tx = self.ev_tx.clone();
                let provider_cfg = self.config.providers.iter().find(|p| p.id == provider).cloned();
                let has_key = self.keys.get(&provider).copied().unwrap_or(false);
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(180)).await;
                    let error = match provider_cfg {
                        None => Some("Provider is not configured.".into()),
                        Some(p) if p.base_url.trim().is_empty() => Some("Enter a base URL for this provider.".into()),
                        Some(p) if !p.keyless && p.key_env.is_none() && !has_key => {
                            Some("Save an API key before testing this provider.".into())
                        }
                        Some(_) if model.trim().is_empty() => Some("Enter a model name to test.".into()),
                        Some(_) => None,
                    };
                    let _ = tx.send(Event::ProviderTested { provider, model, error, latency_ms: 182 });
                });
            }
            Command::SetOwnWindows { rects } => {
                self.own_windows = rects;
            }
            Command::DismissOverlay { id } => {
                let mut guard = self.overlays.lock().expect("overlays lock");
                guard.retain(|item| item.id != id);
                let remaining = guard.clone();
                drop(guard);
                self.emit(Event::Overlays { items: remaining });
            }
            Command::RequestPermission { permission } => {
                self.emit(Event::Permission { permission, status: PermissionStatus::Granted });
            }
            Command::ResetMemory => {}
        }
    }

    fn run_standard_script(&mut self, task_text: String) {
        let msg_id = self.alloc_id();
        let act1_id = self.alloc_id();
        let act2_id = self.alloc_id();
        let ov1_id = self.alloc_id();
        let ov2_id = self.alloc_id();
        let ov3_id = self.alloc_id();
        let tx = self.ev_tx.clone();
        let overlays_store = self.overlays.clone();

        self.active_task = Some(tokio::spawn(async move {
            let _ = tx.send(Event::ActionStarted {
                id: act1_id,
                action: Action::OpenApp { name: "Files".into() },
                summary: strings::DEMO_ACTION_OPEN_FILES.into(),
            });
            let _ = tx.send(Event::Message {
                id: msg_id,
                speaker: Speaker::Agent,
                text: format!("Looking at the screen for \"{task_text}\"."),
                done: false,
            });

            let items = vec![
                OverlayItem {
                    id: ov1_id,
                    shape: OverlayShape::Highlight {
                        bounds: Rect::new(90.0, 120.0, 340.0, 210.0),
                        label: Some(strings::DEMO_HIGHLIGHT_LABEL.into()),
                    },
                },
                OverlayItem {
                    id: ov2_id,
                    shape: OverlayShape::Arrow {
                        from: Point::new(560.0, 320.0),
                        to: Point::new(355.0, 255.0),
                        label: Some(strings::DEMO_ARROW_LABEL.into()),
                    },
                },
                OverlayItem {
                    id: ov3_id,
                    shape: OverlayShape::Note { at: Point::new(96.0, 370.0), text: strings::DEMO_NOTE_TEXT.into() },
                },
            ];
            *overlays_store.lock().expect("overlays lock") = items.clone();
            let _ = tx.send(Event::Overlays { items });
            let _ = tx.send(Event::AgentCursor { at: Point::new(225.0, 215.0) });

            tokio::time::sleep(Duration::from_millis(2200)).await;
            let _ = tx.send(Event::ActionFinished { id: act1_id, outcome: ActionOutcome::Done });
            let _ = tx.send(Event::ActionStarted {
                id: act2_id,
                action: Action::Click {
                    at: Point::new(420.0, 290.0),
                    button: Default::default(),
                    count: 1,
                    modifiers: vec![],
                },
                summary: strings::DEMO_ACTION_SELECT_REPORT.into(),
            });
            let _ = tx.send(Event::AgentCursor { at: Point::new(420.0, 290.0) });
            let _ = tx.send(Event::Message {
                id: msg_id,
                speaker: Speaker::Agent,
                text: "Opened Files and highlighted the target folder. Click Stop at any time to take over.".into(),
                done: true,
            });

            tokio::time::sleep(Duration::from_millis(6000)).await;
            let _ = tx.send(Event::ActionFinished { id: act2_id, outcome: ActionOutcome::Done });
            overlays_store.lock().expect("overlays lock").clear();
            let _ = tx.send(Event::Overlays { items: Vec::new() });
            let _ = tx.send(Event::TaskFinished {
                summary: "Demo task finished.".into(),
                usage: Usage { input_tokens: 1420, cached_input_tokens: 600, output_tokens: 94 },
            });
            let _ = tx.send(Event::Capturing { screen: false, microphone: false });
            let _ = tx.send(Event::State { state: SessionState::Idle });
        }));
    }

    fn run_confirm_script(&mut self, risk: Risk, message: &'static str) {
        let msg_id = self.alloc_id();
        let action_id = self.alloc_id();
        let confirm_id = self.alloc_id();
        let ov_id = self.alloc_id();
        let tx = self.ev_tx.clone();
        let overlays_store = self.overlays.clone();

        self.pending_confirm = Some(PendingDemoConfirm { id: confirm_id, action_id });

        self.active_task = Some(tokio::spawn(async move {
            let _ = tx.send(Event::ActionStarted {
                id: action_id,
                action: Action::Keypress { keys: vec!["delete".into()] },
                summary: strings::DEMO_ACTION_PREPARE_DELETE.into(),
            });
            let _ = tx.send(Event::Message {
                id: msg_id,
                speaker: Speaker::Agent,
                text: "This step needs your approval before continuing.".into(),
                done: true,
            });
            let items = vec![OverlayItem {
                id: ov_id,
                shape: OverlayShape::Highlight {
                    bounds: Rect::new(110.0, 140.0, 300.0, 170.0),
                    label: Some("Selected items".into()),
                },
            }];
            *overlays_store.lock().expect("overlays lock") = items.clone();
            let _ = tx.send(Event::Overlays { items });
            let _ = tx.send(Event::AgentCursor { at: Point::new(260.0, 220.0) });

            tokio::time::sleep(Duration::from_millis(120)).await;
            let _ = tx.send(Event::ConfirmationNeeded { id: confirm_id, message: message.into(), risk });
        }));
    }

    fn run_takeover_script(&mut self) {
        let msg_id = self.alloc_id();
        let action_id = self.alloc_id();
        let tx = self.ev_tx.clone();
        let resume_secs = self.config.control.resume_after_secs;

        self.active_task = Some(tokio::spawn(async move {
            let _ = tx.send(Event::ActionStarted {
                id: action_id,
                action: Action::Wait { ms: 3000 },
                summary: strings::DEMO_ACTION_WAIT_TAKEOVER.into(),
            });
            let _ = tx.send(Event::Message {
                id: msg_id,
                speaker: Speaker::Agent,
                text: "Paused because you moved the pointer or pressed a key.".into(),
                done: true,
            });
            let _ = tx.send(Event::State { state: SessionState::HumanControl });

            if let Some(secs) = resume_secs {
                tokio::time::sleep(Duration::from_secs(u64::from(secs))).await;
                let _ = tx.send(Event::State { state: SessionState::Executing });
                tokio::time::sleep(Duration::from_millis(900)).await;
                let _ = tx.send(Event::ActionFinished { id: action_id, outcome: ActionOutcome::Done });
                let _ = tx.send(Event::Capturing { screen: false, microphone: false });
                let _ = tx.send(Event::State { state: SessionState::Idle });
            }
        }));
    }
}

/// Non-demo placeholder backend until the integrator connects `freesky-core`.
///
/// Persists non-secret settings to `$XDG_CONFIG_HOME/freesky/config.toml` and
/// explains how to preview the UI with `--demo` when asked to run a task.
struct StubBackend {
    cmd_tx: mpsc::UnboundedSender<Command>,
    events_rx: Mutex<Option<mpsc::UnboundedReceiver<Event>>>,
    runtime: Option<tokio::runtime::Runtime>,
}

impl Drop for StubBackend {
    fn drop(&mut self) {
        if let Some(rt) = self.runtime.take() {
            rt.shutdown_background();
        }
    }
}

impl StubBackend {
    fn new(layer_shell_supported: bool) -> Self {
        let runtime = build_runtime();
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<Command>();
        let (ev_tx, ev_rx) = mpsc::unbounded_channel::<Event>();

        let config = load_config_file().unwrap_or_default();
        let _ = ev_tx.send(Event::Capabilities { capabilities: detect_capabilities(layer_shell_supported) });
        let _ = ev_tx.send(Event::ConfigChanged { config: Box::new(config.clone()) });
        for perm in
            [Permission::ScreenCapture, Permission::InputControl, Permission::Microphone, Permission::Accessibility]
        {
            let _ = ev_tx.send(Event::Permission { permission: perm, status: PermissionStatus::NotDetermined });
        }
        let _ = ev_tx.send(Event::State { state: SessionState::Idle });

        runtime.spawn(async move {
            while let Some(cmd) = cmd_rx.recv().await {
                match cmd {
                    Command::SetConfig { config } => {
                        let _ = save_config_file(&config);
                        let _ = ev_tx.send(Event::ConfigChanged { config });
                    }
                    Command::SetKey { provider, key } => {
                        let present = key.as_ref().is_some_and(|k| !k.trim().is_empty());
                        let _ = ev_tx.send(Event::KeyStatus { provider, present });
                    }
                    Command::Instruct { .. } | Command::TestProvider { .. } => {
                        let _ = ev_tx.send(Event::Problem {
                            message: strings::STUB_CORE_UNAVAILABLE.into(),
                            hint: Some(strings::STUB_CORE_HINT.into()),
                        });
                    }
                    Command::Stop | Command::Deactivate => {
                        let _ = ev_tx.send(Event::Capturing { screen: false, microphone: false });
                        let _ = ev_tx.send(Event::State { state: SessionState::Idle });
                    }
                    _ => {}
                }
            }
        });

        Self { cmd_tx, events_rx: Mutex::new(Some(ev_rx)), runtime: Some(runtime) }
    }
}

impl Backend for StubBackend {
    fn send(&self, command: Command) {
        let _ = self.cmd_tx.send(command);
    }

    fn events(&self) -> EventStream {
        receiver_to_stream(self.events_rx.lock().expect("events lock").take())
    }
}

fn config_file_path() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.trim().is_empty()
    {
        return Some(PathBuf::from(xdg).join("freesky").join("config.toml"));
    }
    std::env::var("HOME").ok().map(|home| PathBuf::from(home).join(".config").join("freesky").join("config.toml"))
}

fn load_config_file() -> Option<Config> {
    let path = config_file_path()?;
    let contents = std::fs::read_to_string(path).ok()?;
    toml::from_str(&contents).ok()
}

fn save_config_file(config: &Config) -> std::io::Result<()> {
    let Some(path) = config_file_path() else {
        return Ok(());
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = toml::to_string_pretty(config).map_err(std::io::Error::other)?;
    std::fs::write(path, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;

    #[tokio::test]
    async fn demo_backend_runs_instruction_and_stops_cleanly() {
        let backend = DemoBackend::new(true);
        let mut events = backend.events();

        // Drain initial bootstrap events until Idle.
        let mut saw_config = false;
        while let Some(ev) = tokio::time::timeout(Duration::from_secs(2), events.next()).await.unwrap() {
            if matches!(ev, Event::ConfigChanged { .. }) {
                saw_config = true;
            }
            if matches!(ev, Event::State { state: SessionState::Idle }) {
                break;
            }
        }
        assert!(saw_config);

        backend.send(Command::Instruct { text: "Open Files".into() });
        let mut saw_executing = false;
        let mut saw_overlays = false;
        while let Some(ev) = tokio::time::timeout(Duration::from_secs(2), events.next()).await.unwrap() {
            match ev {
                Event::State { state: SessionState::Executing } => saw_executing = true,
                Event::Overlays { items } if !items.is_empty() => {
                    saw_overlays = true;
                    break;
                }
                _ => {}
            }
        }
        assert!(saw_executing && saw_overlays);

        backend.send(Command::Stop);
        let mut returned_idle = false;
        while let Some(ev) = tokio::time::timeout(Duration::from_secs(2), events.next()).await.unwrap() {
            if matches!(ev, Event::State { state: SessionState::Idle }) {
                returned_idle = true;
                break;
            }
        }
        assert!(returned_idle);
    }

    #[tokio::test]
    async fn demo_backend_confirmation_and_answer() {
        let backend = DemoBackend::new(true);
        let mut events = backend.events();
        while let Some(ev) = tokio::time::timeout(Duration::from_secs(2), events.next()).await.unwrap() {
            if matches!(ev, Event::State { state: SessionState::Idle }) {
                break;
            }
        }

        backend.send(Command::Instruct { text: "Delete old screenshots".into() });
        let mut confirm_id = None;
        while let Some(ev) = tokio::time::timeout(Duration::from_secs(2), events.next()).await.unwrap() {
            if let Event::ConfirmationNeeded { id, risk, .. } = ev {
                assert_eq!(risk, Risk::Delete);
                confirm_id = Some(id);
                break;
            }
        }
        let id = confirm_id.expect("confirmation event");
        backend.send(Command::Answer { id, approve: false });

        let mut closed = false;
        while let Some(ev) = tokio::time::timeout(Duration::from_secs(2), events.next()).await.unwrap() {
            if matches!(ev, Event::ConfirmationClosed { id: cid } if cid == id) {
                closed = true;
            }
            if closed && matches!(ev, Event::State { state: SessionState::Idle }) {
                break;
            }
        }
        assert!(closed);
    }

    #[tokio::test]
    async fn demo_backend_tests_provider_and_dismisses_overlay() {
        let backend = DemoBackend::new(true);
        let mut events = backend.events();
        while let Some(ev) = tokio::time::timeout(Duration::from_secs(2), events.next()).await.unwrap() {
            if matches!(ev, Event::State { state: SessionState::Idle }) {
                break;
            }
        }

        // Provider with key succeeds; provider without key reports an actionable error.
        backend.send(Command::TestProvider { provider: "anthropic".into(), model: "claude-sonnet-5-6".into() });
        let mut ok_tested = false;
        while let Some(ev) = tokio::time::timeout(Duration::from_secs(2), events.next()).await.unwrap() {
            if let Event::ProviderTested { provider, error, latency_ms, .. } = ev {
                assert_eq!(provider, "anthropic");
                assert!(error.is_none());
                assert!(latency_ms > 0);
                ok_tested = true;
                break;
            }
        }
        assert!(ok_tested);

        backend.send(Command::TestProvider { provider: "openai".into(), model: "gpt-6.1-terra".into() });
        let mut err_tested = false;
        while let Some(ev) = tokio::time::timeout(Duration::from_secs(2), events.next()).await.unwrap() {
            if let Event::ProviderTested { provider, error, .. } = ev {
                assert_eq!(provider, "openai");
                assert!(error.is_some());
                err_tested = true;
                break;
            }
        }
        assert!(err_tested);

        // DismissOverlay removes only the targeted overlay item.
        backend.send(Command::Instruct { text: "Open Files".into() });
        let mut first_id = None;
        let mut count = 0;
        while let Some(ev) = tokio::time::timeout(Duration::from_secs(2), events.next()).await.unwrap() {
            if let Event::Overlays { items } = ev
                && items.len() >= 2
            {
                first_id = Some(items[0].id);
                count = items.len();
                break;
            }
        }
        let target = first_id.expect("overlay id");
        backend.send(Command::DismissOverlay { id: target });
        let mut dismissed = false;
        while let Some(ev) = tokio::time::timeout(Duration::from_secs(2), events.next()).await.unwrap() {
            if let Event::Overlays { items } = ev
                && items.len() == count - 1
                && items.iter().all(|i| i.id != target)
            {
                dismissed = true;
                break;
            }
        }
        assert!(dismissed);
        backend.send(Command::Stop);
    }
}
