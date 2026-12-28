//! Sway can have a second seat: a pointer and a keyboard of the agent's own, beside the user's. With them it
//! works in any application but those built on Chromium, which only listen to the first.
//!
//! GTK looks for seats only when an application starts. So those that were open before there was a second one
//! never hear of it. With `seat freesky fallback false` in Sway's configuration there always is.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime},
};

use async_trait::async_trait;
use freesky_api::{
    DisplayInfo, Frame, Point, Rect,
    platform::{Element, InputEvent, WindowInfo},
};
use tokio::sync::mpsc;

use super::{
    Room,
    hideaway::{self, Compositor, Hideaway},
};
use crate::{
    accessibility::Accessibility,
    apps::{self, App},
    error::{Context, Result, failed, lost},
    frames::FrameSink,
    layout::{self, Output},
    scene::Scene,
    takeover::Takeover,
    wayland::Wayland,
    windows::{self, Window, sway::Sway},
    wlroots::{capture::Capture, input::VirtualInput},
};

const SEAT: &str = "freesky";
const PATIENCE: Duration = Duration::from_secs(2);

pub struct SecondSeat {
    app: WindowInfo,
    /// Its windows are those of this process.
    pid: u32,
    wayland: Arc<Wayland>,
    input: VirtualInput,
    accessibility: Accessibility,
    capture: Mutex<Option<Capture>>,
    /// Where the window is meanwhile. Gives it back when dropped.
    hideaway: Arc<Mutex<Hideaway>>,
    /// Other windows it had before, which stay with the user.
    others: Vec<String>,
}

impl SecondSeat {
    /// `None` where there can be no second seat.
    pub async fn enter(app: &App, all: &[App]) -> Result<Option<Self>> {
        let Some(Compositor::Sway(sway)) = hideaway::compositor() else { return Ok(None) };
        let (app, all) = (app.clone(), all.to_vec());
        let entered = tokio::task::spawn_blocking(move || Self::set_up(sway, &app, &all)).await;
        entered.context("could not start")?.map(Some)
    }

    fn set_up(sway: Sway, app: &App, all: &[App]) -> Result<Self> {
        // It stays for as long as Sway runs, and does nothing without a hand on it.
        let since = second_seat(&sway)?;
        let compositor = Compositor::Sway(sway);
        let open = compositor.windows();
        let theirs: Vec<_> = open.iter().filter(|window| apps::same_app(&app.id, &window.app_id, all)).collect();
        let window = theirs.iter().rev().find(|window| window.visible).or(theirs.last());
        let window = window.ok_or_else(|| {
            failed(format!("{} is not open. Open it on the whole screen first, then come back", app.name))
        })?;
        let pid = window.pid.ok_or_else(|| failed("its window cannot be told from others"))?;
        if is_built_on_chromium(pid) {
            return Err(failed(format!("{} does not take part in this", app.name)));
        }
        if !hears_of_new_seats(pid) && since.is_some_and(|since| started(pid).is_none_or(|started| started < since)) {
            return Err(failed(format!(
                "{} was opened before there was a pointer for you, so it would not notice you. If the user closes it and \
                 opens it again, it works. It always does if the line \"seat {SEAT} fallback false\" is in Sway's \
                 configuration, which you can say in the note",
                app.name
            )));
        }
        let others = theirs.iter().filter(|other| other.id != window.id).map(|other| other.id.clone()).collect();
        let id = window.id.clone();
        let mut hideaway = Hideaway::new(compositor)?;
        hideaway.add(&id)?;
        let takeover = Arc::new(Takeover::default());
        let wayland = Arc::new(Wayland::connect_as(takeover.clone(), false, Some(SEAT))?);
        Ok(Self {
            app: WindowInfo { app_id: app.id.clone(), app_name: app.name.clone(), ..WindowInfo::default() },
            pid,
            input: VirtualInput::new(wayland.clone(), takeover),
            wayland,
            accessibility: Accessibility::default(),
            capture: Mutex::default(),
            hideaway: Arc::new(Mutex::new(hideaway)),
            others,
        })
    }

    fn output(&self) -> Option<Output> {
        let name = self.hideaway.lock().unwrap().display.clone();
        self.wayland.outputs().into_iter().find(|output| output.name == name)
    }

    /// Its windows that are out of the user's sight, from the bottom to the top. A dialog it opens is taken
    /// there as well. Any other window may be one that the user has just opened for themselves.
    fn windows(&self) -> Vec<Window> {
        let Some(display) = self.output().map(|output| output.bounds) else { return Vec::new() };
        let mut hideaway = self.hideaway.lock().unwrap();
        let theirs = |hideaway: &Hideaway| {
            let windows = hideaway.compositor.windows().into_iter();
            windows.filter(|window| window.pid == Some(self.pid) && !self.others.contains(&window.id))
        };
        let is_there = |window: &Window| display.contains(window.outer.center());
        let missing: Vec<_> = theirs(&hideaway).filter(|window| !is_there(window)).collect();
        for window in &missing {
            let Compositor::Sway(sway) = &hideaway.compositor else { continue };
            if sway.is_floating(&window.id) {
                let _ = hideaway.add(&window.id);
            }
        }
        theirs(&hideaway).filter(is_there).collect()
    }

    fn top(&self) -> Option<Window> {
        self.windows().into_iter().rfind(|window| window.visible)
    }

    fn end(&self) -> freesky_api::platform::PlatformError {
        lost(format!("its window was closed. {} may still be running", self.app.app_name))
    }

