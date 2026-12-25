//! The desktop as the core sees it.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, RwLock, Weak,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};

use async_trait::async_trait;
use freesky_api::{
    DisplayInfo, Frame, Point, Rect,
    platform::{
        Capabilities, CaptureOptions, Element, HumanActivity, InputEvent, Permission, PermissionStatus, Platform,
        WindowInfo,
    },
};
use tokio::sync::{broadcast, mpsc};

use crate::{
    accessibility::{self, Accessibility, Front},
    apps::{self, App},
    devices::Devices,
    error::{Context, Result, failed, unsupported},
    frames::FrameSink,
    layout::{self, Output},
    portal::{Desktop, Portal},
    scene::Scene,
    takeover::Takeover,
    wayland::Wayland,
    windows::{self, Window, Windows, hyprland::Hyprland, kwin::Kwin, sway::Sway},
    wlroots::{capture::Capture, input::VirtualInput},
};

/// The running Wayland session.
pub struct LinuxPlatform {
    wayland: Arc<Wayland>,
    windows: Option<Arc<dyn Windows>>,
    /// Only on KDE, and only for what [`Windows`] does not cover.
    kwin: Option<Arc<Kwin>>,
    accessibility: Accessibility,
    takeover: Arc<Takeover>,
    capabilities: Capabilities,
    backend: Backend,
    /// Opened to see what is allowed. Read only once somebody asks to watch.
    devices: Mutex<Option<Devices>>,
    watching: AtomicBool,
    stop: Arc<AtomicBool>,
    apps: Arc<RwLock<Arc<Vec<App>>>>,
    bus: Option<zbus::Connection>,
    desktop: Option<Desktop>,
    /// Ends when a capture does.
    front: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

enum Backend {
    Wlroots { input: Box<VirtualInput>, capture: Mutex<Option<Capture>> },
    Portal(Portal),
}

impl LinuxPlatform {
    /// Finds out what desktop this is and what it allows. Asks the user nothing yet.
    /// `app_id` is the name of FreeSky's own `.desktop` file, for the desktop's dialogs.
    pub async fn connect(app_id: &str) -> Result<Self> {
        let is_set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
        if !is_set("WAYLAND_DISPLAY") && !is_set("WAYLAND_SOCKET") && is_set("DISPLAY") {
            return Err(unsupported(
                "this is an X11 session. Log out and choose a Wayland session (GNOME, KDE Plasma, Sway or Hyprland)",
            ));
        }
        let takeover = Arc::new(Takeover::default());
        let (devices, wayland, ipc, apps) = tokio::task::spawn_blocking({
            let takeover = takeover.clone();
            move || {
                let devices = Devices::open();
                // The order of the evidence: devices if they can be read, and only then
                // what the compositor notices.
                let blind = !(devices.has_keyboard() && devices.has_pointer());
                let wayland = Wayland::connect(takeover, blind)?;
                Ok::<_, freesky_api::platform::PlatformError>((devices, wayland, compositor(), apps::installed()))
            }
        })
        .await
        .context("could not start")??;
        let wayland = Arc::new(wayland);
        let (keyboard, pointer) = (devices.has_keyboard(), devices.has_pointer());

        let wlroots =
            ["zwlr_screencopy_manager_v1", "zwlr_virtual_pointer_manager_v1", "zwp_virtual_keyboard_manager_v1"]
                .iter()
                .all(|interface| wayland.offers(interface));
        let bus = zbus::Connection::session().await.ok();
        let mut kwin = None;
        let (name, windows, desktop) = match ipc {
            Some((name, windows)) => (name, Some(windows), None),
            None if wlroots => (desktop_name("a wlroots compositor"), None, None),
            None => {
                let version = async |service, path, interface, property| {
                    let proxy = zbus::Proxy::new(bus.as_ref()?, service, path, interface).await.ok()?;
                    proxy.get_property::<String>(property).await.ok()
                };
                let shell = version("org.gnome.Shell", "/org/gnome/Shell", "org.gnome.Shell", "ShellVersion").await;
                if let Some(version) = shell {
                    let major = version.split('.').next().and_then(|major| major.parse().ok()).unwrap_or(0);
                    (format!("GNOME {major} (Wayland)"), None, Some(Desktop::Gnome { major }))
                } else if let Some(version) = kwin_version(bus.as_ref()).await {
                    if let Some(bus) = &bus {
                        kwin = Kwin::connect(bus).await.ok().map(Arc::new);
                    }
                    let windows = kwin.clone().map(|kwin| kwin as Arc<dyn Windows>);
                    (format!("KDE Plasma {version} (Wayland)"), windows, Some(Desktop::Kde))
                } else {
                    (desktop_name("an unknown desktop"), None, Some(Desktop::Other))
                }
            }
        };
        let accessibility = Accessibility::default();
        let backend = match desktop {
            Some(desktop) => {
                Backend::Portal(Portal::new(desktop, app_id, wayland.clone(), takeover.clone(), accessibility.clone()))
            }
            None => Backend::Wlroots {
                input: Box::new(VirtualInput::new(wayland.clone(), takeover.clone())),
                capture: Mutex::default(),
            },
        };
        let capabilities = Capabilities {
            desktop: name,
            // GNOME counts idle time, Plasma reports the pointer with every frame.
            detects_takeover: keyboard && pointer || wayland.notices_activity || desktop.is_some(),
            global_escape: keyboard,
            hides_own_windows: false,
            excludes_apps: windows.is_some(),
            overlays: wayland.offers("zwlr_layer_shell_v1"),
        };
        Ok(Self {
            wayland,
            windows,
            kwin,
            accessibility,
            takeover,
            capabilities,
            backend,
            devices: Mutex::new((keyboard || pointer).then_some(devices)),
            watching: AtomicBool::new(false),
            stop: Arc::default(),
            apps: Arc::new(RwLock::new(Arc::new(apps))),
            bus,
            desktop,
            front: Mutex::default(),
        })
    }

