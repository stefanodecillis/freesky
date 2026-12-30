//! The real core, on the desktop this runs on.

use std::{
    sync::{Arc, Mutex, MutexGuard, OnceLock},
    time::Duration,
};

use freesky_api::{
    Command, Config, Event,
    platform::{APP_ID, Platform, PlatformError},
    protocol::ConnectStep,
};
use freesky_app::CoreHandle;
use freesky_linux::{Keyring, LinuxAudio, LinuxComputer, Shortcut, Shortcuts};
use futures_util::stream::{self, BoxStream};
use gtk4::glib;
use tokio::{
    runtime::Runtime,
    sync::mpsc::{self, UnboundedReceiver, UnboundedSender},
    task::JoinHandle,
    time::timeout,
};

use crate::{
    backend::{Backend, EventStream, Press, build_runtime, receiver_to_stream},
    strings, updates,
};

/// Finding out about the desktop takes a moment, and the window does not wait for it.
enum Link {
    Connecting(Vec<Command>),
    Ready(CoreHandle),
    Failed(PlatformError),
}

struct Shared {
    link: Mutex<Link>,
    events: UnboundedSender<Event>,
    presses: UnboundedSender<Press>,
    /// To give an application's window back in the end.
    computer: OnceLock<Arc<LinuxComputer>>,
}

/// Nobody waits longer than this for FreeSky to end.
const CLOSING: Duration = Duration::from_secs(3);

pub struct CoreBackend {
    shared: Arc<Shared>,
    events: Mutex<Option<UnboundedReceiver<Event>>>,
    presses: Mutex<Option<UnboundedReceiver<Press>>>,
    runtime: Option<Runtime>,
}

impl CoreBackend {
    pub fn new() -> Self {
        let runtime = build_runtime();
        let (event_sender, events) = mpsc::unbounded_channel();
        let (press_sender, presses) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            link: Mutex::new(Link::Connecting(Vec::new())),
            events: event_sender,
            presses: press_sender,
            computer: OnceLock::new(),
        });
        runtime.spawn(shared.clone().run());
        Self { shared, events: Mutex::new(Some(events)), presses: Mutex::new(Some(presses)), runtime: Some(runtime) }
    }
}

