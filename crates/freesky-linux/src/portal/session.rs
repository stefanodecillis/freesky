use std::{
    fs,
    io::Write,
    os::{fd::OwnedFd, unix::fs::OpenOptionsExt},
    path::PathBuf,
    pin::Pin,
    sync::Arc,
    time::Duration,
};

use ashpd::{
    desktop::{
        PersistMode, ResponseError,
        clipboard::Clipboard as ClipboardPortal,
        remote_desktop::{Axis, DeviceType, KeyState, NotifyPointerAxisOptions, RemoteDesktop, SelectDevicesOptions},
        screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
    },
    zbus,
};
use freesky_api::{
    Point, Rect,
    platform::{InputEvent, Permission, PlatformError},
};
use futures_util::StreamExt;
use tokio::sync::Mutex;

use super::{
    Desktop,
    clipboard::{Clipboard, PortalClipboard},
    data_control,
    layouts::{self, Layouts},
    stream::Cast,
};
use crate::{
    accessibility::Accessibility,
    error::{Context, Result, failed, unsupported},
    held::Held,
    keys::{self, KEY_LEFTCTRL, KEY_LEFTSHIFT, Stroke, UserLayout},
    layout,
    takeover::Takeover,
    wayland::Wayland,
    wlroots::input::button_code,
};

/// An open portal session with permission to see and control the desktop.
pub struct Session {
    remote: RemoteDesktop,
    screen: Screencast,
    pub(super) portal: Arc<ashpd::desktop::Session<RemoteDesktop>>,
    pub casts: Vec<Cast>,
    wayland: Arc<Wayland>,
    takeover: Arc<Takeover>,
    accessibility: Accessibility,
    layouts: Layouts,
    clipboard: Option<Arc<dyn Clipboard>>,
    typing: Mutex<Typing>,
    closed: tokio::sync::watch::Receiver<bool>,
    _watcher: Watcher,
}

/// Ends with the session it watches.
struct Watcher(tokio::task::JoinHandle<()>);

impl Drop for Watcher {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Default)]
struct Typing {
    held: Held,
    /// When to give the user's clipboard back.
    restore: Option<tokio::task::JoinHandle<()>>,
}

