//! The state machine that owns a session. It never waits for a model or a person, so
//! commands take effect at once; the gate does not even wait for that.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};

use freesky_api::{
    Command, Config, Event, Point, Rect, Risk, SessionState,
    config::{ModelRef, Provider},
    model::{LiveSetup, ModelError, ModelEvent, ModelRequest, Part, Turn},
    platform::{HumanActivity, Permission},
    protocol::{ConnectStep, OverlayItem, OverlayShape, Speaker},
    speech::OnDevice,
    telemetry::{self, Fault, Measure, Overruled, TaskEnd, Trigger},
};
use futures_util::StreamExt;
use tokio::{
    sync::{broadcast, mpsc, oneshot},
    task::{JoinHandle, spawn_blocking},
    time::{Instant, sleep, sleep_until, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    Shared,
    agent::{Access, End, Report, Run, Start, When},
    connect::{self, Connected},
    consent::Talk,
    gate::Closure,
    history::History,
    perception::Perception,
    possible,
    store::{self, Store},
    voice::{self, Heard, Note, Voice},
};

/// The hand that pressed Enter or Approve is still moving. For this long after an
/// explicit go-ahead, that is not a takeover. A stop is never delayed.
const GRACE: Duration = Duration::from_millis(400);
/// For how long a session that was closed can be taken up again.
const REMEMBERED: Duration = Duration::from_secs(5 * 60);
/// The computer does not stay on for a user who does not come back, and not for ever in any case.
const LONGEST_WAIT: Duration = Duration::from_secs(30 * 60);
const LONGEST_WORK: Duration = Duration::from_secs(12 * 3600);
/// How long drawings stay after the task: long enough to find what they point at, and longer if the
/// agent waits for the user to use it.
const DRAWN: Duration = Duration::from_secs(60);
const DRAWN_WHILE_ASKING: Duration = Duration::from_secs(5 * 60);
/// A click beside a small button is meant for it.
const NEAR: f64 = 12.0;
const WHILE_WORKING: &str = "This cannot be changed while the agent is working.";
const STOP_FIRST: &str = "Press Stop, then change it.";
/// If no setting says how long: the user has done what the agent asked for.
const AFTER_CLICK: Duration = Duration::from_secs(3);
/// In the credential store. No provider is called that.
const TELEMETRY_TOKEN: &str = "opentelemetry receivers";
const DIAGNOSTICS_EVERY: Duration = Duration::from_secs(2);

pub(crate) enum Msg {
    Command(Command),
    Stopped(Closure),
    TakenOver {
        closure: Closure,
        may_resume: bool,
    },
    Run(u64, Report),
    Voice(u64, Heard),
    /// Unless that attempt was cancelled in the meantime.
    Connected(Connected, CancellationToken),
    /// There is one now, or no longer. With an error if the credential store did not do its part.
    TelemetryToken {
        is_there: bool,
        error: Option<String>,
    },
}

struct Human {
    last_seen: Mutex<Instant>,
    ignore_until: Mutex<Instant>,
}

/// What an agent could use to widen its own powers or see more than it should.
fn guarded(config: &Config) -> impl PartialEq {
    // All of them by name, so that nobody adds one without deciding whether it belongs here.
    let Config {
        general,
        control,
        voice: _,
        privacy,
        memory,
        safety,
        lab,
        telemetry,
        updates,
        agent,
        live,
        transcriber,
        providers,
    } = config.clone();
    let models = (agent, live, transcriber, providers);
    let limits = (control.max_turns, control.long_tasks);
    let shortcuts = (general.shortcut, general.stop_shortcut, general.mute_shortcut);
    let rules = (general.custom_instructions, limits, shortcuts, lab, updates);
    (safety, privacy, memory, telemetry, models, rules)
}

struct Active {
    id: u64,
    cancel: CancellationToken,
    confirmation: Option<Confirmation>,
}

struct Confirmation {
    id: u64,
    reply: oneshot::Sender<bool>,
    risk: Risk,
    asked_at: Instant,
}

struct Session {
    shared: Arc<Shared>,
    human: Arc<Human>,
    state: SessionState,
    run: Option<Active>,
    history: Arc<tokio::sync::Mutex<History>>,
    talk: Arc<Mutex<Talk>>,
    /// An instruction that arrived while the user was taking over.
    pending: Option<Start>,
    /// After a takeover the agent may continue by itself, after a pause it may not.
    may_resume: bool,
    perception: Option<Arc<Perception>>,
    capture_turn: Arc<tokio::sync::Mutex<()>>,
    voice: Option<Voice>,
    voice_turn: Arc<tokio::sync::Mutex<()>>,
    /// The agent waits for an answer.
    asked: bool,
    /// A task has begun and has not ended, though it may be paused.
    underway: bool,
    /// What comes next is a new task, and that begins on the whole screen.
    fresh: bool,
    /// Until then the computer has to stay on.
    awake_until: Option<Instant>,
    /// The session was closed, and has not been forgotten yet.
    closed_at: Option<Instant>,
    /// When what is drawn on the screen goes by itself.
    drawn_until: Option<Instant>,
    /// An attempt to connect a provider.
    connecting: Option<CancellationToken>,
    /// Who listened before the user chose this computer. They may change their mind while it is set up.
    listened_before: Option<ModelRef>,
    /// Tells the windows what is measured, while the user is looking at it.
    diagnostics: Option<JoinHandle<()>>,
}

pub(crate) async fn run(shared: Arc<Shared>, mut inbox: mpsc::UnboundedReceiver<Msg>) {
    let now = Instant::now();
    let human = Arc::new(Human { last_seen: Mutex::new(now), ignore_until: Mutex::new(now) });
    let watcher = tokio::spawn(watch_human(shared.clone(), human.clone(), shared.platform.human_activity()));
    let mut session = Session {
        shared,
        human,
        state: SessionState::Idle,
        run: None,
        history: Arc::default(),
        talk: Arc::default(),
        pending: None,
        may_resume: false,
        perception: None,
        capture_turn: Arc::default(),
        voice: None,
        voice_turn: Arc::default(),
        asked: false,
        underway: false,
        fresh: true,
        awake_until: None,
        closed_at: None,
        drawn_until: None,
        connecting: None,
        listened_before: None,
        diagnostics: None,
    };
    session.announce();
    let setup = tokio::spawn(tell_on_device(session.shared.clone()));
    if session.listens_here() {
        session.shared.speech.install();
    }
    loop {
        let resume = session.resume_at();
        let forget = session.closed_at.map(|at| at + REMEMBERED);
        let awake = session.awake_until;
        let drawn = session.drawn_until;
        tokio::select! {
            biased;
            msg = inbox.recv() => match msg {
                Some(msg) => session.handle(msg).await,
                None => break,
            },
            () = sleep_until(resume.unwrap_or_else(Instant::now)), if resume.is_some() => session.resume_if_quiet(),
            () = sleep_until(forget.unwrap_or_else(Instant::now)), if forget.is_some() => session.forget(),
            () = sleep_until(awake.unwrap_or_else(Instant::now)), if awake.is_some() => session.stay_awake_until(None),
            () = sleep_until(drawn.unwrap_or_else(Instant::now)), if drawn.is_some() => { session.wipe(); }
        }
    }
    session.shared.gate.stop();
    session.watch_diagnostics(false);
    session.go_idle();
    watcher.abort();
    setup.abort();
    session.shared.forget_apps().await;
    session.shared.events.0.telemetry.close().await;
}

async fn tell_on_device(shared: Arc<Shared>) {
    let mut state = shared.speech.state();
    loop {
        let setup = *state.borrow_and_update();
        shared.events.emit(Event::OnDevice { setup });
        if state.changed().await.is_err() {
            return;
        }
    }
}

/// Closes the gate itself instead of leaving that to the session's queue.
async fn watch_human(shared: Arc<Shared>, human: Arc<Human>, mut activity: broadcast::Receiver<HumanActivity>) {
    loop {
        let may_resume = match activity.recv().await {
            Ok(HumanActivity::EmergencyStop) => {
                shared.emergency_stop();
                continue;
            }
            Ok(HumanActivity::Pointer | HumanActivity::Keyboard) => true,
            // Whatever was lost may have been a stop, so the agent must not go on by itself.
            Err(broadcast::error::RecvError::Lagged(_)) => false,
            Err(broadcast::error::RecvError::Closed) => {
                if shared.platform.capabilities().detects_takeover {
                    let message = "FreeSky can no longer tell when you use the mouse or keyboard.";
                    shared.events.problem((message.into(), Some("Use the stop shortcut, and restart FreeSky.".into())));
                }
                return;
            }
        };
        let now = Instant::now();
        *human.last_seen.lock().unwrap() = now;
        if now >= *human.ignore_until.lock().unwrap() {
            *shared.user_seen.lock().unwrap() = Some(now);
        }
        // With a pointer and a keyboard of its own, the agent and the user are not in each other's way.
        // Then only a button, a shortcut or a word stops it, not a click somewhere.
        if may_resume && shared.is_out_of_the_way() {
            continue;
        }
        // Before the first picture the desktop may be asking for permission, and the hand on
        // the mouse is giving it.
        let settled = shared.events.0.watching_since.lock().unwrap().is_some_and(|since| now >= since + GRACE);
        if may_resume && (!settled || now < *human.ignore_until.lock().unwrap()) {
            continue;
        }
        if let Some(closure) = shared.gate.take_over() {
            shared.tell(Msg::TakenOver { closure, may_resume });
        }
    }
}

impl Session {
    fn announce(&self) {
        let shared = &self.shared;
        shared.events.emit(Event::State { state: self.state });
        shared.events.emit(Event::Capabilities { capabilities: shared.platform.capabilities() });
        shared.events.emit(Event::ConfigChanged { config: Box::new((*shared.config()).clone()) });
        let Overruled { usage, receivers, token } = shared.events.0.telemetry.overruled();
        if usage.is_some() || !receivers.is_empty() || token {
            shared.events.emit(Event::TelemetryOverruled { usage, receivers, token });
        }
        if shared.config().telemetry.has_token && !token {
            self.fetch_telemetry_token();
        }
        shared.announce_memory(None);
        for trouble in shared.trouble.lock().unwrap().drain(..) {
            shared.events.problem(trouble);
        }
        self.announce_keys();
        let shared = shared.clone();
        tokio::spawn(async move {
            let all = [
                Permission::ScreenCapture,
                Permission::InputControl,
                Permission::Microphone,
                Permission::Accessibility,
            ];
            for permission in all {
                let status = shared.platform.permission(permission).await;
                shared.events.emit(Event::Permission { permission, status });
            }
        });
    }

    fn announce_keys(&self) {
        let shared = self.shared.clone();
        tokio::spawn(async move {
            for provider in &shared.config().providers {
                let present = shared.has_key(provider).await;
                shared.events.emit(Event::KeyStatus { provider: provider.id.clone(), present });
            }
        });
    }

    async fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Command(command) => self.command(command).await,
            Msg::Stopped(closure) => {
                self.shared.gate.acknowledge(closure);
                self.go_idle();
            }
            Msg::TakenOver { closure, may_resume } => {
                self.shared.gate.acknowledge(closure);
                if self.state == SessionState::Executing {
                    self.give_control(may_resume);
                }
            }
            Msg::Run(id, report) if self.run.as_ref().is_some_and(|run| run.id == id) => self.report(report),
            Msg::TelemetryToken { is_there, error } => {
                let mut config = (*self.shared.config()).clone();
                if std::mem::replace(&mut config.telemetry.has_token, is_there) != is_there {
                    self.set_config(config).await;
                }
                self.shared.events.emit(Event::TelemetryToken { error });
            }
            Msg::Connected(_, over) if over.is_cancelled() => {}
            Msg::Connected(connected, _) => self.connected(connected).await,
            Msg::Voice(id, heard) if self.voice.as_ref().is_some_and(|voice| voice.id == id) => self.heard(heard),
            // From a run or a conversation that is over.
            Msg::Run(..) | Msg::Voice(..) => {}
        }
    }

    async fn command(&mut self, command: Command) {
        match command {
            Command::Activate => self.activate(),
            // The gate is closed and the session idle by now, see `CoreHandle::send`.
            Command::Deactivate => {}
            Command::Stop => self.shared.emergency_stop(),
            Command::Instruct { text } => {
                self.allow_hand();
                self.instruct(text);
            }
            Command::Pause => self.pause(),
            Command::Resume => {
                self.allow_hand();
                self.resume();
            }
            Command::Answer { id, approve } => self.answer(id, approve),
            Command::SetMicrophone { on } => self.set_microphone(on),
            Command::SetConfig { mut config } => {
                // Only the core knows, and a window may not have heard of it yet.
                config.telemetry.has_token = self.shared.config().telemetry.has_token;
                self.set_config(*config).await;
            }
            Command::SetKey { .. } if self.state == SessionState::Executing => self.refuse_while_working(),
            Command::SetKey { provider, key } => self.set_key(provider, key),
            Command::TestProvider { provider, model } => {
                let shared = self.shared.clone();
                tokio::spawn(async move {
                    let begun = Instant::now();
                    let error = test_model(&shared, &provider, &model).await.err();
                    let latency_ms = begun.elapsed().as_millis() as u32;
                    shared.events.emit(Event::ProviderTested { provider, model, error, latency_ms });
                });
            }
            Command::Connect { .. } if self.state == SessionState::Executing => self.refuse_to_connect(),
            Command::Connect { to } => {
                self.cancel_connect();
                self.connecting = Some(connect::begin(&self.shared, to));
            }
            Command::CancelConnect => {
                if self.cancel_connect() {
                    self.shared.connecting(ConnectStep::Cancelled);
                }
            }
            Command::Disconnect { .. } if self.state == SessionState::Executing => self.refuse_while_working(),
            Command::Disconnect { provider } => {
                let mut config = (*self.shared.config()).clone();
                let Some(found) = config.providers.iter().find(|known| known.id == provider).cloned() else { return };
                connect::remove(&mut config, &provider);
                self.set_config(config).await;
                connect::forget(&self.shared, found);
            }
            Command::ListModels { provider } => connect::list(&self.shared, provider),
            Command::ListenOnDevice | Command::RemoveOnDevice if self.state == SessionState::Executing => {
                self.refuse_while_working();
            }
            Command::ListenOnDevice => {
                if !self.listens_here() {
                    // This begins the download.
                    return self.choose_transcriber(Some(ModelRef::on_device())).await;
                }
                self.shared.speech.install();
            }
            Command::RemoveOnDevice => {
                if self.listens_here() {
                    let before = self.listened_before.take().filter(|_| !self.shared.on_device().is_ready());
                    let config = self.shared.config();
                    let is_connected = |model: &ModelRef| config.providers.iter().any(|p| p.id == model.provider);
                    self.choose_transcriber(before.filter(is_connected)).await;
                }
                self.shared.speech.remove();
            }
            Command::SetOwnWindows { rects } => self.shared.executor.set_own_windows(rects),
            Command::DismissOverlay { id } => {
                self.shared.change_overlays(|items| items.retain(|item| item.id != id));
            }
            Command::Touched { at, scrolled } => self.touched(at, scrolled),
            Command::RequestPermission { permission } => {
                let shared = self.shared.clone();
                tokio::spawn(async move {
                    match shared.platform.request_permission(permission).await {
                        Ok(status) => shared.events.emit(Event::Permission { permission, status }),
                        Err(error) => {
                            shared.events.problem((format!("The permission could not be requested: {error}."), None))
                        }
                    }
                });
            }
            Command::SaveMemory { id, text, learned } => {
                self.change_memory(|store| store.save_memory(id, &text, learned))
            }
            Command::RemoveMemory { id } => self.change_memory(|store| store.remove_memory(id)),
            Command::ResetMemory => self.change_memory(Store::clear_memory),
            // The field waits for this answer, and for no other.
            Command::SetTelemetryToken { .. } if self.state == SessionState::Executing => {
                let error = Some(format!("{WHILE_WORKING} {STOP_FIRST}"));
                self.shared.events.emit(Event::TelemetryToken { error });
            }
            Command::SetTelemetryToken { token } => self.set_telemetry_token(token),
            Command::WatchDiagnostics { on } => self.watch_diagnostics(on),
            Command::TestTelemetry { signal, endpoint } => {
                let events = self.shared.events.clone();
                tokio::spawn(async move {
                    let error = events.0.telemetry.test(signal, &endpoint).await.err();
                    events.emit(Event::TelemetryTested { signal, endpoint, error });
                });
            }
        }
    }

    /// The page in the settings says itself why something was refused: nobody may be looking at the bar.
    fn change_memory(&self, change: impl FnOnce(&Store) -> Result<(), String>) {
        let refused = if self.state == SessionState::Executing {
            Some(format!("{WHILE_WORKING} {STOP_FIRST}"))
        } else {
            change(&self.shared.store).err()
        };
        if refused.is_none() {
            self.shared.memory_edits.fetch_add(1, Ordering::Relaxed);
        }
        self.shared.announce_memory(refused);
    }

    fn set_state(&mut self, state: SessionState) {
        self.shared.working.store(!matches!(state, SessionState::Idle | SessionState::Listening), Ordering::Relaxed);
        if self.state != state {
            self.state = state;
            self.shared.events.emit(Event::State { state });
        }
        self.watch_over();
    }

    /// A long task runs while nobody touches the computer. If that went to sleep or locked itself, the
    /// task would end, also while it waits for an answer. Once the task is done, the computer may sleep.
    fn watch_over(&mut self) {
        let enough = match self.state {
            _ if !self.shared.config().control.long_tasks => None,
            SessionState::Executing => Some(LONGEST_WORK),
            SessionState::AwaitingConfirmation | SessionState::HumanControl => Some(LONGEST_WAIT),
            SessionState::Listening if self.asked => Some(LONGEST_WAIT),
            SessionState::Listening | SessionState::Idle => None,
        };
        self.stay_awake_until(enough.map(|enough| Instant::now() + enough));
    }

    fn stay_awake_until(&mut self, until: Option<Instant>) {
        if self.awake_until.is_some() != until.is_some() {
            self.shared.events.emit(Event::StayAwake { on: until.is_some() });
        }
        self.awake_until = until;
    }

    fn allow_hand(&self) {
        *self.human.ignore_until.lock().unwrap() = Instant::now() + GRACE;
    }

    fn activate(&mut self) {
        if self.state != SessionState::Idle {
            return;
        }
        self.closed_at = None;
        let config = self.shared.config();
        *self.shared.events.0.watching_since.lock().unwrap() = None;
        self.perception = Some(Arc::new(Perception::start(
            self.shared.platform.clone(),
            config.privacy.excluded_apps.clone(),
            self.shared.events.clone(),
            self.capture_turn.clone(),
        )));
        self.set_state(SessionState::Listening);
        if config.voice.listen_on_open && self.somebody_can_listen() {
            self.set_microphone(true);
        }
    }

    /// macOS may ask the user first, so nobody waits for it.
    fn fetch_telemetry_token(&self) {
        let shared = self.shared.clone();
        tokio::spawn(async move {
            let trouble = match shared.secrets.get(TELEMETRY_TOKEN).await {
                Ok(Some(token)) => return drop(shared.events.0.telemetry.authorize(Some(&token))),
                Ok(None) => return shared.tell(Msg::TelemetryToken { is_there: false, error: None }),
                Err(error) => format!("The access token for your measurements could not be read: {error}."),
            };
            let hint = "Unlock the system's credential store, and enter it again in the settings, under Diagnostics.";
            shared.events.problem((trouble, Some(hint.into())));
        });
    }

    fn set_telemetry_token(&self, token: Option<String>) {
        let token = token.map(|token| token.trim().to_string()).filter(|token| !token.is_empty());
        if let Err(error) = self.shared.events.0.telemetry.authorize(token.as_deref()) {
            return self.shared.events.emit(Event::TelemetryToken { error: Some(error) });
        }
        let shared = self.shared.clone();
        tokio::spawn(async move {
            let stored = match &token {
                Some(token) => shared.secrets.set(TELEMETRY_TOKEN, token).await,
                None => shared.secrets.delete(TELEMETRY_TOKEN).await,
            };
            // One that could not be stored is in use all the same, so the user has to be able to take it back. The
            // next start finds out that it is not there.
            let (is_there, error) = match (stored, &token) {
                (Ok(()), _) => (token.is_some(), None),
                (Err(error), Some(_)) => {
                    (true, Some(format!("It could not be stored: {error}. It counts until FreeSky is closed.")))
                }
                (Err(error), None) => (true, Some(format!("It could not be removed: {error}."))),
            };
            shared.tell(Msg::TelemetryToken { is_there, error });
        });
    }

    fn watch_diagnostics(&mut self, on: bool) {
        if let Some(before) = self.diagnostics.take() {
            before.abort();
        }
        self.diagnostics = on.then(|| {
            let events = self.shared.events.clone();
            tokio::spawn(async move {
                loop {
                    let report = Box::new(events.0.telemetry.diagnostics().await);
                    events.emit(Event::Diagnostics { report });
                    sleep(DIAGNOSTICS_EVERY).await;
                }
            })
        });
    }

    /// Counts a task from the first word to the end, whatever pauses and corrections there are between.
    fn measure_start(&mut self, start: &Start, answers: bool) {
        let events = &self.shared.events;
        if std::mem::replace(&mut self.underway, true) {
            return events.measure(Measure::TaskSteered);
        }
        let by = match start {
            Start::Instruct(_) | Start::Heard(..) | Start::Relayed(_) if answers => Trigger::Answer,
            Start::Instruct(_) => Trigger::Typed,
            Start::Heard(..) => Trigger::Spoken,
            Start::Relayed(_) => Trigger::Relayed,
            Start::Resume => Trigger::Resumed,
            Start::Followed => Trigger::Pointed,
        };
        let config = self.shared.config();
        let model = telemetry::Model::of(&config.agent, &config.providers);
        events.measure(Measure::TaskBegan { by, model, speed: config.control.model_speed });
    }

    fn measure_end(&mut self, end: TaskEnd) {
        if std::mem::take(&mut self.underway) {
            self.shared.events.measure(Measure::TaskEnded(end));
        }
    }

    fn go_idle(&mut self) {
        self.end_run();
        self.measure_end(TaskEnd::Stopped);
        self.shared.gate.close();
        self.shared.executor.release();
        self.shared.executor.forget_lines();
        self.pending = None;
        self.voice = None;
        self.fresh = true;
        self.shared.leave_app_soon(self.perception.clone());
        if self.state != SessionState::Idle {
            self.closed_at = Some(Instant::now());
        }
        if let Some(perception) = self.perception.take() {
            perception.stop();
        }
        self.wipe();
        let history = self.history.clone();
        tokio::spawn(async move { history.lock().await.forget_pictures() });
        self.set_state(SessionState::Idle);
    }

    /// Takes away what is drawn on the screen. `true` if there was something.
    fn wipe(&mut self) -> bool {
        self.drawn_until = None;
        self.shared.change_overlays(Vec::clear)
    }

    /// Drawings point at places. Once the user has used the place, or has moved it by scrolling, they
    /// only stand in the way.
    fn touched(&mut self, at: Point, scrolled: bool) {
        if matches!(self.state, SessionState::Executing | SessionState::AwaitingConfirmation) {
            return;
        }
        if scrolled {
            self.wipe();
            return;
        }
        let used = |item: &OverlayItem| match &item.shape {
            OverlayShape::Highlight { bounds: b, .. } => {
                Rect::new(b.x - NEAR, b.y - NEAR, b.w + 2.0 * NEAR, b.h + 2.0 * NEAR).contains(at)
            }
            OverlayShape::Arrow { to, .. } => to.distance(at) <= 3.0 * NEAR,
            OverlayShape::Note { .. } => false,
        };
        if !self.shared.change_overlays(|items| items.retain(|item| !used(item))) || !self.asked {
            return;
        }
        // That is the answer the agent waits for. It goes on once the hand rests, which may still have
        // something to type there.
        self.asked = false;
        *self.human.last_seen.lock().unwrap() = Instant::now();
        (self.pending, self.may_resume) = (Some(Start::Followed), true);
        self.set_state(SessionState::HumanControl);
    }

    /// Whoever comes back after a while begins something new.
    fn forget(&mut self) {
        self.closed_at = None;
        (self.history, self.talk) = (Arc::default(), Arc::default());
        self.shared.forget_apps_soon(self.perception.clone());
        self.shared.events.emit(Event::SessionForgotten);
    }

    fn instruct(&mut self, text: String) {
        if text.trim().is_empty() {
            return;
        }
        if self.state == SessionState::Idle {
            let hint = "Open FreeSky first, then say what to do.";
            return self.shared.events.problem(("FreeSky is not active.".into(), Some(hint.into())));
        }
        if voice::means_stop(&text) {
            return self.shared.emergency_stop();
        }
        self.say(&text);
        self.start(Start::Instruct(text));
    }

    /// Something was said during a task.
    fn steer(&mut self, text: String) {
        self.say(&text);
        if self.state != SessionState::HumanControl {
            return self.start(Start::Heard(text, When::Working));
        }
        // The user's hand is on the mouse. It goes on with this once that rests.
        self.pending = Some(match self.pending.take() {
            Some(Start::Instruct(before)) => Start::Instruct(format!("{before} {text}")),
            Some(Start::Relayed(before)) => Start::Relayed(format!("{before} {text}")),
            Some(Start::Heard(before, when)) => Start::Heard(format!("{before} {text}"), when),
            Some(Start::Resume | Start::Followed) | None => Start::Heard(text, When::Working),
        });
    }

    fn say(&self, text: &str) {
        let id = self.shared.next_id();
        self.shared.events.emit(Event::Message { id, speaker: Speaker::User, text: text.into(), done: true });
    }

    fn start(&mut self, start: Start) {
        let Some(perception) = self.perception.clone() else { return };
        let answers = std::mem::take(&mut self.asked);
        self.end_run();
        self.shared.executor.release();
        let wiped = self.wipe();
        let Some(ticket) = self.shared.gate.open() else {
            // The user closed the gate a moment ago; the message saying so is on its way.
            self.pending = Some(start);
            return;
        };
        self.measure_start(&start, answers);
        let (id, cancel) = (self.shared.next_id(), CancellationToken::new());
        let run = Run {
            shared: self.shared.clone(),
            listed: Mutex::default(),
            picture: AtomicBool::new(false),
            id,
            history: self.history.clone(),
            talk: self.talk.clone(),
            checked: Mutex::default(),
            perception,
            watching: Mutex::default(),
            cancel: cancel.clone(),
            access: Mutex::new(Access::Open(ticket)),
            grant: Mutex::default(),
            moved: Mutex::default(),
            sent_on: AtomicBool::new(false),
            told_unread: AtomicBool::new(false),
            not_kept: AtomicU32::new(0),
            wiped,
            fresh: std::mem::take(&mut self.fresh),
        };
        if run.fresh {
            self.shared.inside.touched.store(false, Ordering::SeqCst);
            self.shared.inside.told_busy.store(false, Ordering::SeqCst);
        }
        self.run = Some(Active { id, cancel, confirmation: None });
        let shared = self.shared.clone();
        tokio::spawn(async move {
            if tokio::spawn(run.run(start)).await.is_err() {
                shared.events.fault(telemetry::Part::Agent, Fault::Internal);
                let trouble =
                    ("The agent stopped because of an internal error.".into(), Some("Please report this.".into()));
                shared.tell(Msg::Run(id, Report::End(End::Failed { trouble, resumable: false })));
            }
        });
        self.set_state(SessionState::Executing);
    }

    fn end_run(&mut self) {
        if let Some(run) = self.run.take() {
            run.cancel.cancel();
            if let Some(Confirmation { id, .. }) = run.confirmation {
                self.shared.events.emit(Event::ConfirmationClosed { id });
            }
        }
    }

    fn give_control(&mut self, may_resume: bool) {
        self.end_run();
        self.shared.gate.close();
        self.shared.executor.release();
        self.may_resume = may_resume;
        self.set_state(SessionState::HumanControl);
    }

    fn pause(&mut self) {
        if matches!(self.state, SessionState::Executing | SessionState::AwaitingConfirmation) {
            self.give_control(false);
        } else {
            self.may_resume = false;
        }
    }

    fn resume(&mut self) {
        if self.state == SessionState::HumanControl {
            let start = self.pending.take().unwrap_or(Start::Resume);
            self.start(start);
        }
    }

    fn resume_at(&self) -> Option<Instant> {
        if self.state != SessionState::HumanControl || !self.may_resume {
            return None;
        }
        // The setting is about taking over, which there is not if each has a pointer of their own.
        let wait = if self.shared.platform.capabilities().own_keyboard || self.shared.inside().is_some() {
            AFTER_CLICK
        } else {
            let wait = self.shared.config().control.resume_after_secs.map(|secs| Duration::from_secs(secs.into()));
            wait.or_else(|| matches!(self.pending, Some(Start::Followed)).then_some(AFTER_CLICK))?
        };
        Some(*self.human.last_seen.lock().unwrap() + wait)
    }

    /// The user may have moved again since the timer was set.
    fn resume_if_quiet(&mut self) {
        if self.resume_at().is_some_and(|at| at <= Instant::now()) {
            self.resume();
        }
    }

    fn answer(&mut self, id: u64, approve: bool) {
        let Some(run) = &mut self.run else { return };
        let Some(Confirmation { reply, .. }) = run.confirmation.take_if(|asked| asked.id == id) else { return };
        self.shared.events.emit(Event::ConfirmationClosed { id });
        if approve {
            self.allow_hand();
            let _ = reply.send(true);
            self.set_state(SessionState::Executing);
        } else {
            let _ = reply.send(false);
            // It records the refusal and ends by itself.
            self.run = None;
            self.measure_end(TaskEnd::Refused);
            self.shared.gate.close();
            self.fresh = true;
            self.shared.leave_app_soon(self.perception.clone());
            let text = "The user said no to a step, so the task has stopped.".into();
            self.tell_voice(Note::Result { text, aloud: false });
            self.set_state(SessionState::Listening);
        }
    }

    fn report(&mut self, report: Report) {
        match report {
            Report::Confirm { message, risk, reply } => {
                if self.state != SessionState::Executing {
                    return;
                }
                let id = self.shared.next_id();
                if let Some(run) = &mut self.run {
                    run.confirmation = Some(Confirmation { id, reply, risk, asked_at: Instant::now() });
                }
                self.tell_voice(Note::Approval(format!("The next step needs the user's yes or no: {message}")));
                self.shared.events.emit(Event::ConfirmationNeeded { id, message, risk });
                self.set_state(SessionState::AwaitingConfirmation);
            }
            Report::ConfirmationMoot => {
                if let Some(Confirmation { id, .. }) = self.run.as_mut().and_then(|run| run.confirmation.take()) {
                    self.shared.events.emit(Event::ConfirmationClosed { id });
                    self.set_state(SessionState::Executing);
                }
            }
            Report::Progress(summary) => self.tell_voice(Note::Progress(summary)),
            Report::End(end) => self.ended(end),
        }
    }

    fn ended(&mut self, end: End) {
        self.measure_end(match &end {
            // Whoever cancelled it knows whether it goes on.
            End::Cancelled => return,
            End::Finished { answer: Some(_), .. } => TaskEnd::Answered,
            End::Finished { note: Some(_), .. } => TaskEnd::Noted,
            End::Finished { .. } => TaskEnd::Done,
            End::Asked(_) => TaskEnd::Asked,
            End::Failed { .. } => TaskEnd::Failed,
        });
        let next = match end {
            // Whoever cancelled it has set the state.
            End::Cancelled => return,
            End::Finished { summary, note, answer, usage } => {
                let news = match (&answer, &note) {
                    (Some(answer), _) => format!(
                        " Tell the user the answer in a sentence or two. All of it is on their screen: {answer}"
                    ),
                    (None, Some(note)) => format!(" Tell the user this: {note}"),
                    (None, None) => String::new(),
                };
                let aloud = !news.is_empty();
                self.tell_voice(Note::Result { text: format!("The task has ended: {summary}{news}"), aloud });
                self.shared.events.emit(Event::TaskFinished { summary, note, answer, usage });
                SessionState::Listening
            }
            End::Asked(text) => {
                self.asked = true;
                let question = format!("Ask the user, then pass their answer on with correct_task: {text}");
                self.tell_voice(Note::Result { text: question, aloud: true });
                let id = self.shared.next_id();
                self.shared.events.emit(Event::Message { id, speaker: Speaker::Agent, text: text.clone(), done: true });
                self.shared.events.emit(Event::Question { text });
                SessionState::Listening
            }
            End::Failed { trouble: (message, hint), resumable } => {
                let text = format!("The task could not go on. Tell the user why: {message}");
                self.tell_voice(Note::Result { text, aloud: true });
                let hint = if resumable { Some(join(hint, "Then press Resume.")) } else { hint };
                self.shared.events.problem((message, hint));
                if resumable { SessionState::HumanControl } else { SessionState::Listening }
            }
        };
        self.end_run();
        self.shared.gate.close();
        self.may_resume = false;
        // Whoever answers or resumes goes on with the task, and where it was.
        self.fresh = !self.asked && next == SessionState::Listening;
        if self.fresh {
            // The user gets their window back at once, not only with the next task.
            self.shared.leave_app_soon(self.perception.clone());
        }
        let stays = if self.asked { DRAWN_WHILE_ASKING } else { DRAWN };
        self.drawn_until = (!self.shared.overlays.lock().unwrap().is_empty()).then(|| Instant::now() + stays);
        self.set_state(next);
        // The voice model has its turn again once it has rested.
        if self.voice.as_ref().is_some_and(Voice::microphone_on) && self.shared.voice_has_rested() {
            self.voice = None;
            self.set_microphone(true);
        }
    }

    fn tell_voice(&self, note: Note) {
        if let Some(voice) = &self.voice {
            voice.tell(note);
        }
    }

    fn heard(&mut self, heard: Heard) {
        match heard {
            Heard::Speech { text, begun } if self.state == SessionState::AwaitingConfirmation => {
                let Some(asked) = self.run.as_ref().and_then(|run| run.confirmation.as_ref()) else { return };
                match voice::yes_or_no(&text, asked.risk) {
                    None => self.steer(text),
                    // A yes to something said before the question is no answer to it.
                    Some(true) if begun < asked.asked_at => {}
                    Some(approve) => self.answer(asked.id, approve),
                }
            }
            // A stop has been obeyed by now.
            Heard::Speech { text, .. }
                if self.state == SessionState::Executing
                    || (self.state == SessionState::HumanControl && self.may_resume) =>
            {
                self.steer(text)
            }
            Heard::Speech { text, .. } => {
                let when = if self.asked { When::Asked } else { When::Idle };
                self.say(&text);
                self.start(Start::Heard(text, when));
            }
            Heard::Words(text) => self.talk.lock().unwrap().heard(&text),
            Heard::Call { call, instruction } => {
                let busy = matches!(self.state, SessionState::Executing | SessionState::AwaitingConfirmation);
                let asked = self.run.as_ref().and_then(|run| run.confirmation.as_ref()).map(|asked| asked.id);
                let (result, begins) = match (call.name.as_str(), instruction) {
                    ("start_task" | "correct_task", Some(text)) => {
                        self.start(Start::Relayed(text));
                        (Ok("The agent is on it. Notes about its progress follow."), true)
                    }
                    ("start_task" | "correct_task", None) => (Err("The instruction is missing."), false),
                    ("pause_task", _) if busy => {
                        self.pause();
                        (Ok("Paused."), false)
                    }
                    ("resume_task", _) if self.state == SessionState::HumanControl => {
                        self.resume();
                        (Ok("Resumed."), true)
                    }
                    ("pause_task", _) => (Err("No task is running."), false),
                    ("resume_task", _) => (Err("No task is paused."), false),
                    ("stop_task", _) => return self.shared.emergency_stop(),
                    (name @ (voice::APPROVE | "refuse_step"), _) => match asked {
                        Some(id) => {
                            self.answer(id, name == voice::APPROVE);
                            (Ok("Passed on."), false)
                        }
                        None => (Err("No step waits for an approval."), false),
                    },
                    _ => (Err("There is no such tool."), false),
                };
                self.tell_voice(Note::Answer { call, result: result.map(String::from).map_err(String::from), begins });
            }
            Heard::Ended(trouble) => {
                self.voice = None;
                if let Some(trouble) = trouble {
                    self.shared.events.problem(trouble);
                }
            }
        }
    }

    fn set_microphone(&mut self, on: bool) {
        if !on {
            if let Some(voice) = &self.voice {
                voice.set_microphone(false);
            }
            return;
        }
        if self.state == SessionState::Idle {
            let hint = "Open FreeSky first, then turn the microphone on.";
            return self.shared.events.problem(("FreeSky is not active.".into(), Some(hint.into())));
        }
        // The voice model has its turn again once it has rested, but not in the middle of a sentence.
        if self.voice.as_ref().is_some_and(|voice| !voice.microphone_on()) && self.shared.voice_has_rested() {
            self.voice = None;
        }
        if self.voice.is_none() {
            if !self.somebody_can_listen() {
                return self.ask_for_ears();
            }
            self.voice = Some(Voice::start(self.shared.clone(), self.voice_turn.clone()));
        }
        if let Some(voice) = &self.voice {
            voice.set_microphone(true);
        }
    }

    fn somebody_can_listen(&self) -> bool {
        voice::live_listens(&self.shared).is_some() || self.shared.can_write_down()
    }

    /// The user has chosen this computer itself.
    fn listens_here(&self) -> bool {
        self.shared.config().transcriber.as_ref().is_some_and(ModelRef::is_on_device)
    }

    fn ask_for_ears(&self) {
        // Without a model for tasks there would be nobody to pass on what was said.
        let has_agent = !self.shared.config().agent.model.is_empty();
        if self.shared.on_device() != OnDevice::Unsupported && (self.listens_here() || has_agent) {
            return self.shared.events.emit(Event::OnDeviceNeeded);
        }
        let hint = "You can type instead. To speak, connect Gemini or OpenAI in the settings, or choose what listens.";
        self.shared.events.problem(("Nothing is set up to listen to you.".into(), Some(hint.into())));
    }

    async fn choose_transcriber(&mut self, transcriber: Option<ModelRef>) {
        let mut config = (*self.shared.config()).clone();
        config.transcriber = transcriber;
        self.set_config(config).await;
    }

    async fn set_config(&mut self, mut config: Config) {
        possible(&mut config, self.shared.on_device());
        for provider in &mut config.providers {
            provider.base_url = provider.base_url.trim().trim_end_matches('/').into();
        }
        if let Err(reason) = store::check(&config) {
            let hint = "Nothing was changed.";
            return self.shared.events.problem((format!("These settings cannot be used. {reason}"), Some(hint.into())));
        }
        let old = self.shared.config();
        let refused = match self.state {
            SessionState::Executing => {
                // Nobody has to wait for the end of a task to say that less is to be sent.
                let mut asked = config.clone();
                asked.telemetry.usage = asked.telemetry.usage.max(old.telemetry.usage);
                asked.telemetry.has_token = old.telemetry.has_token;
                guarded(&old) != guarded(&asked)
            }
            SessionState::AwaitingConfirmation => old.lab != config.lab,
            _ => false,
        };
        if refused {
            self.shared.events.emit(Event::ConfigChanged { config: Box::new((*old).clone()) });
            return self.refuse_while_working();
        }
        let listened_here = self.listens_here();
        // Whoever has let nobody but this computer hear them.
        let heard_only_here = listened_here && voice::live_listens(&self.shared).is_none();
        *self.shared.config.write().unwrap() = Arc::new(config.clone());
        self.shared.events.0.telemetry.configure(&config);
        // Not with every change of anything, or a download that has failed would begin again.
        match (listened_here, self.listens_here()) {
            (false, true) => {
                self.listened_before = old.transcriber.clone();
                self.shared.speech.install();
            }
            (true, false) => self.shared.speech.cancel(),
            _ => {}
        }
        self.watch_over();
        let (shared, saved) = (self.shared.clone(), config.clone());
        let saved = spawn_blocking(move || shared.store.save(&saved)).await.unwrap_or_else(|e| Err(e.to_string()));
        if let Err(reason) = saved {
            let hint = "They apply until FreeSky is closed.";
            self.shared.events.problem((format!("The settings could not be saved: {reason}."), Some(hint.into())));
        }
        if old.privacy.excluded_apps != config.privacy.excluded_apps
            && let Some(perception) = &self.perception
        {
            perception.exclude(config.privacy.excluded_apps.clone());
        }
        let speech = |c: &Config| (c.live.clone(), c.transcriber.clone(), c.voice.clone(), c.providers.clone());
        if (old.lab.inside_apps && !config.lab.inside_apps) || self.shared.is_inside_excluded() {
            self.shared.forget_apps_soon(self.perception.clone());
        }
        if speech(&old) != speech(&config)
            && let Some(voice) = self.voice.take()
        {
            // Without another choice a voice model would go on listening, and the recording would leave the computer.
            let listening = voice.microphone_on() && !(heard_only_here && config.transcriber.is_none());
            drop(voice);
            if listening && (config.live.is_some() || config.transcriber.is_some()) {
                self.set_microphone(true);
            }
        }
        let providers_changed = old.providers != config.providers;
        self.shared.events.emit(Event::ConfigChanged { config: Box::new(config) });
        if providers_changed {
            self.announce_keys();
        }
    }

    /// `true` if one was under way.
    fn cancel_connect(&mut self) -> bool {
        self.connecting.take().is_some_and(|attempt| {
            attempt.cancel();
            true
        })
    }

    async fn connected(&mut self, connected: Connected) {
        self.connecting = None;
        if self.state == SessionState::Executing {
            return self.refuse_to_connect();
        }
        let mut config = (*self.shared.config()).clone();
        connect::add(&mut config, &*self.shared.services, &connected);
        // Another account may have something left.
        *self.shared.voice_rests.lock().unwrap() = None;
        self.set_config(config).await;
        self.announce_keys();
        let Connected { provider: Provider { id: provider, .. }, models } = connected;
        self.shared.events.emit(Event::Models { provider: provider.clone(), models, error: None });
        self.shared.connecting(ConnectStep::Done { provider });
    }

    fn refuse_to_connect(&self) {
        let hint = "Press Stop, then try again.";
        self.shared.connecting(ConnectStep::Failed { message: WHILE_WORKING.into(), hint: Some(hint.into()) });
    }

    /// While the agent has the mouse, a click in the settings may be its own.
    fn refuse_while_working(&self) {
        self.shared.events.problem((WHILE_WORKING.into(), Some(STOP_FIRST.into())));
    }

    fn set_key(&self, provider: String, key: Option<String>) {
        let shared = self.shared.clone();
        // Another account may have something left.
        *shared.voice_rests.lock().unwrap() = None;
        tokio::spawn(async move {
            let result = match key.as_deref().map(str::trim).filter(|key| !key.is_empty()) {
                Some(key) => shared.secrets.set(&provider, key).await,
                None => shared.secrets.delete(&provider).await,
            };
            if let Err(error) = result {
                let hint = "Unlock the system's credential store and try again.";
                shared
                    .events
                    .problem((format!("The key for {provider} could not be stored: {error}."), Some(hint.into())));
            }
            let config = shared.config();
            if let Some(known) = config.providers.iter().find(|p| p.id == provider) {
                let present = shared.has_key(known).await;
                shared.events.emit(Event::KeyStatus { provider, present });
            }
        });
    }
}