    fn list_windows(&self) -> Option<Vec<Window>> {
        self.windows.as_ref()?.list()
    }

    fn apps(&self) -> Arc<Vec<App>> {
        self.apps.read().unwrap().clone()
    }

    /// The active window as the accessibility tree has it, with the position of its
    /// content if that is known.
    async fn front(&self) -> Option<(Front, Option<Point>)> {
        if self.windows.is_some() {
            let windows = self.list_windows()?;
            let window = windows::focused(&windows)?;
            let front = self.accessibility.window(window).await?;
            return Some((front, Some(Point::new(window.content.x, window.content.y))));
        }
        let front = self.accessibility.active_window().await?;
        let displays: Vec<_> = self.wayland.outputs().iter().map(|output| output.bounds).collect();
        let origin = accessibility::inferred_origin(front.size, &displays);
        Some((front, origin))
    }

    async fn primary(&self) -> Option<String> {
        match self.desktop? {
            Desktop::Kde => self.kwin.as_ref()?.primary(),
            Desktop::Gnome { .. } => gnome_primary(self.bus.as_ref()?).await,
            Desktop::Other => None,
        }
    }
}

impl Drop for LinuxPlatform {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(front) = self.front.lock().unwrap().take() {
            front.abort();
        }
    }
}

fn desktop_name(otherwise: &str) -> String {
    let name = std::env::var("XDG_CURRENT_DESKTOP").ok().filter(|name| !name.is_empty());
    format!("{} (Wayland)", name.as_deref().unwrap_or(otherwise))
}

fn compositor() -> Option<(String, Arc<dyn Windows>)> {
    if let Some(sway) = Sway::detect() {
        return Some((format!("Sway {} (Wayland)", sway.version()?), Arc::new(sway)));
    }
    let hyprland = Hyprland::detect()?;
    Some((format!("Hyprland {} (Wayland)", hyprland.version()?), Arc::new(hyprland)))
}