impl Session {
    pub async fn open(
        app_id: &str,
        desktop: Desktop,
        wayland: &Arc<Wayland>,
        takeover: &Arc<Takeover>,
        accessibility: &Accessibility,
    ) -> Result<Self> {
        // A connection of its own: the portal ties the session to it, so even a crash
        // ends the session.
        let bus = zbus::Connection::session().await.context("could not reach the session bus")?;
        // Lets the desktop show our name. It fails for a build that is not installed.
        if let Ok(id) = app_id.parse() {
            let _ = ashpd::register_host_app_with_connection(bus.clone(), id).await;
        }
        let missing = |error| match error {
            ashpd::Error::PortalNotFound(_) => unsupported(
                "this desktop has no remote control portal. Install xdg-desktop-portal and the backend for your desktop",
            ),
            other => failed(format!("could not talk to the desktop portal: {other}")),
        };
        let remote = RemoteDesktop::with_connection(bus.clone()).await.map_err(missing)?;
        let screen = Screencast::with_connection(bus.clone()).await.map_err(missing)?;
        let refused = |error: ashpd::Error| match error {
            ashpd::Error::Response(ResponseError::Cancelled) => {
                PlatformError::PermissionDenied { permission: Permission::InputControl }
            }
            other => failed(format!("the desktop did not start a remote control session: {other}")),
        };

        let portal = Arc::new(remote.create_session(Default::default()).await.map_err(refused)?);
        let token = read_token();
        let devices = SelectDevicesOptions::default()
            .set_devices(DeviceType::KEYBOARD | DeviceType::POINTER)
            .set_persist_mode(PersistMode::ExplicitlyRevoked)
            .set_restore_token(token.as_deref());
        remote.select_devices(&portal, devices).await.and_then(|request| request.response()).map_err(refused)?;
        let sources = SelectSourcesOptions::default()
            .set_multiple(true)
            .set_cursor_mode(CursorMode::METADATA)
            .set_sources(SourceType::MONITOR);
        screen.select_sources(&portal, sources).await.and_then(|request| request.response()).map_err(refused)?;
        let mut clipboard = None;
        if let Ok(interface) = ClipboardPortal::with_connection(bus.clone()).await {
            clipboard = PortalClipboard::start(interface, portal.clone()).await;
            if let Some(clipboard) = &clipboard {
                clipboard.request().await;
            }
        }

        // Watching has to start first, or a session closed at once goes unnoticed.
        let (sender, closed) = tokio::sync::watch::channel(false);
        let (watching, ready) = tokio::sync::oneshot::channel();
        let watcher = Watcher(tokio::spawn({
            let portal = portal.clone();
            async move {
                let Ok(closing) = portal.receive_closed().await else { return };
                let _ = watching.send(());
                Box::pin(closing).next().await;
                let _ = sender.send(true);
            }
        }));
        ready.await.map_err(|_| failed("could not watch the remote control session"))?;

        let started = remote.start(&portal, None, Default::default()).await.and_then(|request| request.response());
        let started = started.map_err(refused)?;
        if let Some(token) = started.restore_token() {
            write_token(token);
        }
        if !started.devices().contains(DeviceType::KEYBOARD | DeviceType::POINTER) {
            return Err(PlatformError::PermissionDenied { permission: Permission::InputControl });
        }
        let casts = casts(started.streams(), wayland);
        if casts.is_empty() {
            return Err(PlatformError::PermissionDenied { permission: Permission::ScreenCapture });
        }
        let clipboard: Option<Arc<dyn Clipboard>> = match clipboard.filter(|_| started.is_clipboard_enabled()) {
            Some(clipboard) => Some(Arc::new(clipboard)),
            None => tokio::task::spawn_blocking(data_control::connect).await.ok().flatten(),
        };
        let session = Self {
            remote,
            screen,
            portal,
            casts,
            wayland: wayland.clone(),
            takeover: takeover.clone(),
            accessibility: accessibility.clone(),
            layouts: Layouts::new(desktop, bus),
            clipboard,
            typing: Mutex::default(),
            closed,
            _watcher: watcher,
        };
        session.prepare().await?;
        Ok(session)
    }

