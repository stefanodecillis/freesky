//! Sessions, the agent loop, safety, execution and settings of FreeSky.
//!
//! A shell starts a [`Core`] with a platform, audio, a key store and a source of
//! models, sends [`Command`]s and draws what the [`Event`]s say.

mod agent;
mod brief;
mod commands;
mod connect;
// Only for the test that puts it to real models. It needs the providers, which the core must not know.
#[doc(hidden)]
pub mod consent;
mod executor;
mod gate;
mod history;
mod listing;
mod memory;
mod perception;
mod safety;
mod session;
mod store;
mod tools;
mod voice;

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

use freesky_api::{
    Command, Config, Event, Point,
    audio::AudioIo,
    config::{ModelRef, ModelSpeed, Provider},
    model::{LiveModel, ModelError, Transcriber, VisionModel},
    platform::{Element, Platform, PlatformError, SecretStore, WindowInfo},
    protocol::{ConnectStep, Hearing, OverlayItem, OverlayShape},
    speech::{OnDevice, OnDeviceSpeech},
    telemetry::{Fault, Measure, Part, Telemetry},
};
use tokio::{
    sync::mpsc,
    time::{Instant, timeout},
};

use tokio_util::sync::CancellationToken;

use crate::{
    executor::Executor,
    gate::Gate,
    perception::Perception,
    safety::{Line, Situation},
    session::Msg,
    store::{Store, Trouble},
};

/// Builds a model from what the user configured. `key` is `None` only for a keyless provider.
pub trait ModelFactory: Send + Sync {
    fn vision(
        &self,
        provider: &Provider,
        model: &ModelRef,
        key: Option<&str>,
        speed: ModelSpeed,
    ) -> Result<Arc<dyn VisionModel>, ModelError>;

    fn live(&self, provider: &Provider, model: &ModelRef, key: Option<&str>) -> Result<Arc<dyn LiveModel>, ModelError>;

    fn transcriber(
        &self,
        provider: &Provider,
        model: &ModelRef,
        key: Option<&str>,
    ) -> Result<Arc<dyn Transcriber>, ModelError>;
}

pub use connect::{Services, SignedIn};

pub struct Parts {
    pub platform: Arc<dyn Platform>,
    pub audio: Arc<dyn AudioIo>,
    pub secrets: Arc<dyn SecretStore>,
    pub models: Arc<dyn ModelFactory>,
    pub services: Arc<dyn Services>,
    pub speech: Arc<dyn OnDeviceSpeech>,
    pub config_dir: PathBuf,
    pub telemetry: Arc<dyn Telemetry>,
}

pub struct Core;

impl Core {
    /// Must be called inside a tokio runtime. The core ends when every handle is dropped.
    pub fn start(parts: Parts) -> (CoreHandle, mpsc::UnboundedReceiver<Event>) {
        let (event_sender, events) = mpsc::unbounded_channel();
        let (inbox, messages) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared::new(parts, event_sender, inbox.downgrade()));
        tokio::spawn(session::run(shared.clone(), messages));
        (CoreHandle { shared, inbox }, events)
    }
}

/// Cheap to clone and usable from any thread.
#[derive(Clone)]
pub struct CoreHandle {
    shared: Arc<Shared>,
    inbox: mpsc::UnboundedSender<Msg>,
}

impl CoreHandle {
    pub fn send(&self, command: Command) {
        // Ending is too important to wait in a queue.
        if matches!(command, Command::Stop | Command::Deactivate) {
            self.emergency_stop();
        }
        if command != Command::Stop {
            let _ = self.inbox.send(Msg::Command(command));
        }
    }

    /// For an application that ends without waiting for the core: what was measured is passed on.
    pub async fn close_telemetry(&self) {
        self.shared.events.0.telemetry.close().await;
    }

