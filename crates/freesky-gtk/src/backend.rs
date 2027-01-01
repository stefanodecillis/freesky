//! What the windows need from the core, and the scripted stand-in behind `--demo`.
//! The real one is in [`crate::core`].

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};

use freesky_api::{
    Action, Command, Config, Event, Point, Rect, Risk, SessionState,
    config::{ApiStyle, ModelRef, Provider},
    model::{ModelInfo, Purpose, Usage},
    platform::{Capabilities, Permission, PermissionStatus},
    protocol::{ActionOutcome, ConnectStep, Connection, Hearing, MemoryEntry, OverlayItem, OverlayShape, Speaker},
    speech::{OnDevice, SetupFault},
    telemetry::{ActionKind, Diagnostics, Fault, Incident, IncidentKind, Minute, Part, ProcessUse, Timed, Timing, Who},
};
use freesky_update::Status;
use futures_util::stream::{self, BoxStream};
use tokio::{sync::mpsc, task::JoinHandle};

use crate::{ai, strings};

pub type EventStream = BoxStream<'static, Event>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// Open the panel, or hide it.
    Toggle,
    /// Turn the microphone off, or on again.
    Mute,
}

/// Minimal contract the GTK shell needs from the core.
pub trait Backend: Send + Sync {
    fn send(&self, command: Command);
    /// FreeSky is about to end. Returns once nothing is left that would outlive it.
    fn close(&self) {}
    fn events(&self) -> EventStream;
    /// Presses of the global shortcuts that are for the panel. Stopping does not wait for it.
    fn presses(&self) -> BoxStream<'static, Press> {
        Box::pin(stream::empty())
    }
}

pub fn create_backend(demo: bool, layer_shell_supported: bool) -> Box<dyn Backend> {
    if demo { Box::new(DemoBackend::new(layer_shell_supported)) } else { Box::new(crate::core::CoreBackend::new()) }
}

fn finished(answer: &str) -> Event {
    Event::TaskFinished {
        summary: "Looked it up.".into(),
        note: None,
        answer: Some(answer.into()),
        usage: Usage::default(),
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
        own_keyboard: false,
        inside_apps: true,
        notices_clicks: false,
    }
}

pub(crate) fn receiver_to_stream(rx: Option<mpsc::UnboundedReceiver<Event>>) -> EventStream {
    match rx {
        Some(rx) => Box::pin(stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|ev| (ev, rx)) })),
        None => Box::pin(stream::empty()),
    }
}

pub(crate) fn build_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("freesky")
        .build()
        .expect("tokio runtime for backend")
}

/// Scripted fake core used by `freesky --demo` and desktop integration tests.
pub struct DemoBackend {
    cmd_tx: mpsc::UnboundedSender<Command>,
    events_rx: Mutex<Option<mpsc::UnboundedReceiver<Event>>>,
    runtime: Option<tokio::runtime::Runtime>,
}

/// `FREESKY_DEMO_UPDATE` says how far the next version is: "own", "downloading", "ready" or "failed".
pub fn demo_updates() -> Status {
    let version = "0.2.0".to_string();
    match std::env::var("FREESKY_DEMO_UPDATE").as_deref() {
        Ok("own") => Status::NotOurs,
        Ok("downloading") => Status::Downloading { version, done: 12_000_000, bytes: 31_000_000, waiting: false },
        Ok("ready") => Status::Ready { version, notes: "https://example.org/".into() },
        Ok("failed") => Status::Failed { why: freesky_update::Fault::DoesNotStart { version } },
        _ => Status::UpToDate { checked: Some(SystemTime::now() - Duration::from_secs(2 * 3600)) },
    }
}