async fn kwin_version(bus: Option<&zbus::Connection>) -> Option<String> {
    let kwin = Some("org.kde.KWin");
    let answer = bus?.call_method(kwin, "/KWin", kwin, "supportInformation", &()).await.ok()?;
    let text: String = answer.body().deserialize().ok()?;
    let version = text.lines().find_map(|line| line.strip_prefix("KWin version: "))?;
    Some(version.trim().splitn(3, '.').take(2).collect::<Vec<_>>().join("."))
}

async fn gnome_primary(bus: &zbus::Connection) -> Option<String> {
    type Properties = HashMap<String, zbus::OwnedVariant>;
    type Id = (String, String, String, String);
    type Mode = (String, i32, i32, f64, f64, Vec<f64>, Properties);
    type Logical = (i32, i32, f64, u32, bool, Vec<Id>, Properties);
    type State = (u32, Vec<(Id, Vec<Mode>, Properties)>, Vec<Logical>, Properties);
    let config = Some("org.gnome.Mutter.DisplayConfig");
    let ask = bus.call_method(config, "/org/gnome/Mutter/DisplayConfig", config, "GetCurrentState", &());
    let state: State = ask.await.ok()?.body().deserialize().ok()?;
    let primary = state.2.into_iter().find(|logical| logical.4)?;
    primary.5.into_iter().next().map(|(connector, ..)| connector)
}

/// GNOME counts the time since anybody used the keyboard or mouse. When that restarts
/// and it was not us, it was the user.
async fn watch_gnome(bus: zbus::Connection, takeover: Arc<Takeover>, stop: Arc<AtomicBool>) {
    let monitor = Some("org.gnome.Mutter.IdleMonitor");
    let mut last: Option<Instant> = None;
    while !stop.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let ask = bus.call_method(monitor, "/org/gnome/Mutter/IdleMonitor/Core", monitor, "GetIdletime", &());
        let Ok(answer) = ask.await else { continue };
        let Ok(idle) = answer.body().deserialize::<u64>() else { continue };
        let Some(active) = Instant::now().checked_sub(Duration::from_millis(idle)) else { continue };
        // The same moment, worked out twice, differs by the time the call took.
        let new = last.is_none_or(|last| active > last + Duration::from_millis(40));
        if new && last.replace(active).is_some() {
            takeover.activity_seen(active);
        }
    }
}

/// How the capture learns that an excluded application is in front, on desktops that
/// do not say where windows are.
const UNKNOWN: u8 = 0;
const CLEAR: u8 = 1;
const COVERED: u8 = 2;

async fn watch_front(accessibility: Accessibility, excluded: Vec<String>, apps: Arc<Vec<App>>, state: Weak<AtomicU8>) {
    while let Some(state) = state.upgrade() {
        let is_excluded = |name: &str| excluded.iter().any(|id| apps::same_app(id, name, &apps));
        let covered = match accessibility.active_window().await {
            Some(front) => {
                let process = front.pid.map(accessibility::names_of_process).unwrap_or_default();
                process.iter().chain([&front.app_name]).any(|name| is_excluded(name))
            }
            // Whatever is in front keeps quiet about it. If an excluded application is
            // running, it has to be assumed that it is that one.
            None => {
                let running = tokio::task::spawn_blocking(running_programs).await.unwrap_or_default();
                running.iter().any(|name| is_excluded(name))
            }
        };
        state.store(if covered { COVERED } else { CLEAR }, Ordering::SeqCst);
        drop(state);
        tokio::time::sleep(Duration::from_millis(120)).await;
    }
}

fn running_programs() -> Vec<String> {
    let processes = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    let pids = processes.filter_map(|entry| entry.file_name().to_str()?.parse().ok());
    pids.flat_map(accessibility::names_of_process).collect()
}

struct View {
    wayland: Arc<Wayland>,
    windows: Option<Arc<dyn Windows>>,
    excluded: Vec<String>,
    apps: Arc<Vec<App>>,
    takeover: Arc<Takeover>,
    front: Arc<AtomicU8>,
}