    /// Takes the desktop away from the agent. Once this returns, no further input call
    /// starts; whatever is still held down is released right after.
    ///
    /// Closing is one atomic step that waits for nobody. If an input call was admitted
    /// an instant earlier, this then waits, for microseconds and at most 100 ms, until
    /// that call has begun.
    pub fn emergency_stop(&self) {
        let closure = self.shared.gate.stop();
        let _ = self.inbox.send(Msg::Stopped(closure));
    }
}

const ASK_FOR_NAME: usize = 3;
const THIS_COMPUTER: &str = if cfg!(target_os = "macos") { "This Mac" } else { "This computer" };
/// A hand that has moved within this time is still at it.
const BUSY: Duration = Duration::from_millis(1500);
/// Going into an application takes longer than this only if somebody is being asked.
const SOON: Duration = Duration::from_millis(1500);

struct Shared {
    platform: Arc<dyn Platform>,
    audio: Arc<dyn AudioIo>,
    /// The voice model that is not asked again before then, because its limit is used up.
    voice_rests: Mutex<Option<(ModelRef, Instant)>>,
    secrets: Arc<dyn SecretStore>,
    models: Arc<dyn ModelFactory>,
    services: Arc<dyn Services>,
    speech: Arc<dyn OnDeviceSpeech>,
    /// One renewal at a time: each makes the one before worthless.
    renewing: tokio::sync::Mutex<()>,
    gate: Arc<Gate>,
    executor: Arc<Executor>,
    events: Events,
    store: Store,
    /// What went wrong while loading what is on disk, until it has been reported.
    trouble: Mutex<Vec<Trouble>>,
    /// The name of the default browser, as of the last run.
    browser: Mutex<Option<String>>,
    /// How often the user has changed the memory.
    memory_edits: AtomicU64,
    config: RwLock<Arc<Config>>,
    overlays: Mutex<Vec<OverlayItem>>,
    inside: Inside,
    /// When the user last used the mouse or the keyboard, as far as the desktop says.
    user_seen: Mutex<Option<Instant>>,
    /// A task is under way, so whatever is said now is about that.
    working: AtomicBool,
    ids: AtomicU64,
    /// Weak, so that the core ends with its last handle and not with its own tasks.
    inbox: mpsc::WeakUnboundedSender<Msg>,
}

/// Working inside one application, if the user has switched that on.
#[derive(Default)]
struct Inside {
    /// The application the agent is in.
    app: Mutex<Option<WindowInfo>>,
    /// It has been in one, and the platform may still keep what the user has agreed to.
    kept: AtomicBool,
    /// Held while it moves, by whoever moves it.
    moving: Arc<tokio::sync::Mutex<()>>,
    /// It has done something on the whole screen since it came back there. Until then the two are not in
    /// each other's way, and the agent can still go into an application.
    touched: AtomicBool,
    /// The model has heard that the user is using the computer.
    told_busy: AtomicBool,
    /// So that the tools do not change with the place, or the provider would have to read everything again.
    most_displays: AtomicUsize,
}

impl Shared {
    fn may_work_inside(&self) -> bool {
        self.config().lab.inside_apps && self.platform.capabilities().inside_apps
    }

    /// The application the agent works in, unless it has the whole screen.
    fn inside(&self) -> Option<String> {
        self.inside.app.lock().unwrap().as_ref().map(|window| safety::app(window).to_string())
    }

    /// Whether the user has excluded the application the agent is in.
    fn is_inside_excluded(&self) -> bool {
        let excluded = &self.config().privacy.excluded_apps;
        self.inside.app.lock().unwrap().as_ref().is_some_and(|window| safety::is_excluded(window, excluded))
    }

    /// Whether the user can use the mouse and the keyboard without getting in the agent's way.
    fn is_out_of_the_way(&self) -> bool {
        self.inside().is_some()
            || self.platform.capabilities().own_keyboard
            || (self.may_work_inside() && !self.inside.touched.load(Ordering::SeqCst))
    }