impl Drop for CoreBackend {
    fn drop(&mut self) {
        if let Link::Ready(core) = &*self.shared.link() {
            core.emergency_stop();
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Backend for CoreBackend {
    fn close(&self) {
        if let (Some(runtime), Some(computer)) = (&self.runtime, self.shared.computer.get()) {
            let _ = runtime.block_on(async { timeout(CLOSING, computer.leave_app()).await });
        }
        let core = if let Link::Ready(core) = &*self.shared.link() { Some(core.clone()) } else { None };
        if let (Some(runtime), Some(core)) = (&self.runtime, core) {
            runtime.block_on(core.close_telemetry());
        }
    }

    fn send(&self, command: Command) {
        match &mut *self.shared.link() {
            Link::Ready(core) => core.send(command),
            Link::Connecting(waiting) => {
                if matches!(command, Command::Stop | Command::Deactivate) {
                    waiting.retain(|c| !matches!(c, Command::Activate | Command::Instruct { .. }));
                }
                waiting.push(command);
            }
            Link::Failed(error) => match command {
                Command::Instruct { .. } | Command::TestProvider { .. } => self.shared.unavailable(error),
                // The dialog waits for an answer.
                Command::Connect { .. } => {
                    let (message, hint) = unavailable(error);
                    let step = ConnectStep::Failed { message, hint: Some(hint) };
                    let _ = self.shared.events.send(Event::Connecting { step });
                }
                _ => {}
            },
        }
    }

    fn events(&self) -> EventStream {
        receiver_to_stream(self.events.lock().unwrap().take())
    }

    fn presses(&self) -> BoxStream<'static, Press> {
        match self.presses.lock().unwrap().take() {
            Some(presses) => Box::pin(stream::unfold(presses, |mut p| async move { Some((p.recv().await?, p)) })),
            None => Box::pin(stream::empty()),
        }
    }
}

impl Shared {
    fn link(&self) -> MutexGuard<'_, Link> {
        self.link.lock().unwrap()
    }

    fn unavailable(&self, error: &PlatformError) {
        let (message, hint) = unavailable(error);
        let _ = self.events.send(Event::Problem { message, hint: Some(hint) });
    }

    async fn run(self: Arc<Self>) {
        let platform = match LinuxComputer::connect(APP_ID).await {
            Ok(platform) => self.computer.get_or_init(|| Arc::new(platform)).clone(),
            Err(error) => {
                // Settings that say setup is done, so that the panel opens and shows why.
                let mut config = Config::default();
                config.general.onboarded = true;
                // A new version may be able to work here, but only if the user wants one.
                match updates::settings() {
                    Ok(updates) => config.updates = updates,
                    Err(_) => config.updates.automatic = false,
                }
                let _ = self.events.send(Event::ConfigChanged { config: Box::new(config) });
                self.unavailable(&error);
                *self.link() = Link::Failed(error);
                return;
            }
        };
        let directory = glib::user_config_dir().join("freesky");
        // A build for trying something out is nobody's use of FreeSky.
        let version = (!cfg!(debug_assertions)).then(|| env!("CARGO_PKG_VERSION").to_string());
        let (audio, keys) = (Arc::new(LinuxAudio::default()), Arc::new(Keyring));
        let data = glib::user_data_dir().join("freesky");
        let (core, mut events) = freesky_app::start(platform, audio, keys, directory, data, version);
        {
            let mut link = self.link();
            if let Link::Connecting(waiting) = std::mem::replace(&mut *link, Link::Ready(core.clone())) {
                waiting.into_iter().for_each(|command| core.send(command));
            }
        }
        let mut shortcuts = Registration::default();
        while let Some(event) = events.recv().await {
            if let Event::ConfigChanged { config } = &event {
                shortcuts.follow(config, &core, &self);
            }
            if self.events.send(event).is_err() {
                return;
            }
        }
    }
}

fn unavailable(error: &PlatformError) -> (String, String) {
    (format!("FreeSky cannot work on this desktop: {error}."), strings::DESKTOP_UNAVAILABLE_HINT.into())
}

/// Keeps the desktop's global shortcuts in step with the settings.
#[derive(Default)]
struct Registration {
    current: Option<(String, String, String)>,
    task: Option<JoinHandle<()>>,
}

impl Registration {
    fn follow(&mut self, config: &Config, core: &CoreHandle, shared: &Arc<Shared>) {
        let general = &config.general;
        let wanted = (general.shortcut.clone(), general.stop_shortcut.clone(), general.mute_shortcut.clone());
        // The desktop may ask the user about them, which would be puzzling before setup.
        if !general.onboarded || self.current.as_ref() == Some(&wanted) {
            return;
        }
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.current = Some(wanted.clone());
        let (core, shared) = (core.clone(), shared.clone());
        self.task = Some(tokio::spawn(async move {
            let (open, stop, mute) = wanted;
            match Shortcuts::register(APP_ID, &open, &stop, &mute).await {
                Ok(mut shortcuts) => {
                    while let Some(shortcut) = shortcuts.next().await {
                        match shortcut {
                            Shortcut::Open => drop(shared.presses.send(Press::Toggle)),
                            Shortcut::Mute => drop(shared.presses.send(Press::Mute)),
                            Shortcut::Stop => core.emergency_stop(),
                        }
                    }
                }
                // Sway and Hyprland bind keys themselves. The settings show how.
                Err(PlatformError::Unsupported { .. }) => {}
                Err(error) => {
                    let message = format!("The keyboard shortcuts do not work: {error}.");
                    let hint = Some(strings::SHORTCUTS_UNAVAILABLE_HINT.into());
                    let _ = shared.events.send(Event::Problem { message, hint });
                }
            }
        }));
    }
}