/// An hour with a task in it, and ten minutes in which something ran on.
fn demo_diagnostics() -> Diagnostics {
    let wave = |minute: usize| (minute as f32 * 1.7).sin().abs();
    let minutes = (0..60).map(|minute| {
        let (own, server) = match minute {
            14..22 => (0.24 + 0.08 * wave(minute), 0.30 + 0.12 * wave(minute)),
            22..33 => (0.51 + 0.02 * wave(minute), 0.74 + 0.05 * wave(minute)),
            _ => (0.002, 0.06 + 0.04 * wave(minute)),
        };
        Minute { freesky: Some(own), window_server: Some(server) }
    });
    let process = |who, now, average, peak, megabytes: u64| ProcessUse {
        who,
        now: Some(now),
        average: Some(average),
        peak: Some(peak),
        memory: megabytes << 20,
    };
    let timing = |what, count, failed, average_ms, longest_ms| Timing { what, count, failed, average_ms, longest_ms };
    Diagnostics {
        processes: vec![
            process(Who::FreeSky, 0.002, 0.13, 0.53, 186),
            process(Who::WindowServer, 0.08, 0.22, 0.79, 143),
            process(Who::AudioServer, 0.0, 0.004, 0.03, 21),
            process(Who::ScreenCapture, 0.0, 0.01, 0.09, 34),
        ],
        minutes: minutes.collect(),
        timings: vec![
            timing(Timed::Task, 4, 0, 74_300, 181_000),
            timing(Timed::Look, 61, 0, 420, 2_150),
            timing(Timed::Model, 63, 2, 1_940, 9_400),
            timing(Timed::Action, 88, 1, 310, 1_720),
            timing(Timed::MicrophoneStart, 3, 0, 240, 310),
            timing(Timed::Transcription, 5, 0, 860, 1_300),
        ],
        incidents: vec![
            Incident {
                kind: IncidentKind::BusyWhileIdle,
                held: None,
                part: None,
                fault: None,
                last_action: Some(ActionKind::Drag),
                count: 1,
                minutes_ago: 36,
            },
            Incident {
                kind: IncidentKind::Fault,
                held: None,
                part: Some(Part::Agent),
                fault: Some(Fault::Network),
                last_action: None,
                count: 2,
                minutes_ago: 41,
            },
        ],
    }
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
            ["anthropic", "openai", "ollama"].into_iter().filter_map(freesky_providers::service).collect();
        config.agent = ModelRef { provider: "anthropic".into(), model: "claude-sonnet-5-6".into(), coordinates: None };

        config.memory.enabled = true;
        // Somebody who has nothing but a ChatGPT plan. It cannot listen, so this is about the download.
        let only_a_plan = std::env::var_os("FREESKY_DEMO_DOWNLOAD").is_some();
        if only_a_plan {
            config.providers = freesky_providers::service(freesky_providers::CHATGPT).into_iter().collect();
            let model = freesky_providers::best_for(&DemoState::offers(freesky_providers::CHATGPT), Purpose::Tasks)
                .map(|model| model.id.clone());
            ai::choose(&mut config, Purpose::Tasks, model.map(|model| (freesky_providers::CHATGPT.into(), model)));
            config.general.onboarded = std::env::var_os("FREESKY_DEMO_FIRST").is_none();
        }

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
        let _ = ev_tx.send(Event::Memory { entries: demo_memory(), refused: None });
        let _ = ev_tx.send(Event::OnDevice { setup: OnDevice::Absent { bytes: DEMO_DOWNLOAD } });

        runtime.spawn(async move {
            let (done, mut connected) = mpsc::unbounded_channel();
            let mut state = DemoState::new(config, ev_tx, done);
            loop {
                tokio::select! {
                    command = cmd_rx.recv() => match command {
                        Some(command) => state.handle(command),
                        None => return,
                    },
                    Some(provider) = connected.recv() => state.connected(provider),
                }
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

fn demo_memory() -> Vec<MemoryEntry> {
    let entries = [
        (1, "Uses the browser profile Work for everything about clients", true),
        (2, "Name for forms: Ada Lovelace", false),
        (3, "Wants dates written as 28/12/2026", true),
    ];
    entries.map(|(id, text, learned)| MemoryEntry { id, text: text.into(), learned }).into()
}

struct DemoState {
    config: Config,
    memory: Vec<MemoryEntry>,
    keys: BTreeMap<String, bool>,
    ev_tx: mpsc::UnboundedSender<Event>,
    next_id: u64,
    active_task: Option<JoinHandle<()>>,
    mic_task: Option<JoinHandle<()>>,
    pending_confirm: Option<PendingDemoConfirm>,
    connecting: Option<JoinHandle<()>>,
    on_device: Arc<Mutex<OnDevice>>,
    download: Option<JoinHandle<()>>,
    /// Takes what [`Self::connect`] has connected.
    done: mpsc::UnboundedSender<Provider>,
    overlays: Arc<Mutex<Vec<OverlayItem>>>,
    own_windows: Vec<Rect>,
    capturing_screen: bool,
    capturing_mic: bool,
}

const DEMO_DOWNLOAD: u64 = 279_170_720;

struct PendingDemoConfirm {
    id: u64,
    action_id: u64,
}

impl DemoState {
    fn new(config: Config, ev_tx: mpsc::UnboundedSender<Event>, done: mpsc::UnboundedSender<Provider>) -> Self {
        let mut keys = BTreeMap::new();
        keys.insert("anthropic".into(), true);
        keys.insert(freesky_providers::CHATGPT.into(), true);
        Self {
            config,
            memory: demo_memory(),
            keys,
            ev_tx,
            next_id: 1,
            active_task: None,
            mic_task: None,
            pending_confirm: None,
            connecting: None,
            on_device: Arc::new(Mutex::new(OnDevice::Absent { bytes: DEMO_DOWNLOAD })),
            download: None,
            done,
            overlays: Arc::new(Mutex::new(Vec::new())),
            own_windows: Vec::new(),
            capturing_screen: false,
            capturing_mic: false,
        }
    }

    /// Everything works in the demo, except with a key called "wrong" or at an address called
    /// "nowhere". What an unknown server offers is made up.
    fn connect(&mut self, to: Connection) {
        self.cancel_connect();
        let (provider, key) = match to {
            Connection::Service { service, key } => (freesky_providers::service(&service), key),
            Connection::Server { address, key } => {
                let server = Provider {
                    id: "my-server".into(),
                    style: ApiStyle::Auto,
                    base_url: format!("https://{}/v1", address.trim()),
                    key_env: None,
                    keyless: key.is_none(),
                    account: None,
                };
                (Some(server), key)
            }
        };
        let Some(provider) = provider else { return };
        let (events, done) = (self.ev_tx.clone(), self.done.clone());
        self.connecting = Some(tokio::spawn(async move {
            let step = |step| drop(events.send(Event::Connecting { step }));
            if key.is_none() && !provider.keyless {
                step(ConnectStep::Browser { url: "https://example.org/".into() });
                tokio::time::sleep(Duration::from_secs(4)).await;
            }
            step(ConnectStep::Checking);
            tokio::time::sleep(Duration::from_millis(900)).await;
            let failed =
                |message: &str, hint: &str| ConnectStep::Failed { message: message.into(), hint: Some(hint.into()) };
            if provider.base_url.contains("nowhere") {
                step(failed(strings::DEMO_NOBODY_THERE, strings::DEMO_NOBODY_THERE_HINT));
            } else if key.as_deref() == Some("wrong") {
                step(failed(strings::DEMO_WRONG_KEY, strings::DEMO_WRONG_KEY_HINT));
            } else {
                let _ = done.send(provider);
            }
        }));
    }

    /// Nothing is downloaded. `FREESKY_DEMO_DOWNLOAD` says how it goes: "stays" stops in the middle, "breaks" loses
    /// the connection there, "full" finds no room on the disk the first time. Otherwise it takes four seconds.
    fn download(&mut self) {
        let (events, state) = (self.ev_tx.clone(), self.on_device.clone());
        let mut how = std::env::var("FREESKY_DEMO_DOWNLOAD").unwrap_or_default();
        if matches!(*state.lock().expect("on-device lock"), OnDevice::Failed { .. }) {
            how.clear();
        }
        let bytes = DEMO_DOWNLOAD;
        self.download = Some(tokio::spawn(async move {
            let is = |setup| {
                *state.lock().expect("on-device lock") = setup;
                let _ = events.send(Event::OnDevice { setup });
            };
            if how == "full" {
                return is(OnDevice::Failed { why: SetupFault::NoRoom, needed: 379_000_000, bytes });
            }
            for part in 0..20 {
                let halfway = part == 8 && ["stays", "breaks"].contains(&how.as_str());
                is(OnDevice::Downloading { done: bytes / 20 * part, bytes, waiting: halfway && how == "breaks" });
                if halfway {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            is(OnDevice::Ready { bytes });
        }));
    }

    fn stop_download(&mut self, remove: bool) {
        self.download.take().inspect(JoinHandle::abort);
        let mut state = self.on_device.lock().expect("on-device lock");
        if remove || !state.is_ready() {
            *state = OnDevice::Absent { bytes: DEMO_DOWNLOAD };
            self.emit(Event::OnDevice { setup: *state });
        }
    }

    /// As the core does it.
    fn configure(&mut self, config: Config) {
        let before = ai::listens_here(&self.config);
        self.config = config;
        match (before, ai::listens_here(&self.config)) {
            (false, true) if !self.on_device.lock().expect("on-device lock").is_ready() => self.download(),
            (true, false) => self.stop_download(false),
            _ => {}
        }
        self.emit(Event::ConfigChanged { config: Box::new(self.config.clone()) });
    }

    /// `true` if an attempt was under way.
    fn cancel_connect(&mut self) -> bool {
        self.connecting.take().filter(|attempt| !attempt.is_finished()).inspect(JoinHandle::abort).is_some()
    }

    fn connected(&mut self, provider: Provider) {
        let id = provider.id.clone();
        self.keys.insert(id.clone(), true);
        match self.config.providers.iter_mut().find(|known| known.id == id) {
            Some(known) => *known = provider,
            None => self.config.providers.push(provider),
        }
        let models = Self::offers(&id);
        for purpose in [Purpose::Tasks, Purpose::Listening, Purpose::Voice] {
            if ai::chosen(&self.config, purpose).is_none()
                && let Some(best) = freesky_providers::best_for(&models, purpose)
            {
                ai::choose(&mut self.config, purpose, Some((id.clone(), best.id.clone())));
            }
        }
        self.emit(Event::ConfigChanged { config: Box::new(self.config.clone()) });
        self.emit(Event::KeyStatus { provider: id.clone(), present: true });
        self.emit(Event::Models { provider: id.clone(), models, error: None });
        self.emit(Event::Connecting { step: ConnectStep::Done { provider: id } });
    }

    fn disconnect(&mut self, id: &str) {
        self.config.providers.retain(|known| known.id != id);
        self.config.live.take_if(|model| model.provider == id);
        self.config.transcriber.take_if(|model| model.provider == id);
        if self.config.agent.provider == id {
            self.config.agent = ModelRef::default();
        }
        self.keys.remove(id);
        self.emit(Event::ConfigChanged { config: Box::new(self.config.clone()) });
    }

    fn offers(provider: &str) -> Vec<ModelInfo> {
        let known = freesky_providers::known_models;
        match known(provider) {
            // A plan has what OpenAI has, except for speech.
            _ if provider == freesky_providers::CHATGPT => {
                let mut models = known("openai");
                models.retain(|model| model.purposes.contains(&Purpose::Tasks));
                models
            }
            models if models.is_empty() => ["anthropic", "openai", "gemini"].into_iter().flat_map(known).collect(),
            models => models,
        }
    }

    fn list(&self, provider: String) {
        let found = self.config.providers.iter().find(|known| known.id == provider);
        let has_key = found.is_some_and(|known| known.keyless) || self.keys.get(&provider) == Some(&true);
        let (models, error) = match has_key {
            true => (Self::offers(&provider), None),
            false => (vec![], Some(strings::demo_no_key(if provider == "openai" { "OpenAI" } else { &provider }))),
        };
        self.emit(Event::Models { provider, models, error });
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
        if !self.capturing_mic {
            self.emit(Event::Hearing { hearing: Hearing::Nothing });
        }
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
                } else if lower.contains("week") {
                    self.run_answer_script(|| finished(strings::DEMO_ANSWER));
                } else if lower.contains("weather") {
                    self.run_answer_script(|| finished(strings::DEMO_FACT));
                } else if lower.contains("why") {
                    self.run_answer_script(|| finished(strings::DEMO_REASON));
                } else if lower.contains("plans") {
                    self.run_answer_script(|| finished(strings::DEMO_TABLE));
                } else if lower.contains("where is") {
                    let shape = OverlayShape::Highlight {
                        bounds: Rect::new(900.0, 600.0, 160.0, 40.0),
                        label: Some(strings::DEMO_WHERE_LABEL.into()),
                    };
                    let items = vec![OverlayItem { id: self.alloc_id(), shape }];
                    *self.overlays.lock().expect("overlays lock") = items.clone();
                    let _ = self.ev_tx.send(Event::Overlays { items });
                    self.run_answer_script(|| finished(strings::DEMO_WHERE));
                } else if lower.contains("command") {
                    self.run_answer_script(|| finished(strings::DEMO_CODE));
                } else if lower.contains("report") {
                    self.run_answer_script(|| Event::Question { text: strings::DEMO_QUESTION.into() });
                } else if lower.contains("tell ada") {
                    self.run_answer_script(|| Event::TaskFinished {
                        summary: strings::DEMO_SENT.into(),
                        note: None,
                        answer: None,
                        usage: Usage::default(),
                    });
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
                        note: None,
                        answer: None,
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
                // In the demo somebody listens unless this is about how nobody does.
                let is_about_that = std::env::var_os("FREESKY_DEMO_DOWNLOAD").is_some();
                let ready = self.on_device.lock().expect("on-device lock").is_ready();
                let nobody = if ai::listens_here(&self.config) { !ready } else { self.config.transcriber.is_none() };
                if on && nobody && (is_about_that || ai::listens_here(&self.config)) {
                    self.emit(Event::OnDeviceNeeded);
                } else if on {
                    self.stop_mic();
                    self.capturing_mic = true;
                    self.emit_capturing();
                    if self.active_task.is_none() && self.pending_confirm.is_none() {
                        self.emit(Event::State { state: SessionState::Listening });
                    }
                    let tx = self.ev_tx.clone();
                    self.mic_task = Some(tokio::spawn(async move {
                        let levels = [0.18_f32, 0.35, 0.28, 0.44, 0.24, 0.38, 0.21, 0.32];
                        // Somebody says something, is understood, and is silent for a while.
                        for (hearing, ticks) in
                            [(Hearing::Speech, 24), (Hearing::Understanding, 10), (Hearing::Nothing, 14)]
                                .into_iter()
                                .cycle()
                        {
                            let _ = tx.send(Event::Hearing { hearing });
                            for tick in 0..ticks {
                                let level = if hearing == Hearing::Speech { levels[tick % levels.len()] } else { 0.05 };
                                let _ = tx.send(Event::MicrophoneLevel { level });
                                tokio::time::sleep(Duration::from_millis(140)).await;
                            }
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
            Command::SetConfig { config } => self.configure(*config),
            Command::ListenOnDevice if ai::listens_here(&self.config) => self.download(),
            Command::ListenOnDevice => {
                self.configure(Config { transcriber: Some(ModelRef::on_device()), ..self.config.clone() });
            }
            Command::RemoveOnDevice => {
                if ai::listens_here(&self.config) {
                    self.configure(Config { transcriber: None, ..self.config.clone() });
                }
                self.stop_download(true);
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
                    tokio::time::sleep(Duration::from_millis(700)).await;
                    let error = match provider_cfg {
                        None if provider == ModelRef::ON_DEVICE => None,
                        None => Some("Provider is not configured.".into()),
                        Some(p) if p.base_url.trim().is_empty() => Some("Enter a base URL for this provider.".into()),
                        Some(p) if !p.keyless && p.key_env.is_none() && !has_key => {
                            Some("Save an API key before testing this provider.".into())
                        }
                        Some(_) if model.trim().is_empty() => Some("Enter a model name to test.".into()),
                        Some(_) => None,
                    };
                    let _ = tx.send(Event::ProviderTested { provider, model, error, latency_ms: 712 });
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
            Command::SaveMemory { id, text, learned } => {
                match self.memory.iter_mut().find(|entry| Some(entry.id) == id) {
                    Some(entry) => (entry.text, entry.learned) = (text, learned),
                    None => {
                        let id = self.memory.iter().map(|entry| entry.id).max().unwrap_or(0) + 1;
                        self.memory.push(MemoryEntry { id, text, learned });
                    }
                }
                self.emit(Event::Memory { entries: self.memory.clone(), refused: None });
            }
            Command::RemoveMemory { id } => {
                self.memory.retain(|entry| entry.id != id);
                self.emit(Event::Memory { entries: self.memory.clone(), refused: None });
            }
            Command::ResetMemory => {
                self.memory.clear();
                self.emit(Event::Memory { entries: Vec::new(), refused: None });
            }
            Command::Touched { .. } => {}
            Command::WatchDiagnostics { on: true } => {
                self.emit(Event::Diagnostics { report: Box::new(demo_diagnostics()) });
            }
            Command::WatchDiagnostics { on: false } => {}
            Command::SetTelemetryToken { token } => {
                self.config.telemetry.has_token = token.is_some();
                self.emit(Event::ConfigChanged { config: Box::new(self.config.clone()) });
                self.emit(Event::TelemetryToken { error: None });
            }
            Command::TestTelemetry { signal, endpoint } => {
                let tx = self.ev_tx.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(700)).await;
                    let wrong = "This is not an address. It looks like http://localhost:4318.";
                    let error = (!endpoint.starts_with("http")).then(|| wrong.into());
                    let _ = tx.send(Event::TelemetryTested { signal, endpoint, error });
                });
            }
            Command::Connect { to } => self.connect(to),
            Command::CancelConnect => {
                if self.cancel_connect() {
                    self.emit(Event::Connecting { step: ConnectStep::Cancelled });
                }
            }
            Command::Disconnect { provider } => self.disconnect(&provider),
            Command::ListModels { provider } => self.list(provider),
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
                note: None,
                answer: None,
                usage: Usage { input_tokens: 1420, cached_input_tokens: 600, output_tokens: 94 },
            });
            let _ = tx.send(Event::Capturing { screen: false, microphone: false });
            let _ = tx.send(Event::State { state: SessionState::Idle });
        }));
    }

    /// What it has to say, after a moment of work.
    fn run_answer_script(&mut self, end: fn() -> Event) {
        let tx = self.ev_tx.clone();
        self.active_task = Some(tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(700)).await;
            let _ = tx.send(end());
            let _ = tx.send(Event::State { state: SessionState::Listening });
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
                action: Action::Wait { ms: 3000, exact: false },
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