    fn user_is_busy(&self) -> bool {
        self.user_seen.lock().unwrap().is_some_and(|at| at.elapsed() < BUSY)
    }

    /// Goes into an application, or stays where it is if that fails. Nothing may be recorded meanwhile. It
    /// is brought to its end even if whoever has asked for it is gone by then.
    async fn work_inside(self: &Arc<Self>, app: String, cancel: CancellationToken) -> Result<String, PlatformError> {
        // Taken before anybody else can run, so that whoever comes next waits for the end of it.
        let moving = self.inside.moving.clone().lock_owned().await;
        let this = self.clone();
        let work = tokio::spawn(async move {
            let _moving = moving;
            this.leave().await;
            let failed = |message: String| PlatformError::Failed { message };
            let waiting = async {
                tokio::time::sleep(SOON).await;
                this.events.emit(Event::Inside { app: Some(app.clone()), waiting: true });
                std::future::pending::<()>().await;
            };
            let entered = tokio::select! {
                biased;
                () = cancel.cancelled() => Err(failed("it was cancelled".into())),
                entered = this.platform.work_inside(&app) => entered,
                () = waiting => unreachable!("it waits for ever"),
            };
            this.inside.kept.store(true, Ordering::SeqCst);
            let entered = entered.and_then(|window| {
                let name = safety::app(&window).to_string();
                if safety::is_excluded(&window, &this.config().privacy.excluded_apps) {
                    return Err(failed(format!("the user has excluded {name}, so you may not look at it")));
                }
                Ok(window)
            });
            match entered {
                Ok(window) => {
                    let name = safety::app(&window).to_string();
                    this.executor.moved(true).await;
                    *this.inside.app.lock().unwrap() = Some(window);
                    this.events.emit(Event::Inside { app: Some(name.clone()), waiting: false });
                    Ok(name)
                }
                Err(error) => {
                    this.platform.leave_app().await;
                    this.events.emit(Event::Inside { app: None, waiting: false });
                    Err(error)
                }
            }
        });
        let crashed = |_| Err(PlatformError::Failed { message: "the desktop connection crashed".into() });
        work.await.unwrap_or_else(crashed)
    }

    /// Back to the whole screen. Nothing may be recorded meanwhile.
    async fn leave_app(self: &Arc<Self>) {
        let moving = self.inside.moving.clone().lock_owned().await;
        let this = self.clone();
        let work = tokio::spawn(async move {
            let _moving = moving;
            this.leave().await;
        });
        let _ = work.await;
    }

    /// Whoever calls this is the one who moves the agent.
    async fn leave(&self) {
        if self.inside().is_none() {
            return;
        }
        self.executor.let_go().await;
        // First of all, so that nothing is taken for a step there any more.
        self.executor.moved(false).await;
        *self.inside.app.lock().unwrap() = None;
        self.inside.touched.store(false, Ordering::SeqCst);
        self.platform.leave_app().await;
        self.events.emit(Event::Inside { app: None, waiting: false });
    }

    /// Waits until the agent is in one place or the other.
    async fn has_arrived(&self) {
        let _moving = self.inside.moving.lock().await;
    }

    /// Does not wait for it. But whoever moves next does, or begins a task.
    fn leave_app_soon(self: &Arc<Self>, perception: Option<Arc<Perception>>) {
        self.soon(perception, false);
    }

    /// The same, and what the user has agreed to is over.
    fn forget_apps_soon(self: &Arc<Self>, perception: Option<Arc<Perception>>) {
        self.soon(perception, true);
    }

    fn soon(self: &Arc<Self>, perception: Option<Arc<Perception>>, forget: bool) {
        let (this, moving) = (self.clone(), self.inside.moving.clone());
        let now = moving.clone().try_lock_owned();
        tokio::spawn(async move {
            let _moving = match now {
                Ok(moving) => moving,
                Err(_) => moving.lock_owned().await,
            };
            if this.inside().is_none() && !(forget && this.inside.kept.load(Ordering::SeqCst)) {
                return;
            }
            if let Some(perception) = perception {
                perception.rest().await;
            }
            if forget {
                this.forget().await;
            } else {
                this.leave().await;
            }
        });
    }