    /// Compositors create our pointer and keyboard with the first event. On a machine
    /// that has neither, applications need a moment to notice them, and the keyboard
    /// layout is not known before that either.
    async fn prepare(&self) -> Result<()> {
        self.takeover.injected();
        if !self.wayland.has_pointer() {
            let still = self.remote.notify_pointer_motion(&self.portal, 0.0, 0.0, Default::default());
            still.await.context(REFUSED)?;
        }
        if !self.wayland.has_keyboard() || self.wayland.user_layout().is_none() {
            self.tap(Stroke::plain(KEY_LEFTSHIFT)).await?;
        }
        for _ in 0..50 {
            if self.wayland.has_pointer() && self.wayland.has_keyboard() && self.wayland.user_layout().is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Ok(())
    }

    pub async fn pipewire(&self) -> Result<OwnedFd> {
        let fd = self.screen.open_pipe_wire_remote(&self.portal, Default::default()).await;
        fd.context("the desktop did not share the screen")
    }

    /// Resolves to `true` once the desktop has ended the session, or `false` if we did.
    pub fn closed(&self) -> Pin<Box<dyn Future<Output = bool> + Send>> {
        let mut closed = self.closed.clone();
        Box::pin(async move { closed.wait_for(|closed| *closed).await.is_ok() })
    }

    pub async fn close(&self) {
        let _ = self.portal.close().await;
    }

    pub async fn perform(&self, event: InputEvent) -> Result<()> {
        let mut typing = self.typing.lock().await;
        self.takeover.injected();
        let done = self.send(&mut typing, event).await;
        self.takeover.injected();
        done
    }

    async fn send(&self, typing: &mut Typing, event: InputEvent) -> Result<()> {
        match event {
            InputEvent::PointerMove { to } => self.point(to).await,
            InputEvent::Button { button, down, at, .. } => {
                self.point(at).await?;
                let code = button_code(button);
                typing.held.button(code, down);
                self.button(code, down).await
            }
            InputEvent::Scroll { dx, dy } => {
                for (axis, notches) in [(Axis::Horizontal, dx), (Axis::Vertical, dy)] {
                    let whole = notches.trunc() as i32;
                    if whole != 0 {
                        let sent =
                            self.remote.notify_pointer_axis_discrete(&self.portal, axis, whole, Default::default());
                        sent.await.context(REFUSED)?;
                    }
                }
                // Part of a notch, in the units of a touchpad.
                let (x, y) = (dx.fract() * 15.0, dy.fract() * 15.0);
                if x != 0.0 || y != 0.0 {
                    let last = NotifyPointerAxisOptions::default().set_finish(true);
                    self.remote.notify_pointer_axis(&self.portal, x, y, last).await.context(REFUSED)?;
                }
                Ok(())
            }
            InputEvent::Key { key, down } => {
                let layout = self.wayland.user_layout();
                let group = match &layout {
                    Some(layout) => self.layouts.active(layout).await,
                    None => None,
                };
                let codes = typing.held.key(&key, down, || {
                    if let Some(code) = keys::named(&key) {
                        return Ok(Stroke::plain(code));
                    }
                    let ch = keys::shortcut_char(&key).ok_or_else(|| failed(format!("there is no key named {key}")))?;
                    let found = match &layout {
                        Some(layout) => layout.shortcut(ch, group),
                        None => keys::us(ch),
                    };
                    found.ok_or_else(|| failed(format!("the keyboard layout has no key for {key}")))
                })?;
                for code in codes {
                    self.key(code, down).await?;
                }
                Ok(())
            }
            InputEvent::Text { grapheme } => self.text(typing, &grapheme).await,
        }
    }

    async fn text(&self, typing: &mut Typing, grapheme: &str) -> Result<()> {
        let layout =
            self.wayland.user_layout().ok_or_else(|| failed("the desktop did not say what keyboard it has"))?;
        let group = self.layouts.active(&layout).await;
        let caps = layouts::caps_lock();
        let strokes: Option<Vec<_>> =
            keys::characters(grapheme).into_iter().map(|ch| layout.stroke(ch, group, caps)).collect();
        match strokes {
            Some(strokes) => {
                for stroke in strokes {
                    self.tap(stroke).await?;
                }
                Ok(())
            }
            None => self.paste(typing, grapheme, &layout, group).await,
        }
    }

    /// For characters the user's layout does not have. The portals drop those without
    /// a word, so they go over the clipboard, which gets its contents back afterwards.
    async fn paste(&self, typing: &mut Typing, text: &str, layout: &UserLayout, group: Option<u32>) -> Result<()> {
        let clipboard = self.clipboard.as_ref().ok_or_else(|| {
            unsupported("this desktop only lets FreeSky type characters that are on your keyboard layout")
        })?;
        if let Some(restore) = typing.restore.take() {
            restore.abort();
        }
        clipboard.offer(text).await?;
        let key = layout.shortcut('v', group).ok_or_else(|| failed("the keyboard layout has no V key"))?.code;
        // Ctrl+V means something else to the programs in a terminal.
        let shift = self.accessibility.in_terminal().await.then_some(KEY_LEFTSHIFT);
        let keys: Vec<_> = [KEY_LEFTCTRL].into_iter().chain(shift).chain([key]).collect();
        for code in &keys {
            self.key(*code, true).await?;
        }
        for code in keys.iter().rev() {
            self.key(*code, false).await?;
        }
        let taken = clipboard.taken(Duration::from_millis(1000)).await;
        // The application has the text but still has to insert it, and what is typed
        // next must come after.
        tokio::time::sleep(Duration::from_millis(30)).await;
        let clipboard = clipboard.clone();
        typing.restore = Some(tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(400)).await;
            clipboard.restore().await;
        }));
        if taken { Ok(()) } else { Err(failed("the focused control did not accept a character that needs pasting")) }
    }

    async fn tap(&self, stroke: Stroke) -> Result<()> {
        for code in stroke.codes() {
            self.key(code, true).await?;
        }
        for code in stroke.codes().rev() {
            self.key(code, false).await?;
        }
        Ok(())
    }

    async fn key(&self, code: u32, down: bool) -> Result<()> {
        let state = if down { KeyState::Pressed } else { KeyState::Released };
        let sent = self.remote.notify_keyboard_keycode(&self.portal, code as i32, state, Default::default());
        sent.await.context(REFUSED)
    }

    async fn button(&self, code: u32, down: bool) -> Result<()> {
        let state = if down { KeyState::Pressed } else { KeyState::Released };
        let sent = self.remote.notify_pointer_button(&self.portal, code as i32, state, Default::default());
        sent.await.context(REFUSED)
    }

    async fn point(&self, to: Point) -> Result<()> {
        let to = layout::clamp(to, self.casts.iter().map(|cast| cast.bounds)).ok_or_else(|| failed("no display"))?;
        let cast = self.casts.iter().find(|cast| cast.bounds.contains(to)).ok_or_else(|| failed("no display"))?;
        self.takeover.moving(to);
        let (x, y) = (to.x - cast.bounds.x, to.y - cast.bounds.y);
        let sent = self.remote.notify_pointer_motion_absolute(&self.portal, cast.node, x, y, Default::default());
        sent.await.context(REFUSED)
    }

    pub async fn release_all(&self) {
        let mut typing = self.typing.lock().await;
        let (codes, buttons) = typing.held.take();
        self.takeover.injected();
        for code in codes {
            let _ = self.key(code, false).await;
        }
        for code in buttons {
            let _ = self.button(code, false).await;
        }
        self.takeover.injected();
    }
}

