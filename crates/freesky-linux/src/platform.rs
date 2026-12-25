//! The desktop as the core sees it.

use std::sync::{
    Arc, Mutex, RwLock,
    atomic::{AtomicBool, Ordering},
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
    apps::{self, App},
    devices::Devices,
    error::{Context, Result, failed, unsupported},
    frames::FrameSink,
    layout::{self, Output},
    takeover::Takeover,
    wayland::Wayland,
    windows::{self, Windows, hyprland::Hyprland, sway::Sway},
    wlroots::{
        capture::{Capture, Scene},
        input::VirtualInput,
    },
};

/// The running Wayland session.
pub struct LinuxPlatform {
    wayland: Arc<Wayland>,
    windows: Option<Arc<dyn Windows>>,
    takeover: Arc<Takeover>,
    capabilities: Capabilities,
    input: VirtualInput,
    capture: Mutex<Option<Capture>>,
    /// Kept closed-up until somebody asks to watch.
    devices: Mutex<Option<Devices>>,
    stop: Arc<AtomicBool>,
    apps: Arc<RwLock<Arc<Vec<App>>>>,
}

impl LinuxPlatform {
    /// Finds out what desktop this is and what it allows. Asks the user nothing yet.
    pub async fn connect() -> Result<Self> {
        if std::env::var("XDG_SESSION_TYPE").is_ok_and(|kind| kind == "x11")
            && std::env::var_os("WAYLAND_DISPLAY").is_none()
        {
            return Err(unsupported(
                "this is an X11 session. Log out and choose a Wayland session (GNOME, KDE Plasma, Sway or Hyprland)",
            ));
        }
        tokio::task::spawn_blocking(Self::connect_blocking).await.context("could not start")?
    }

    fn connect_blocking() -> Result<Self> {
        let takeover = Arc::new(Takeover::default());
        let devices = Devices::open();
        let (keyboard, pointer) = (devices.has_keyboard(), devices.has_pointer());
        let wayland = Arc::new(Wayland::connect(takeover.clone(), !(keyboard && pointer))?);
        let (desktop, windows): (String, Option<Arc<dyn Windows>>) = if let Some(sway) = Sway::detect() {
            (format!("Sway {} (Wayland)", sway.version().unwrap_or_default()), Some(Arc::new(sway)))
        } else if let Some(hyprland) = Hyprland::detect() {
            (format!("Hyprland {} (Wayland)", hyprland.version().unwrap_or_default()), Some(Arc::new(hyprland)))
        } else {
            ("Wayland".into(), None)
        };
        let capabilities = Capabilities {
            desktop,
            detects_takeover: keyboard && pointer || wayland.notices_activity,
            global_escape: keyboard,
            hides_own_windows: false,
            excludes_apps: windows.is_some(),
            overlays: wayland.offers("zwlr_layer_shell_v1"),
        };
        Ok(Self {
            input: VirtualInput::new(wayland.clone(), takeover.clone()),
            wayland,
            windows,
            takeover,
            capabilities,
            capture: Mutex::default(),
            devices: Mutex::new((keyboard || pointer).then_some(devices)),
            stop: Arc::default(),
            apps: Arc::new(RwLock::new(Arc::new(apps::installed()))),
        })
    }

    async fn windows(&self) -> Option<Vec<windows::Window>> {
        let windows = self.windows.clone()?;
        tokio::task::spawn_blocking(move || windows.list()).await.ok()?
    }

    fn apps(&self) -> Arc<Vec<App>> {
        self.apps.read().unwrap().clone()
    }
}

impl Drop for LinuxPlatform {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

struct View {
    wayland: Arc<Wayland>,
    windows: Option<Arc<dyn Windows>>,
    excluded: Vec<String>,
    apps: Arc<Vec<App>>,
    takeover: Arc<Takeover>,
}

impl Scene for View {
    fn output(&self, id: u32) -> Option<Output> {
        self.wayland.outputs().into_iter().find(|output| output.id == id)
    }

    fn excluded(&self) -> Option<Vec<Rect>> {
        match &self.windows {
            Some(windows) if !self.excluded.is_empty() => {
                Some(windows::excluded_areas(&windows.list()?, &self.excluded, &self.apps))
            }
            _ => Some(Vec::new()),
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
        let offered = |yes| if yes { PermissionStatus::Granted } else { PermissionStatus::Unavailable };
        match permission {
            Permission::ScreenCapture => offered(self.wayland.offers("zwlr_screencopy_manager_v1")),
            Permission::InputControl => offered(self.wayland.offers("zwlr_virtual_pointer_manager_v1")),
            Permission::Microphone => PermissionStatus::Granted,
            Permission::Accessibility => PermissionStatus::Unavailable,
        }
    }

    async fn request_permission(&self, permission: Permission) -> Result<PermissionStatus> {
        Ok(self.permission(permission).await)
    }

    async fn displays(&self) -> Result<Vec<DisplayInfo>> {
        let displays = layout::displays(&self.wayland.outputs(), None);
        if displays.is_empty() { Err(failed("no display is connected")) } else { Ok(displays) }
    }

    async fn start_capture(&self, options: CaptureOptions) -> Result<mpsc::Receiver<Frame>> {
        self.stop_capture().await;
        self.input.prepare().await?;
        let (sink, receiver) = FrameSink::channel();
        let view = View {
            wayland: self.wayland.clone(),
            windows: self.windows.clone(),
            excluded: options.excluded_apps,
            apps: self.apps(),
            takeover: self.takeover.clone(),
        };
        *self.capture.lock().unwrap() = Some(Capture::start(view, sink, options.max_fps)?);
        Ok(receiver)
    }

    async fn stop_capture(&self) {
        drop(self.capture.lock().unwrap().take());
    }

    async fn input(&self, event: InputEvent) -> Result<()> {
        self.input.perform(event).await
    }

    async fn release_all(&self) {
        self.input.release_all().await;
    }

    fn human_activity(&self) -> broadcast::Receiver<HumanActivity> {
        let receiver = self.takeover.subscribe();
        if let Some(devices) = self.devices.lock().unwrap().take() {
            devices.watch(self.takeover.clone(), self.stop.clone());
        }
        receiver
    }

    async fn active_window(&self) -> Option<WindowInfo> {
        let windows = self.windows().await?;
        let window = windows::focused(&windows)?;
        let apps = self.apps();
        let app_name =
            apps::of_window(&apps, &window.app_id).map_or_else(|| window.app_id.clone(), |app| app.name.clone());
        Some(WindowInfo {
            app_id: window.app_id.clone(),
            app_name,
            title: window.title.clone(),
            bounds: Some(window.outer),
        })
    }

    async fn element_at(&self, _at: Point) -> Option<Element> {
        None
    }

    async fn focused_element(&self) -> Option<Element> {
        None
    }

    async fn elements(&self, _limit: usize) -> Vec<Element> {
        Vec::new()
    }

    async fn open_app(&self, name: &str) -> Result<()> {
        let apps =
            Arc::new(tokio::task::spawn_blocking(apps::installed).await.context("could not look for applications")?);
        *self.apps.write().unwrap() = apps.clone();
        let app =
            apps::find(&apps, name).ok_or_else(|| failed(format!("no application called {name} is installed")))?;
        if let (Some(windows), Some(open)) = (&self.windows, self.windows().await)
            && let Some(window) = open.iter().rev().find(|window| apps::same_app(&app.id, &window.app_id, &apps))
            && windows.focus(&window.id).is_ok()
        {
            return Ok(());
        }
        let token = self.wayland.activation_token(&app.id).await;
        apps::launch(app, token.as_deref())
    }
}