    async fn forget_apps(&self) {
        let _moving = self.inside.moving.lock().await;
        self.forget().await;
    }

    async fn forget(&self) {
        self.leave().await;
        if self.inside.kept.swap(false, Ordering::SeqCst) {
            self.platform.forget_apps().await;
        }
    }

    /// True once, when the time is over for which a transcriber stands in.
    fn voice_has_rested(&self) -> bool {
        self.voice_rests.lock().unwrap().take_if(|(_, until)| *until <= Instant::now()).is_some()
    }

    fn new(parts: Parts, events: mpsc::UnboundedSender<Event>, inbox: mpsc::WeakUnboundedSender<Msg>) -> Self {
        let events = Events(Arc::new(EventsInner {
            sender: events,
            telemetry: parts.telemetry,
            capturing: Mutex::default(),
            hearing: Mutex::default(),
            watching_since: Mutex::default(),
        }));
        let gate = Arc::new(Gate::default());
        let (store, mut config, trouble) = Store::open(parts.config_dir);
        possible(&mut config, *parts.speech.state().borrow());
        events.0.telemetry.configure(&config);
        Self {
            executor: Arc::new(Executor::new(parts.platform.clone(), gate.clone(), events.clone())),
            platform: parts.platform,
            audio: parts.audio,
            voice_rests: Mutex::default(),
            secrets: parts.secrets,
            models: parts.models,
            services: parts.services,
            speech: parts.speech,
            renewing: tokio::sync::Mutex::default(),
            gate,
            events,
            store,
            trouble: Mutex::new(trouble),
            browser: Mutex::default(),
            memory_edits: AtomicU64::new(0),
            config: RwLock::new(Arc::new(config)),
            overlays: Mutex::default(),
            inside: Inside::default(),
            user_seen: Mutex::default(),
            ids: AtomicU64::new(1),
            working: AtomicBool::new(false),
            inbox,
        }
    }

    fn config(&self) -> Arc<Config> {
        self.config.read().unwrap().clone()
    }

    fn next_id(&self) -> u64 {
        self.ids.fetch_add(1, Ordering::Relaxed)
    }

    fn tell(&self, msg: Msg) {
        if let Some(inbox) = self.inbox.upgrade() {
            let _ = inbox.send(msg);
        }
    }

    fn announce_memory(&self, refused: Option<String>) {
        self.events.emit(Event::Memory { entries: self.store.memory(), refused });
    }

    /// It may have been changed since the last run. If the desktop does not answer in time, it has not.
    async fn find_browser(&self) -> Option<String> {
        const LIMIT: Duration = Duration::from_millis(500);
        let found = timeout(LIMIT, self.platform.default_browser()).await.ok().flatten();
        let mut browser = self.browser.lock().unwrap();
        *browser = found.or(browser.take());
        browser.clone()
    }

    fn emergency_stop(&self) {
        let closure = self.gate.stop();
        self.tell(Msg::Stopped(closure));
    }

    fn provider(&self, model: &ModelRef, purpose: &str) -> Result<Provider, Trouble> {
        let config = self.config();
        let found = config.providers.iter().find(|p| p.id == model.provider).filter(|_| !model.model.is_empty());
        found.cloned().ok_or_else(|| {
            (format!("No model is set up {purpose}."), Some("Choose a provider and a model in the settings.".into()))
        })
    }

    fn connecting(&self, step: ConnectStep) {
        self.events.emit(Event::Connecting { step });
    }

    /// Whether there is a key or a sign-in, without using it.
    async fn has_key(&self, provider: &Provider) -> bool {
        if provider.account.is_some() {
            return matches!(self.secrets.get(&provider.id).await, Ok(Some(_)));
        }
        matches!(self.key(provider).await, Ok(Some(_)))
    }