fn join(hint: Option<String>, more: &str) -> String {
    hint.map_or_else(|| more.into(), |hint| format!("{hint} {more}"))
}

/// Uses the model the way it is configured to be used, once and briefly.
async fn test_model(shared: &Shared, provider: &str, model: &str) -> Result<(), String> {
    const LIMIT: Duration = Duration::from_secs(60);
    let text = |(message, hint): store::Trouble| hint.map_or(message.clone(), |hint| format!("{message} {hint}"));
    let failed = |error: ModelError| text(shared.trouble(&error, provider));
    let config = shared.config();
    let is = |m: &&ModelRef| m.provider == provider && m.model == model;
    let cancel = CancellationToken::new();
    let _abort = cancel.clone().drop_guard();
    let wanted = ModelRef { provider: provider.into(), model: model.into(), coordinates: None };
    if wanted.is_on_device() {
        let transcriber = shared.transcriber(&wanted).await.map_err(text)?;
        return transcriber.transcribe(16_000, vec![0; 16_000], cancel).await.map(drop).map_err(failed);
    }
    let found = shared.provider(&wanted, "under that name").map_err(text)?;
    let key = shared.key(&found).await.map_err(text)?;
    let test = async {
        if let Some(model) = config.live.as_ref().filter(is) {
            let live = shared.models.live(&found, model, key.as_deref())?;
            let setup = LiveSetup { instructions: String::new(), tools: vec![], voice: None, speak: false };
            live.connect(setup, cancel.clone()).await?;
        }
        if let Some(model) = config.transcriber.as_ref().filter(is) {
            let transcriber = shared.models.transcriber(&found, model, key.as_deref())?;
            transcriber.transcribe(16_000, vec![0; 16_000], cancel.clone()).await?;
        }
        // One model can have several jobs. Without any it is tried out for tasks.
        let has_another = [&config.live, &config.transcriber].into_iter().flatten().any(|model| is(&model));
        let agent = match Some(&config.agent).filter(is) {
            Some(agent) => agent,
            None if has_another => return Ok(()),
            None => &wanted,
        };
        let vision = shared.models.vision(&found, agent, key.as_deref(), config.control.model_speed)?;
        let mut data = Vec::new();
        jpeg_encoder::Encoder::new(&mut data, 80)
            .encode(&[200; 64 * 64 * 3], 64, 64, jpeg_encoder::ColorType::Rgb)
            .map_err(|e| ModelError::Protocol(e.to_string()))?;
        let image = freesky_api::EncodedImage { mime: "image/jpeg", width: 64, height: 64, data: data.into() };
        let request = ModelRequest {
            system: "Answer with the word OK.".into(),
            tools: vec![],
            turns: vec![Turn::User(vec![Part::Text("Can you see a picture?".into()), Part::Image(image)])],
            steady: [0, 0],
            max_output_tokens: 1024,
        };
        let mut stream = vision.stream(request, cancel).await?;
        while let Some(event) = stream.next().await {
            if event? == ModelEvent::Done {
                return Ok(());
            }
        }
        Err(ModelError::Network("the answer ended early".into()))
    };
    timeout(LIMIT, test)
        .await
        .unwrap_or_else(|_| Err(ModelError::Network("no answer within a minute".into())))
        .map_err(failed)
}