    /// A new seat begins where the user is. What it types must never land there.
    async fn has_the_keyboard(&self) -> Result<()> {
        let is_there = || {
            let windows = self.windows();
            let hideaway = self.hideaway.lock().unwrap();
            let Compositor::Sway(sway) = &hideaway.compositor else { return false };
            sway.focus_of(SEAT).is_some_and(|focus| windows.iter().any(|window| window.id == focus))
        };
        if is_there() {
            return Ok(());
        }
        // A pointer that comes into a window gives it the keyboard, unless the user has switched that off.
        let window = self.top().ok_or_else(|| self.end())?;
        let middle = window.content.center();
        for step in [-1.0, 0.0] {
            self.input.perform(InputEvent::PointerMove { to: Point::new(middle.x + step, middle.y) }).await?;
        }
        let until = Instant::now() + Duration::from_millis(300);
        while Instant::now() < until {
            if is_there() {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        Err(failed("nothing in this window has the keyboard yet. Click the place where it should go first"))
    }
}

/// Makes the seat if there is none. The answer says since when there is one, `None` if since the beginning.
fn second_seat(sway: &Sway) -> Result<Option<SystemTime>> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_default();
    let session = std::env::var_os("SWAYSOCK").map(PathBuf::from);
    let session = session.as_deref().and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned();
    let note = runtime.join(format!("freesky-seat-{session}"));
    if !sway.seats().iter().any(|name| name == SEAT) {
        sway.command(&format!("seat {SEAT} fallback false"))?;
        std::fs::write(&note, "").context("could not write")?;
    }
    Ok(std::fs::metadata(&note).and_then(|note| note.modified()).ok())
}

/// Qt does.
fn hears_of_new_seats(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/maps")).is_ok_and(|maps| maps.contains("WaylandClient.so"))
}

fn started(pid: u32) -> Option<SystemTime> {
    std::fs::metadata(format!("/proc/{pid}")).ok()?.modified().ok()
}

/// Such programs bring their own data files.
fn is_built_on_chromium(pid: u32) -> bool {
    let program = std::fs::read_link(format!("/proc/{pid}/exe")).ok();
    let folder = program.as_deref().and_then(Path::parent);
    folder.is_some_and(|folder| ["chrome_100_percent.pak", "icudtl.dat"].iter().any(|file| folder.join(file).exists()))
}

struct View {
    wayland: Arc<Wayland>,
    id: u32,
}

impl Scene for View {
    fn output(&self, id: u32) -> Option<Output> {
        self.wayland.outputs().into_iter().find(|output| output.id == id && id == self.id)
    }

    fn shows(&self, id: u32) -> bool {
        id == self.id
    }

    fn excluded(&self) -> Option<Vec<Rect>> {
        Some(Vec::new())
    }

    fn cursor(&self) -> Option<Point> {
        None
    }
}

#[async_trait]
impl Room for SecondSeat {
    async fn displays(&self) -> Result<Vec<DisplayInfo>> {
        self.top().ok_or_else(|| self.end())?;
        let output = self.output().ok_or_else(|| self.end())?;
        let name = Some(output.name.clone());
        Ok(layout::displays(&[output], name.as_deref()))
    }

    async fn start_capture(&self, max_fps: u32) -> Result<mpsc::Receiver<Frame>> {
        self.top().ok_or_else(|| self.end())?;
        // So that the first answers before a click come as quickly as the later ones.
        let accessibility = self.accessibility.clone();
        tokio::spawn(async move { accessibility.warm().await });
        let until = Instant::now() + PATIENCE;
        let output = loop {
            match self.output() {
                Some(output) => break output,
                None if Instant::now() > until => return Err(self.end()),
                None => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        };
        drop(self.capture.lock().unwrap().take());
        self.input.prepare().await?;
        let (sink, receiver) = FrameSink::channel();
        let view = View { wayland: self.wayland.clone(), id: output.id };
        *self.capture.lock().unwrap() = Some(Capture::start(view, sink, max_fps)?);
        Ok(receiver)
    }

    async fn pause_capture(&self) {
        let capture = self.capture.lock().unwrap().take();
        let _ = tokio::task::spawn_blocking(move || drop(capture)).await;
    }

    async fn input(&self, event: InputEvent) -> Result<()> {
        if matches!(event, InputEvent::Key { down: true, .. } | InputEvent::Text { .. }) {
            self.has_the_keyboard().await?;
        } else {
            self.top().ok_or_else(|| self.end())?;
        }
        self.input.perform(event).await
    }

    async fn release_all(&self) {
        self.input.release_all().await;
    }

    async fn window(&self) -> Option<WindowInfo> {
        let window = self.top()?;
        Some(WindowInfo { title: window.title, bounds: Some(window.outer), ..self.app.clone() })
    }

    async fn element_at(&self, at: Point) -> Option<Element> {
        let windows = self.windows();
        let (window, covered) = windows::at(&windows, at)?;
        let origin = Point::new(window.content.x, window.content.y);
        let front = self.accessibility.window(window).await?;
        let _urgent = self.accessibility.hurry();
        self.accessibility.at(&front, origin, at, covered).await
    }

    async fn focused_element(&self) -> Option<Element> {
        let window = self.top()?;
        let front = self.accessibility.window(&window).await?;
        self.accessibility.focused(&front, Some(Point::new(window.content.x, window.content.y))).await
    }

    async fn notes(&self) -> Option<String> {
        None
    }

    async fn leave(&self) {
        self.release_all().await;
        self.pause_capture().await;
    }
}