    /// Of a sign-in, which lasts for an hour at a time.
    async fn account_key(&self, provider: &Provider) -> Result<Option<String>, Trouble> {
        let _renewing = self.renewing.lock().await;
        let secret = self.secrets.get(&provider.id).await.ok().flatten();
        let secret = secret.ok_or_else(|| signed_out(&self.services.name(&provider.id)))?;
        let (key, renewed) =
            self.services.usable_key(&secret).await.map_err(|error| self.trouble(&error, &provider.id))?;
        if let Some(renewed) = renewed
            && let Err(error) = self.secrets.set(&provider.id, &renewed).await
        {
            let hint = "You will have to sign in again when FreeSky is restarted.";
            self.events.problem((format!("The sign-in could not be stored: {error}."), Some(hint.into())));
        }
        Ok(Some(key))
    }

    fn trouble(&self, error: &ModelError, provider: &str) -> Trouble {
        let config = self.config();
        let account = config.providers.iter().any(|known| known.id == provider && known.account.is_some());
        match error {
            // It has no key, no address and no limit.
            ModelError::Server(why) | ModelError::BadRequest(why) if provider == ModelRef::ON_DEVICE => {
                let hint = "Try again, or choose another way to listen in the settings.";
                (format!("{THIS_COMPUTER} cannot write down what you say: {why}."), Some(hint.into()))
            }
            ModelError::Unauthorized if account => signed_out(&self.services.name(provider)),
            error => trouble(error, &self.called(provider)),
        }
    }

    fn on_device(&self) -> OnDevice {
        *self.speech.state().borrow()
    }

    /// Whether the transcriber can listen now: this computer may still have to be set up for it.
    fn can_write_down(&self) -> bool {
        let config = self.config();
        config.transcriber.as_ref().is_some_and(|model| !model.is_on_device() || self.on_device().is_ready())
    }

    async fn transcriber(&self, model: &ModelRef) -> Result<Arc<dyn Transcriber>, Trouble> {
        if model.is_on_device() {
            return self.speech.transcriber().await.map_err(|error| self.trouble(&error, &model.provider));
        }
        let provider = self.provider(model, "for speech")?;
        let key = self.key(&provider).await?;
        self.models.transcriber(&provider, model, key.as_deref()).map_err(|error| self.trouble(&error, &provider.id))
    }

    /// A provider as people know it. A server of the user's own has only the name they see in the settings.
    fn called(&self, id: &str) -> String {
        if id == ModelRef::ON_DEVICE {
            return THIS_COMPUTER.into();
        }
        let config = self.config();
        let used = config.providers.iter().find(|provider| provider.id == id);
        let known = self.services.service(id).zip(used).is_some_and(|(known, used)| known.base_url == used.base_url);
        if known { self.services.name(id) } else { id.into() }
    }

    async fn key(&self, provider: &Provider) -> Result<Option<String>, Trouble> {
        if provider.account.is_some() {
            return self.account_key(provider).await;
        }
        if let Some(name) = &provider.key_env
            && let Ok(key) = std::env::var(name)
            && !key.trim().is_empty()
        {
            return Ok(Some(key.trim().into()));
        }
        match self.secrets.get(&provider.id).await {
            Ok(Some(key)) if !key.is_empty() => Ok(Some(key)),
            Err(_) | Ok(_) if provider.keyless => Ok(None),
            Ok(_) => {
                let hint = match &provider.key_env {
                    Some(name) => format!("Set {name} before starting FreeSky, or enter the key in the settings."),
                    None => "Enter the key in the settings.".into(),
                };
                Err((format!("There is no API key for {}.", self.called(&provider.id)), Some(hint)))
            }
            Err(error) => Err((
                format!("The key for {} could not be read: {error}.", self.called(&provider.id)),
                Some("Unlock the system's credential store and try again.".into()),
            )),
        }
    }