impl Scene for View {
    fn output(&self, id: u32) -> Option<Output> {
        self.wayland.outputs().into_iter().find(|output| output.id == id)
    }

    fn excluded(&self) -> Option<Vec<Rect>> {
        if self.excluded.is_empty() {
            return Some(Vec::new());
        }
        match &self.windows {
            Some(windows) => Some(windows::excluded_areas(&windows.list()?, &self.excluded, &self.apps)),
            None => (self.front.load(Ordering::SeqCst) == CLEAR).then(Vec::new),
        }
    }

    fn cursor(&self) -> Option<Point> {
        let at = self.windows.as_ref()?.cursor()?;
        self.takeover.cursor_seen(at);
        Some(at)
    }
}

#[async_trait]
impl Platform for LinuxPlatform {
    fn capabilities(&self) -> Capabilities {
        self.capabilities.clone()
    }

    async fn permission(&self, permission: Permission) -> PermissionStatus {
        match permission {
            Permission::ScreenCapture | Permission::InputControl => match &self.backend {
                // These compositors trust every program the user runs.
                Backend::Wlroots { .. } => PermissionStatus::Granted,
                Backend::Portal(portal) => portal.permission(),
            },
            Permission::Microphone => PermissionStatus::Granted,
            Permission::Accessibility => {
                if Accessibility::enabled().await {
                    PermissionStatus::Granted
                } else {
                    PermissionStatus::NotDetermined
                }
            }
        }
    }

    async fn request_permission(&self, permission: Permission) -> Result<PermissionStatus> {
        match (permission, &self.backend) {
            (Permission::ScreenCapture | Permission::InputControl, Backend::Portal(portal)) => portal.request().await?,
            (Permission::Accessibility, _) => Accessibility::enable().await?,
            _ => {}
        }
        Ok(self.permission(permission).await)
    }

    async fn displays(&self) -> Result<Vec<DisplayInfo>> {
        let displays = layout::displays(&self.wayland.outputs(), self.primary().await.as_deref());
        if displays.is_empty() { Err(failed("no display is connected")) } else { Ok(displays) }
    }

    async fn start_capture(&self, options: CaptureOptions) -> Result<mpsc::Receiver<Frame>> {
        let front = Arc::new(AtomicU8::new(UNKNOWN));
        if self.windows.is_none() && !options.excluded_apps.is_empty() {
            let watch = watch_front(
                self.accessibility.clone(),
                options.excluded_apps.clone(),
                self.apps(),
                Arc::downgrade(&front),
            );
            if let Some(old) = self.front.lock().unwrap().replace(tokio::spawn(watch)) {
                old.abort();
            }
        }
        let view = View {
            wayland: self.wayland.clone(),
            windows: self.windows.clone(),
            excluded: options.excluded_apps,
            apps: self.apps(),
            takeover: self.takeover.clone(),
            front,
        };
        match &self.backend {
            Backend::Wlroots { input, capture } => {
                drop(capture.lock().unwrap().take());
                input.prepare().await?;
                let (sink, receiver) = FrameSink::channel();
                *capture.lock().unwrap() = Some(Capture::start(view, sink, options.max_fps)?);
                Ok(receiver)
            }
            Backend::Portal(portal) => {
                portal.stop_reading();
                portal.start_capture(view, options.max_fps).await
            }
        }
    }

    async fn stop_capture(&self) {
        match &self.backend {
            Backend::Wlroots { capture, .. } => drop(capture.lock().unwrap().take()),
            Backend::Portal(portal) => portal.stop().await,
        }
    }

    async fn input(&self, event: InputEvent) -> Result<()> {
        match &self.backend {
            Backend::Wlroots { input, .. } => input.perform(event).await,
            Backend::Portal(portal) => portal.perform(event).await,
        }
    }

