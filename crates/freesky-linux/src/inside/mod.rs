//! The whole computer, or one application on it, see [`Platform::work_inside`].
//!
//! No Wayland desktop lets a program click into a window that lies behind others. But browsers of the
//! Chromium family have a way in of their own, and Sway can have a second pointer and a second keyboard.

mod doors;
mod hideaway;
mod keys;
mod link;
mod page;
mod seat;

use std::{
    sync::{Arc, RwLock},
    time::Duration,
};

use async_trait::async_trait;
use freesky_api::{
    DisplayInfo, Frame, Point,
    platform::{
        Capabilities, CaptureOptions, Element, HumanActivity, InputEvent, Permission, PermissionStatus, Platform,
        WindowInfo,
    },
};
use tokio::sync::{Mutex, broadcast, mpsc};

use self::{doors::Door, hideaway::Hideaway, link::Link, page::Page, seat::SecondSeat};
use crate::{
    apps::{self, App},
    error::{Context, Result, failed},
    platform::LinuxPlatform,
    portal::share::Share,
    windows::Window,
};

/// One application, as if there were nothing else.
#[async_trait]
trait Room: Send + Sync {
    async fn displays(&self) -> Result<Vec<DisplayInfo>>;
    async fn start_capture(&self, max_fps: u32) -> Result<mpsc::Receiver<Frame>>;
    async fn pause_capture(&self);
    async fn input(&self, event: InputEvent) -> Result<()>;
    async fn release_all(&self);
    async fn window(&self) -> Option<WindowInfo>;
    async fn element_at(&self, at: Point) -> Option<Element>;
    async fn focused_element(&self) -> Option<Element>;
    /// What the picture does not show.
    async fn notes(&self) -> Option<String>;
    async fn leave(&self);
}

/// Everything FreeSky needs from Linux, wherever the agent works.
pub struct LinuxComputer {
    app_id: String,
    whole: LinuxPlatform,
    room: RwLock<Option<Arc<dyn Room>>>,
    /// Stays between two visits, so that the user need not agree again.
    browser: Mutex<Option<Browser>>,
    /// The application's window is out of sight only while the agent is in it.
    hidden: Mutex<Option<Hideaway>>,
}

/// A browser that has let us in.
struct Browser {
    door: Door,
    page: Arc<Page>,
    /// A window that others cover is only drawn while somebody records it. `None` if the user did not want
    /// to share it: then it works as long as they can see it.
    share: Option<Share>,
}

impl LinuxComputer {
    /// See [`LinuxPlatform::connect`].
    pub async fn connect(app_id: &str) -> Result<Self> {
        let whole = LinuxPlatform::connect(app_id).await?;
        let (browser, hidden) = (Mutex::default(), Mutex::default());
        Ok(Self { app_id: app_id.into(), whole, room: RwLock::default(), browser, hidden })
    }

    fn room(&self) -> Option<Arc<dyn Room>> {
        self.room.read().unwrap().clone()
    }

    async fn enter_browser(&self, app: &App, apps: &[App], door: Door) -> Result<Arc<Page>> {
        let mut browser = self.browser.lock().await;
        browser.take_if(|browser| browser.door != door || !browser.page.is_usable());
        match &*browser {
            Some(browser) => browser.page.begin().await?,
            None => {
                let (link, news) = Link::connect(door.port, &door.path).await?;
                let window = WindowInfo { app_id: app.id.clone(), app_name: app.name.clone(), ..WindowInfo::default() };
                // Kept before anything is opened, so that whatever happens it can be left again.
                let page = Arc::new(Page::new(Arc::new(link), window, news));
                let kept = browser.insert(Browser { door, page, share: None });
                kept.page.begin().await?;
            }
        }
        let browser = browser.as_mut().expect("just put there");
        if let Some(hideaway) = hideaway::compositor() {
            let (app, apps) = (app.clone(), apps.to_vec());
            // The browser puts its own name after that of the page.
            let is_it = move |window: &Window| {
                window.title.starts_with(page::TITLE) && apps::same_app(&app.id, &window.app_id, &apps)
            };
            let hidden = tokio::task::spawn_blocking(move || Hideaway::take_in(hideaway, is_it));
            // Where that fails the window stays where it is, and is drawn as long as it can be seen.
            *self.hidden.lock().await = hidden.await.context("could not make a display")?.ok();
        } else if browser.share.as_ref().is_none_or(Share::has_ended) {
            browser.share = Share::ask(&self.app_id).await.ok();
        }
        browser.page.measure().await?;
        Ok(browser.page.clone())
    }