const REFUSED: &str = "the desktop refused the input";

/// Which display each stream shows. Portals identify them by position only.
fn casts(streams: &[ashpd::desktop::screencast::Stream], wayland: &Wayland) -> Vec<Cast> {
    let outputs = wayland.outputs();
    let find = |stream: &ashpd::desktop::screencast::Stream| {
        let node = stream.pipe_wire_node_id();
        let at = stream.position().map(|(x, y)| Point::new(f64::from(x), f64::from(y)));
        let output = match at {
            Some(at) => outputs.iter().find(|output| (output.bounds.x, output.bounds.y) == (at.x, at.y)),
            None => outputs.first().filter(|_| streams.len() == 1),
        };
        if let Some(output) = output {
            return Some(Cast { node, display: output.id, bounds: output.bounds, refresh: output.refresh });
        }
        let (at, (w, h)) = (at?, stream.size()?);
        Some(Cast { node, display: node, bounds: Rect::new(at.x, at.y, w.into(), h.into()), refresh: 0.0 })
    };
    streams.iter().filter_map(find).collect()
}

/// The desktop's proof that the user has agreed before. Useless to any other program.
fn token_file() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from);
    let state = state.or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/state")))?;
    Some(state.join("freesky/portal-session"))
}

pub fn remembered() -> bool {
    read_token().is_some()
}

fn read_token() -> Option<String> {
    let token = fs::read_to_string(token_file()?).ok()?;
    Some(token.trim().to_owned()).filter(|token| !token.is_empty())
}

/// Each token works once and is replaced by the next. Losing it only means that the
/// user is asked again.
fn write_token(token: &str) {
    let Some(path) = token_file() else { return };
    let _ = fs::create_dir_all(path.parent().expect("has a directory"));
    let file = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path);
    let _ = file.and_then(|mut file| file.write_all(token.as_bytes()));
}
