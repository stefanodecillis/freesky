use std::{
    collections::HashMap,
    fs,
    io::Write,
    os::{fd::OwnedFd, unix::fs::OpenOptionsExt},
    path::PathBuf,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant},
};

use ashpd::{
    desktop::{
        PersistMode, ResponseError,
        clipboard::Clipboard as ClipboardPortal,
        remote_desktop::{DeviceType, RemoteDesktop, SelectDevicesOptions},
        screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
    },
    zbus,
};
use freesky_api::{
    Point,
    platform::{InputEvent, Permission, PlatformError},
};
use futures_util::StreamExt;
use tokio::sync::Mutex;

use super::{
    Desktop,
    clipboard::{Clipboard, PortalClipboard},
    data_control,
    eis::{Do, Eis},
    layouts::{self, Layouts},
    stream::{Cast, node_names},
};
use crate::{
    accessibility::Accessibility,
    error::{Context, Result, failed, unsupported},
    held::Held,
    keys::{self, KEY_LEFTCTRL, KEY_LEFTSHIFT, Stroke, UserLayout},
    layout::{self, Output},
    takeover::Takeover,
    wayland::{Injecting, Wayland},
    wlroots::input::button_code,
};

/// An open portal session with permission to see and control the desktop.
pub struct Session {
    eis: Eis,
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

struct Ours {
    exact: Option<Injecting>,
    takeover: Arc<Takeover>,
}

impl Drop for Ours {
    fn drop(&mut self) {
        if self.exact.is_none() {
            self.takeover.injected();
        }
    }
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
        let token = read_token(TOKEN);
        let devices = SelectDevicesOptions::default()
            .set_devices(DeviceType::KEYBOARD | DeviceType::POINTER)
            .set_persist_mode(PersistMode::ExplicitlyRevoked)
            .set_restore_token(token.as_deref());
        remote.select_devices(&portal, devices).await.and_then(|request| request.response()).map_err(refused)?;
        let sources = SelectSourcesOptions::default()
            .set_multiple(true)
            .set_cursor_mode(if desktop.reports_cursor() { CursorMode::METADATA } else { CursorMode::HIDDEN })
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
            write_token(TOKEN, token);
        }
        if !started.devices().contains(DeviceType::KEYBOARD | DeviceType::POINTER) {
            return Err(PlatformError::PermissionDenied { permission: Permission::InputControl });
        }
        if started.streams().is_empty() {
            return Err(PlatformError::PermissionDenied { permission: Permission::ScreenCapture });
        }
        let mut names = HashMap::new();
        if started.streams().iter().any(|stream| stream.position().is_none()) {
            // Plasma does not say which display is which, but its PipeWire nodes do.
            let fd = screen.open_pipe_wire_remote(&portal, Default::default()).await;
            let fd = fd.context("the desktop did not share the screen")?;
            names = tokio::task::spawn_blocking(move || node_names(fd)).await.unwrap_or_default();
        }
        let streams: Vec<_> = (started.streams().iter())
            .map(|stream| Offered {
                node: stream.pipe_wire_node_id(),
                position: stream.position(),
                size: stream.size(),
                name: names.remove(&stream.pipe_wire_node_id()),
            })
            .collect();
        let casts = casts(&streams, &wayland.outputs())
            .ok_or_else(|| failed("the desktop did not say which screen recording belongs to which display"))?;
        let input = remote.connect_to_eis(&portal, Default::default()).await.map_err(|_| {
            unsupported("this desktop is too old for FreeSky. It needs GNOME 46 or Plasma 6.1, or anything newer")
        })?;
        let eis = Eis::connect(input).await?;
        let clipboard: Option<Arc<dyn Clipboard>> = match clipboard.filter(|_| started.is_clipboard_enabled()) {
            Some(clipboard) => Some(Arc::new(clipboard)),
            None => tokio::task::spawn_blocking(data_control::connect).await.ok().flatten(),
        };
        let session = Self {
            eis,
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
        session.settle().await;
        Ok(session)
    }