    async fn find_room(&self, name: &str) -> Result<(Arc<dyn Room>, WindowInfo)> {
        let (apps, doors) = tokio::task::spawn_blocking(|| (apps::installed(), doors::open()))
            .await
            .context("could not look for applications")?;
        let app = match apps::find(&apps, name) {
            Some(app) => app,
            // "The browser" is the one the user has chosen, or else the one that is open.
            None if name.to_lowercase().contains("browser") => {
                let chosen = self.whole.default_browser().await;
                let chosen = chosen.and_then(|name| apps::find(&apps, &name));
                let open = apps.iter().find(|app| doors.iter().any(|door| door.belongs_to(app)));
                chosen.or(open).ok_or_else(|| failed("no browser lets you in. Name the one you mean"))?
            }
            None => {
                let similar = apps::similar(&apps, name).join(", ");
                return Err(failed(format!("no application called {name} is installed. Similar names: {similar}")));
            }
        };
        let window = WindowInfo { app_id: app.id.clone(), app_name: app.name.clone(), ..WindowInfo::default() };
        if doors::is_of_the_family(app) {
            let door = doors.into_iter().find(|door| door.belongs_to(app)).ok_or_else(|| {
                failed(format!(
                    "{} is not open, or does not let you in. The user can allow it once, in {0}, at \
                     chrome://inspect/#remote-debugging. If you finish without it, tell them so in the note",
                    app.name
                ))
            })?;
            return Ok((self.enter_browser(app, &apps, door).await?, window));
        }
        if let Some(seat) = SecondSeat::enter(app, &apps).await? {
            return Ok((Arc::new(seat), window));
        }
        Err(failed(format!(
            "on this desktop you can only work inside a browser such as Chrome or Chromium, and {} is not one",
            app.name
        )))
    }
}

#[async_trait]
impl Platform for LinuxComputer {
    fn capabilities(&self) -> Capabilities {
        Capabilities { inside_apps: true, ..self.whole.capabilities() }
    }

    async fn permission(&self, permission: Permission) -> PermissionStatus {
        self.whole.permission(permission).await
    }

    async fn request_permission(&self, permission: Permission) -> Result<PermissionStatus> {
        self.whole.request_permission(permission).await
    }

    async fn displays(&self) -> Result<Vec<DisplayInfo>> {
        match self.room() {
            Some(room) => room.displays().await,
            None => self.whole.displays().await,
        }
    }

    async fn start_capture(&self, options: CaptureOptions) -> Result<mpsc::Receiver<Frame>> {
        match self.room() {
            Some(room) => room.start_capture(options.max_fps).await,
            None => self.whole.start_capture(options).await,
        }
    }

    async fn stop_capture(&self) {
        if let Some(room) = self.room() {
            room.pause_capture().await;
        }
        // The portal keeps the user's screen open for as long as the session may need it.
        self.whole.stop_capture().await;
    }

    async fn pause_capture(&self) {
        match self.room() {
            Some(room) => room.pause_capture().await,
            None => self.whole.pause_capture().await,
        }
    }

    async fn input(&self, event: InputEvent) -> Result<()> {
        match self.room() {
            Some(room) => room.input(event).await,
            None => self.whole.input(event).await,
        }
    }

    async fn release_all(&self) {
        match self.room() {
            Some(room) => room.release_all().await,
            None => self.whole.release_all().await,
        }
    }

    fn human_activity(&self) -> broadcast::Receiver<HumanActivity> {
        self.whole.human_activity()
    }

    async fn active_window(&self) -> Option<WindowInfo> {
        match self.room() {
            Some(room) => room.window().await,
            None => self.whole.active_window().await,
        }
    }

    async fn window_at(&self, at: Point) -> Option<WindowInfo> {
        match self.room() {
            Some(room) => room.window().await,
            None => self.whole.window_at(at).await,
        }
    }

    async fn element_at(&self, at: Point) -> Option<Element> {
        match self.room() {
            Some(room) => {
                // A page answers later than a desktop, and the core waits this long. Without an answer nobody knows
                // what a click would do.
                tokio::time::timeout(Duration::from_millis(145), room.element_at(at)).await.ok()?
            }
            None => self.whole.element_at(at).await,
        }
    }

    async fn focused_element(&self) -> Option<Element> {
        match self.room() {
            Some(room) => room.focused_element().await,
            None => self.whole.focused_element().await,
        }
    }

    async fn elements(&self, limit: usize) -> Vec<Element> {
        match self.room() {
            Some(_) => Vec::new(),
            None => self.whole.elements(limit).await,
        }
    }

    async fn in_sight(&self, limit: usize) -> Vec<(WindowInfo, Vec<Element>)> {
        match self.room() {
            Some(_) => Vec::new(),
            None => self.whole.in_sight(limit).await,
        }
    }

    async fn open_app(&self, name: &str) -> Result<()> {
        self.whole.open_app(name).await
    }

    async fn default_browser(&self) -> Option<String> {
        self.whole.default_browser().await
    }

    async fn work_inside(&self, app: &str) -> Result<WindowInfo> {
        match self.find_room(app).await {
            Ok((room, window)) => {
                *self.room.write().unwrap() = Some(room);
                Ok(window)
            }
            Err(error) => {
                self.leave_app().await;
                Err(error)
            }
        }
    }

    async fn leave_app(&self) {
        let room = self.room.write().unwrap().take();
        if let Some(room) = room {
            room.leave().await;
            // Its window goes back when the last one lets go of it, which waits for the compositor.
            let _ = tokio::task::spawn_blocking(move || drop(room)).await;
        }
        // Also if it was on its way in and got no further.
        let page = self.browser.lock().await.as_ref().map(|browser| browser.page.clone());
        if let Some(page) = page {
            page.leave().await;
        }
        self.bring_back().await;
    }

    async fn app_notes(&self) -> Option<String> {
        self.room()?.notes().await
    }

    async fn forget_apps(&self) {
        *self.browser.lock().await = None;
    }
}

impl LinuxComputer {
    /// Puts the application's window back where the user had it.
    async fn bring_back(&self) {
        let hidden = self.hidden.lock().await.take();
        let _ = tokio::task::spawn_blocking(move || drop(hidden)).await;
    }
}