    async fn vision_model(&self, model: &ModelRef) -> Result<Arc<dyn VisionModel>, Trouble> {
        let provider = self.provider(model, "for the agent")?;
        let key = self.key(&provider).await?;
        let speed = self.config().control.model_speed;
        self.models.vision(&provider, model, key.as_deref(), speed).map_err(|e| self.trouble(&e, &provider.id))
    }

    /// Asks the desktop about everything a decision depends on. Answers that take too
    /// long count as unknown: they stand between the user and the agent's next step.
    async fn situation(&self, target: Option<Point>, drop_target: Option<Point>) -> Situation {
        const LIMIT: Duration = Duration::from_millis(150);
        async fn soon<T>(answer: impl Future<Output = Option<T>>) -> Option<T> {
            timeout(LIMIT, answer).await.ok().flatten()
        }
        // Most of the time goes into getting to know the application, and the first question
        // does that. Everything is judged by the name, so it is worth asking again.
        let element = |at: Option<Point>| async move {
            for _ in 0..ASK_FOR_NAME {
                let found = soon(self.platform.element_at(at?)).await;
                if found.is_some() {
                    return found;
                }
            }
            None::<Element>
        };
        let window_at = |at: Option<Point>| async move {
            match at {
                Some(at) => soon(self.platform.window_at(at)).await,
                None => None,
            }
        };
        let (target, drop_target, focused, window, under, drop_under) = tokio::join!(
            element(target),
            element(drop_target),
            soon(self.platform.focused_element()),
            soon(self.platform.active_window()),
            window_at(target),
            window_at(drop_target),
        );
        let browser = self.browser.lock().unwrap().clone();
        let mut now =
            Situation { target, drop_target, focused, window, under, drop_under, line: Line::default(), browser };
        now.line = self.executor.line(safety::shell_name(&now));
        now
    }

    fn draw(&self, shape: OverlayShape) {
        const MOST: usize = 20;
        self.change_overlays(|items| {
            items.push(OverlayItem { id: self.next_id(), shape });
            let old = items.len().saturating_sub(MOST);
            items.drain(..old);
        });
    }

    /// `true` if that has changed something.
    fn change_overlays(&self, f: impl FnOnce(&mut Vec<OverlayItem>)) -> bool {
        let mut items = self.overlays.lock().unwrap();
        let before = items.clone();
        f(&mut items);
        let changed = *items != before;
        if changed {
            self.events.emit(Event::Overlays { items: items.clone() });
        }
        changed
    }
}

#[derive(Clone)]
struct Events(Arc<EventsInner>);

struct EventsInner {
    sender: mpsc::UnboundedSender<Event>,
    telemetry: Arc<dyn Telemetry>,
    capturing: Mutex<(bool, bool)>,
    hearing: Mutex<Hearing>,
    /// When this session first saw the screen.
    watching_since: Mutex<Option<Instant>>,
}

impl Events {
    fn emit(&self, event: Event) {
        if let Some(measure) = Measure::of(&event) {
            self.measure(measure);
        }
        let _ = self.0.sender.send(event);
    }

    /// What the windows need not hear of.
    fn measure(&self, measure: Measure) {
        self.0.telemetry.record(measure);
    }

    fn fault(&self, part: Part, fault: Fault) {
        self.measure(Measure::Fault { part, fault });
    }

    fn problem(&self, (message, hint): Trouble) {
        self.emit(Event::Problem { message, hint });
    }

    fn capturing(&self, screen: Option<bool>, microphone: Option<bool>) {
        if screen == Some(true) {
            self.0.watching_since.lock().unwrap().get_or_insert_with(Instant::now);
        }
        let mut now = self.0.capturing.lock().unwrap();
        let next = (screen.unwrap_or(now.0), microphone.unwrap_or(now.1));
        if next != *now {
            *now = next;
            self.emit(Event::Capturing { screen: next.0, microphone: next.1 });
        }
    }