    /// On a machine without a mouse or a keyboard, applications need a moment to notice
    /// that there now is one.
    async fn settle(&self) {
        for _ in 0..50 {
            if self.wayland.has_input_devices() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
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
        let _ours = self.ours();
        self.send(&mut typing, event).await
    }

    /// Whatever the desktop notices until this is dropped is not the user.
    fn ours(&self) -> Ours {
        // KWin deals with libei and Wayland in turn, so it can tell exactly. GNOME only
        // has a clock.
        let exact = self.wayland.notices_activity.then(|| self.wayland.injecting());
        if exact.is_none() {
            self.takeover.injected();
        }
        Ours { exact, takeover: self.takeover.clone() }
    }

    async fn send(&self, typing: &mut Typing, event: InputEvent) -> Result<()> {
        match event {
            InputEvent::PointerMove { to } => self.eis.perform(&[self.point(to)?]).await,
            InputEvent::Button { button, down, at, .. } => {
                let code = button_code(button);
                let motion = self.point(at)?;
                typing.held.button(code, down);
                self.eis.perform(&[motion, Do::Button { code, down }]).await
            }
            InputEvent::Scroll { dx, dy } => {
                let mut steps = Vec::new();
                let (x, y) = (dx.trunc() as i32, dy.trunc() as i32);
                if (x, y) != (0, 0) {
                    steps.push(Do::Notches { x, y });
                }
                let (x, y) = (dx.fract() * NOTCH, dy.fract() * NOTCH);
                if (x, y) != (0.0, 0.0) {
                    steps.push(Do::Smooth { x, y });
                }
                self.eis.perform(&steps).await
            }
            InputEvent::Key { key, down } => {
                let layout = self.eis.layout();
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
                let steps: Vec<_> = codes.into_iter().map(|code| Do::Key { code, down }).collect();
                self.eis.perform(&steps).await
            }
            InputEvent::Text { grapheme } => self.text(typing, &grapheme).await,
        }
    }

    async fn text(&self, typing: &mut Typing, grapheme: &str) -> Result<()> {
        let layout = self.eis.layout().ok_or_else(|| failed("the desktop did not say what keyboard it has"))?;
        let group = self.layouts.active(&layout).await;
        let caps = layouts::caps_lock();
        let strokes: Option<Vec<_>> =
            keys::characters(grapheme).into_iter().map(|ch| layout.stroke(ch, group, caps)).collect();
        match strokes {
            Some(strokes) => {
                let steps: Vec<_> = strokes.into_iter().flat_map(tap).collect();
                self.eis.perform(&steps).await
            }
            None if self.eis.can_type_text() => self.eis.type_text(grapheme).await,
            None => self.paste(typing, grapheme, &layout, group).await,
        }
    }

    /// For characters the user's layout does not have, on compositors that only take key
    /// presses. These go over the clipboard, which gets its contents back afterwards.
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
        let down = keys.iter().map(|&code| Do::Key { code, down: true });
        let up = keys.iter().rev().map(|&code| Do::Key { code, down: false });
        self.eis.perform(&down.chain(up).collect::<Vec<_>>()).await?;
        let asked = Instant::now();
        let taken = clipboard.taken(Duration::from_millis(1500)).await;
        // The application has the text but still has to insert it, and what is typed
        // next must come after. One that was slow to ask is slow to insert as well.
        let pause = asked.elapsed().clamp(Duration::from_millis(30), Duration::from_millis(300));
        tokio::time::sleep(pause).await;
        let clipboard = clipboard.clone();
        typing.restore = Some(tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(400)).await;
            clipboard.restore().await;
        }));
        if taken { Ok(()) } else { Err(failed("the focused control did not accept a character that needs pasting")) }
    }

    fn point(&self, to: Point) -> Result<Do> {
        let to = layout::clamp(to, self.casts.iter().map(|cast| cast.bounds)).ok_or_else(|| failed("no display"))?;
        self.takeover.moving(to);
        Ok(Do::Move(to))
    }

    pub async fn release_all(&self) {
        let mut typing = self.typing.lock().await;
        let (codes, buttons) = typing.held.take();
        let _ours = self.ours();
        let keys = codes.into_iter().map(|code| Do::Key { code, down: false });
        let steps: Vec<_> = keys.chain(buttons.into_iter().map(|code| Do::Button { code, down: false })).collect();
        if !steps.is_empty() {
            // Only fails when the session is over, and then nothing is held either.
            let _ = self.eis.perform(&steps).await;
        }
    }
}