    async fn release_all(&self) {
        match &self.backend {
            Backend::Wlroots { input, .. } => input.release_all().await,
            Backend::Portal(portal) => portal.release_all().await,
        }
    }

    fn human_activity(&self) -> broadcast::Receiver<HumanActivity> {
        let receiver = self.takeover.subscribe();
        if !self.watching.swap(true, Ordering::SeqCst) {
            let devices = self.devices.lock().unwrap().take();
            let complete = devices.as_ref().is_some_and(|devices| devices.has_keyboard() && devices.has_pointer());
            if let Some(devices) = devices {
                devices.watch(self.takeover.clone(), self.stop.clone());
            }
            if !complete
                && matches!(self.desktop, Some(Desktop::Gnome { .. }))
                && let (Some(bus), Ok(runtime)) = (self.bus.clone(), tokio::runtime::Handle::try_current())
            {
                runtime.spawn(watch_gnome(bus, self.takeover.clone(), self.stop.clone()));
            }
        }
        receiver
    }

    async fn active_window(&self) -> Option<WindowInfo> {
        let apps = self.apps();
        let name_of = |id: &str| apps::of_window(&apps, id).map(|app| app.name.clone());
        if self.windows.is_some() {
            let windows = self.list_windows()?;
            let window = windows::focused(&windows)?;
            return Some(WindowInfo {
                app_id: window.app_id.clone(),
                app_name: name_of(&window.app_id).unwrap_or_else(|| window.app_id.clone()),
                title: window.title.clone(),
                bounds: Some(window.outer),
            });
        }
        let (front, origin) = self.front().await?;
        let names = front.pid.map(accessibility::names_of_process).unwrap_or_default();
        let known = names.iter().chain([&front.app_name]).find_map(|name| apps::of_window(&apps, name));
        Some(WindowInfo {
            app_id: known.map_or_else(|| front.app_name.clone(), |app| app.id.clone()),
            app_name: known.map_or_else(|| front.app_name.clone(), |app| app.name.clone()),
            title: front.title,
            bounds: origin.map(|origin| Rect::new(origin.x, origin.y, front.size.0, front.size.1)),
        })
    }

    async fn element_at(&self, at: Point) -> Option<Element> {
        // The whole answer has to come in time, not just the last step of it.
        let look = async {
            let (front, origin) = match self.list_windows() {
                Some(windows) => {
                    let window = windows::at(&windows, at)?;
                    let origin = Point::new(window.content.x, window.content.y);
                    (self.accessibility.window(window).await?, origin)
                }
                None => {
                    let (front, origin) = self.front().await?;
                    let (origin, (w, h)) = (origin?, front.size);
                    Rect::new(origin.x, origin.y, w, h).contains(at).then_some((front, origin))?
                }
            };
            self.accessibility.at(&front, origin, at).await
        };
        tokio::time::timeout(Duration::from_millis(48), look).await.ok()?
    }

    async fn focused_element(&self) -> Option<Element> {
        self.accessibility.focused(&[self.front().await?]).await
    }

    async fn elements(&self, limit: usize) -> Vec<Element> {
        match self.front().await {
            Some((front, origin)) => self.accessibility.list(&front, origin, limit).await,
            None => Vec::new(),
        }
    }

    async fn open_app(&self, name: &str) -> Result<()> {
        let installed = tokio::task::spawn_blocking(apps::installed).await;
        let apps = Arc::new(installed.context("could not look for applications")?);
        *self.apps.write().unwrap() = apps.clone();
        let app =
            apps::find(&apps, name).ok_or_else(|| failed(format!("no application called {name} is installed")))?;
        if let (Some(windows), Some(open)) = (&self.windows, self.list_windows())
            && let Some(window) = open.iter().rev().find(|window| apps::same_app(&app.id, &window.app_id, &apps))
            && windows.focus(&window.id).await.is_ok()
        {
            return Ok(());
        }
        let token = self.wayland.activation_token(&app.id).await;
        apps::launch(app, token.as_deref())
    }
}