    fn hearing(&self, hearing: Hearing) {
        if std::mem::replace(&mut *self.0.hearing.lock().unwrap(), hearing) != hearing {
            self.emit(Event::Hearing { hearing });
        }
    }

    /// Unless the user speaks again.
    fn understood(&self) {
        let mut now = self.0.hearing.lock().unwrap();
        if *now == Hearing::Understanding {
            *now = Hearing::Nothing;
            self.emit(Event::Hearing { hearing: *now });
        }
    }
}

/// How long the provider wants us to stay away, if that is longer than anybody would wait for.
fn used_up(error: &ModelError) -> Option<Duration> {
    const WORTH_WAITING: Duration = Duration::from_secs(120);
    match error {
        ModelError::RateLimited { retry_after } => retry_after.filter(|wait| *wait > WORTH_WAITING),
        _ => None,
    }
}

/// Settings from another computer may have chosen what this one cannot do.
fn possible(config: &mut Config, on_device: OnDevice) {
    config.transcriber.take_if(|model| model.is_on_device() && on_device == OnDevice::Unsupported);
}

/// "50 minutes", "2 hours 50 minutes", "3 days". Rounded up.
fn in_words(time: Duration) -> String {
    let many = |n: u64, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    let minutes = time.as_secs().div_ceil(60);
    let hours = minutes.div_ceil(60);
    match (minutes / 60, minutes % 60) {
        (0, minutes) => many(minutes, "minute"),
        (full @ 1..24, rest @ 1..) => format!("{} {}", many(full, "hour"), many(rest, "minute")),
        _ if hours <= 48 => many(hours, "hour"),
        _ => many(hours.div_ceil(24), "day"),
    }
}

fn signed_out(name: &str) -> Trouble {
    (format!("You are no longer signed in to {name}."), Some("Connect it again in the settings.".into()))
}

fn trouble(error: &ModelError, provider: &str) -> Trouble {
    if let Some(wait) = used_up(error) {
        let hint =
            format!("It can be used again in {}. Until then, choose another model in the settings.", in_words(wait));
        return (format!("{provider}: the usage limit has been reached."), Some(hint));
    }
    let hint = match error {
        ModelError::Unauthorized => format!("Check the key for {provider} in the settings."),
        ModelError::UnknownModel(_) => "Choose another model in the settings.".into(),
        ModelError::NoCredit(_) => "Add credit with the provider, or choose another provider or model.".into(),
        ModelError::RateLimited { .. } => "Wait a little, or choose another model.".into(),
        ModelError::Network(_) => "Check the internet connection and the provider's address.".into(),
        ModelError::Server(_) => "Try again in a moment.".into(),
        ModelError::BadRequest(_) | ModelError::Protocol(_) => {
            "The model may not support pictures or tools. Try another one.".into()
        }
        ModelError::Cancelled => return (format!("{provider}: {error}."), None),
    };
    (format!("{provider}: {error}."), Some(hint))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_used_up_limit_says_when_it_ends() {
        let after = |secs| ModelError::RateLimited { retry_after: Some(Duration::from_secs(secs)) };
        let (message, hint) = trouble(&after(10_176), "OpenAI");
        assert_eq!(message, "OpenAI: the usage limit has been reached.");
        assert!(hint.unwrap().starts_with("It can be used again in 2 hours 50 minutes."));
        for (minutes, words) in [
            (3, "3 minutes"),
            (60, "1 hour"),
            (61, "1 hour 1 minute"),
            (24 * 60, "24 hours"),
            (30 * 60 + 1, "31 hours"),
            (48 * 60, "48 hours"),
            (48 * 60 + 30, "3 days"),
        ] {
            assert_eq!(in_words(Duration::from_secs(minutes * 60)), words);
        }
        for soon in [after(20), ModelError::RateLimited { retry_after: None }] {
            assert!(used_up(&soon).is_none() && trouble(&soon, "openai").0.contains("rate limiting"));
        }
    }
}