fn tap(stroke: Stroke) -> impl Iterator<Item = Do> {
    let down = stroke.codes().map(|code| Do::Key { code, down: true });
    down.chain(stroke.codes().rev().map(|code| Do::Key { code, down: false }))
}

/// What a wheel notch is worth in the units of a touchpad.
const NOTCH: f64 = 15.0;

/// What the desktop says about one of its streams.
struct Offered {
    node: u32,
    position: Option<(i32, i32)>,
    size: Option<(i32, i32)>,
    name: Option<String>,
}

/// Which display each stream shows. `None` rather than a guess: a wrong answer would
/// click on the wrong display.
fn casts(streams: &[Offered], outputs: &[Output]) -> Option<Vec<Cast>> {
    let whole = |value: f64| value.round() as i32;
    let find = |stream: &Offered| {
        if let Some(at) = stream.position {
            return outputs.iter().find(|output| (whole(output.bounds.x), whole(output.bounds.y)) == at);
        }
        if let Some(name) = &stream.name {
            // `kwin-screencast-DP-1`
            let named = |output: &&Output| name.strip_suffix(&output.name).is_some_and(|rest| rest.ends_with('-'));
            return outputs.iter().find(named);
        }
        let same_size =
            |output: &&Output| stream.size.is_none_or(|size| size == (whole(output.bounds.w), whole(output.bounds.h)));
        let mut candidates = outputs.iter().filter(same_size);
        candidates.next().filter(|_| candidates.next().is_none())
    };
    let cast = |stream: &Offered| {
        let output = find(stream)?;
        let (node, display) = (stream.node, output.id);
        Some(Cast { node, display, bounds: output.bounds, refresh: output.refresh })
    };
    streams.iter().map(cast).collect()
}

const TOKEN: &str = "portal-session";

/// The desktop's proof that the user has agreed before. Useless to any other program.
fn token_file(name: &str) -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from);
    let state = state.or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/state")))?;
    Some(state.join("freesky").join(name))
}

pub fn remembered() -> bool {
    read_token(TOKEN).is_some()
}

pub(super) fn read_token(name: &str) -> Option<String> {
    let token = fs::read_to_string(token_file(name)?).ok()?;
    Some(token.trim().to_owned()).filter(|token| !token.is_empty())
}

/// Each token works once and is replaced by the next. Losing it only means that the
/// user is asked again.
pub(super) fn write_token(name: &str, token: &str) {
    let Some(path) = token_file(name) else { return };
    let _ = fs::create_dir_all(path.parent().expect("has a directory"));
    let file = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path);
    let _ = file.and_then(|mut file| file.write_all(token.as_bytes()));
}

#[cfg(test)]
mod tests {
    use freesky_api::Rect;

    use super::*;

    fn outputs() -> [Output; 2] {
        let output = |id, name: &str, x| Output {
            id,
            name: name.into(),
            bounds: Rect::new(x, 0.0, 1280.0, 800.0),
            mode: (1920, 1200),
            transform: 0,
            refresh: 60.0,
        };
        [output(1, "DP-1", 0.0), output(2, "eDP-1", 1280.0)]
    }

    fn offered(node: u32, position: Option<(i32, i32)>, name: Option<&str>) -> Offered {
        Offered { node, position, size: Some((1280, 800)), name: name.map(Into::into) }
    }

    #[test]
    fn streams_are_matched_to_displays_or_refused() {
        let shown = |streams: &[Offered]| {
            let casts = casts(streams, &outputs())?;
            Some(casts.iter().map(|cast| (cast.node, cast.display)).collect::<Vec<_>>())
        };
        let by_position = [offered(7, Some((1280, 0)), None), offered(8, Some((0, 0)), None)];
        assert_eq!(shown(&by_position), Some(vec![(7, 2), (8, 1)]));
        let by_name = [offered(7, None, Some("kwin-screencast-eDP-1")), offered(8, None, Some("kwin-screencast-DP-1"))];
        assert_eq!(shown(&by_name), Some(vec![(7, 2), (8, 1)]));
        assert_eq!(shown(&[offered(7, None, None)]), None, "two displays of the same size");
    }
}
