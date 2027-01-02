//! Names and positions of controls, from AT-SPI.
//!
//! Applications answer one question at a time, half a millisecond each if they are idle,
//! so what is asked is chosen with care. Nothing is ever answered from memory except
//! which control has the focus, and that is dropped with the first event that says
//! otherwise.

use std::{
    collections::{HashMap, HashSet},
    fs,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use atspi::{
    AccessibilityConnection, CoordType, ObjectRefOwned, RelationType, Role, State, StateSet,
    proxy::{accessible::ObjectRefExt, application::ApplicationProxy, component::ComponentProxy, text::TextProxy},
    zbus::{self, proxy::CacheProperties},
};
use freesky_api::{Point, Rect, platform::Element};
use futures_util::{StreamExt, future::join_all, stream::FuturesUnordered};
use tokio::time::timeout;

use crate::{
    error::{Result, failed},
    news::{AppNews, Chain, Focus, News},
    windows::Window,
};

const LOOK_UP: Duration = Duration::from_millis(300);
const LIST: Duration = Duration::from_millis(1500);
/// No single control is worth a search through an endless list.
const MOST_VISITED: usize = 3000;
/// From a control to its window. Deeper than any real interface.
const MOST_LEVELS: usize = 40;

#[derive(Clone, Default)]
pub struct Accessibility {
    connection: Arc<tokio::sync::Mutex<Connection>>,
    urgent: Arc<AtomicUsize>,
}

#[derive(Default)]
struct Connection {
    tree: Option<Tree>,
    tried: Option<Instant>,
}

#[derive(Clone)]
struct Tree {
    connection: AccessibilityConnection,
    bus: zbus::Connection,
    news: News,
    active: Arc<Mutex<Option<Front>>>,
    /// Compositor windows we have matched before, by their id and title.
    known: Arc<Mutex<HashMap<(String, String), Front>>>,
    pids: Arc<Mutex<HashMap<String, u32>>>,
    toolkits: Arc<Mutex<HashMap<String, Toolkit>>>,
    /// Role and parent of controls. Neither changes while a control exists, and whatever
    /// is answered in the end is asked again.
    links: Arc<Mutex<HashMap<ObjectRefOwned, Link>>>,
    /// What GNOME Shell keeps its windows in.
    window_group: Arc<Mutex<Option<ObjectRefOwned>>>,
    /// And which of the things in there are windows.
    on_stage: Arc<Mutex<HashMap<ObjectRefOwned, bool>>>,
    finding: Arc<tokio::sync::Mutex<()>>,
    searching: Arc<Mutex<HashSet<ObjectRefOwned>>>,
    urgent: Arc<AtomicUsize>,
}

#[derive(Debug, Clone)]
struct Link {
    role: Role,
    parent: Option<ObjectRefOwned>,
}

/// How a toolkit treats what opens on top of a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Toolkit {
    /// Part of the window's own tree, with positions in that window.
    Gtk4,
    /// Windows of their own, whose position on the desktop nobody knows.
    Other,
}

/// A top-level window as its application describes it.
#[derive(Debug, Clone)]
pub struct Front {
    node: ObjectRefOwned,
    pub title: String,
    pub app_name: String,
    pub pid: Option<u32>,
    pub size: (f64, f64),
}

/// Applications answer one question at a time, in order. While somebody waits for an
/// answer with a deadline, longer searches hold their questions back.
pub struct Urgent(Arc<AtomicUsize>);

impl Drop for Urgent {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Accessibility {
    pub async fn enabled() -> bool {
        atspi::connection::read_session_accessibility().await.unwrap_or(false)
    }

    /// Qt, Firefox and Chromium describe themselves only once this is on.
    pub async fn enable() -> Result<()> {
        let done = atspi::connection::set_session_accessibility(true).await;
        done.map_err(|_| failed("accessibility could not be turned on. Is at-spi2-core installed?"))
    }

    async fn tree(&self) -> Option<Tree> {
        if let Ok(connection) = self.connection.try_lock()
            && let Some(tree) = connection.tree.as_ref().filter(|tree| tree.news.is_alive())
        {
            return Some(tree.clone());
        }
        // Whoever asks may have to give up before this is done, and then it still has to
        // be done for the next one.
        let this = self.clone();
        tokio::spawn(async move { this.connect().await }).await.ok()?
    }

    async fn connect(&self) -> Option<Tree> {
        let mut connection = self.connection.lock().await;
        if let Some(tree) = connection.tree.as_ref().filter(|tree| tree.news.is_alive()) {
            return Some(tree.clone());
        }
        // The bus is started on demand and may also go away. Without it, not every
        // question should wait for another attempt.
        if connection.tried.is_some_and(|tried| tried.elapsed() < Duration::from_secs(1)) {
            return None;
        }
        connection.tried = Some(Instant::now());
        connection.tree = Tree::connect(self.urgent.clone()).await;
        connection.tree.clone()
    }

    /// Everything else waits until this is dropped.
    pub fn hurry(&self) -> Urgent {
        self.urgent.fetch_add(1, Ordering::SeqCst);
        Urgent(self.urgent.clone())
    }

    /// Gets to know the applications before the first answer is needed in a hurry.
    pub async fn warm(&self) {
        let Some(tree) = self.tree().await else { return };
        let _ = timeout(LIST, tree.stage()).await;
        if let Some(front) = tree.active().await {
            let _ = timeout(LIST, tree.focused_node(&front)).await;
        }
    }

    /// The control at a place inside a window. `origin` is where the window's content
    /// starts on the desktop. `None` whenever it is not certain what is on top there.
    /// Takes as long as the application does: the caller has to set the limit.
    /// `covered` is what the compositor knows about a popup being there.
    pub async fn at(&self, window: &Front, origin: Point, at: Point, covered: bool) -> Option<Element> {
        let tree = self.tree().await?;
        let app = window.node.name_as_str()?;
        loop {
            let before = tree.news.of(app).await?;
            let found = tree.element_at(window, &before, origin, at, covered).await;
            // An application says that something opened before it answers a later
            // question, so without news in between, the answer still holds.
            if tree.news.of(app).await?.count == before.count {
                return found;
            }
        }
    }

    pub async fn focused(&self, front: &Front, origin: Option<Point>) -> Option<Element> {
        let tree = self.tree().await?;
        let look = async {
            tree.give_way().await;
            let node = tree.focused_node(front).await?;
            tree.give_way().await;
            let mut element = tree.whole_control(node, origin).await?;
            // The text inside a field may have the focus instead of the field.
            element.focused = true;
            Some(element)
        };
        timeout(LOOK_UP, look).await.ok()?
    }

    pub async fn list(&self, window: &Front, origin: Option<Point>, limit: usize) -> Vec<Element> {
        let Some(tree) = self.tree().await else { return Vec::new() };
        let found = Mutex::new(Vec::new());
        // Whatever was found in time is better than nothing.
        let _ = timeout(LIST, tree.actionable(&window.node, origin, limit, &found)).await;
        found.into_inner().unwrap()
    }

    /// The window that has the keyboard, according to the applications.
    pub async fn active_window(&self) -> Option<Front> {
        let tree = self.tree().await?;
        timeout(LOOK_UP, tree.active()).await.ok()?
    }

    /// Where GNOME Shell has drawn its windows, from the bottom to the top. Menus are
    /// among them, and shadows are included. Empty if it does not say.
    pub async fn stage(&self) -> Vec<Rect> {
        let Some(tree) = self.tree().await else { return Vec::new() };
        timeout(LOOK_UP, tree.stage()).await.ok().flatten().unwrap_or_default()
    }

    /// Whether any of these processes has a window that is not hidden.
    pub async fn is_showing(&self, pids: &HashSet<u32>) -> bool {
        let look = async {
            let tree = self.tree().await?;
            let windows = tree.windows(Some(pids)).await;
            let states = join_all(windows.iter().map(|window| tree.states(&window.node))).await;
            Some(
                states
                    .into_iter()
                    .flatten()
                    .any(|states| states.contains(State::Showing) && !states.contains(State::Iconified)),
            )
        };
        // One that does not answer might well be on the screen.
        timeout(LOOK_UP, look).await.unwrap_or(Some(true)).unwrap_or(false)
    }

    /// The accessible side of a window the compositor told us about. `None` if several
    /// could be meant.
    pub async fn window(&self, window: &Window) -> Option<Front> {
        let tree = self.tree().await?;
        let key = (window.id.clone(), window.title.clone());
        let known = tree.known.lock().unwrap().get(&key).cloned();
        if known.is_some() {
            return known;
        }
        // Also finished for the next one if this one gives up.
        let window = window.clone();
        tokio::spawn(async move { tree.match_window(&window, key).await }).await.ok()?
    }

    /// Has the next question look a window up again, because it did not answer.
    pub async fn forget(&self, front: &Front) {
        if let Some(tree) = self.tree().await {
            tree.known.lock().unwrap().retain(|_, known| known.node != front.node);
        }
    }

    /// Whether the control with the keyboard is a terminal, where Ctrl+V does not paste.
    pub async fn in_terminal(&self) -> bool {
        let look = async {
            let tree = self.tree().await?;
            let node = tree.focused_node(&tree.active().await?).await?;
            let role = node.as_accessible_proxy(&tree.bus).await.ok()?.get_role().await.ok()?;
            Some(role == Role::Terminal)
        };
        timeout(Duration::from_millis(50), look).await.ok().flatten().unwrap_or(false)
    }
}

/// The one of an application's windows that the compositor means.
fn which<'a>(found: &'a [Front], window: &Window) -> Option<&'a Front> {
    let only = |matching: Vec<&'a Front>| if let [front] = matching[..] { Some(front) } else { None };
    let size = (window.content.w, window.content.h);
    let same_size = |front: &&Front| (front.size.0 - size.0).abs() <= 2.0 && (front.size.1 - size.1).abs() <= 2.0;
    let titled: Vec<_> = found.iter().filter(|front| front.title == window.title).collect();
    match titled.len() {
        0 => only(found.iter().collect()).or_else(|| only(found.iter().filter(same_size).collect())),
        1 => only(titled),
        _ => only(titled.into_iter().filter(same_size).collect()),
    }
}

impl Tree {
    async fn connect(urgent: Arc<AtomicUsize>) -> Option<Self> {
        let connection = AccessibilityConnection::new().await.ok()?;
        let bus = connection.connection().clone();
        let news = News::follow(&bus).await?;
        let tree = Self {
            connection,
            bus,
            news,
            active: Arc::default(),
            known: Arc::default(),
            pids: Arc::default(),
            toolkits: Arc::default(),
            links: Arc::default(),
            window_group: Arc::default(),
            on_stage: Arc::default(),
            finding: Arc::default(),
            searching: Arc::default(),
            urgent,
        };
        tokio::spawn(tree.clone().keep_ready());
        Some(tree)
    }

    /// Finds out what is open as soon as the focus has moved, because the next question
    /// about it will be in a hurry.
    async fn keep_ready(mut self) {
        while let Some(app) = self.news.moved().await {
            // What opens takes the focus first and its place a moment later.
            for wait in [30, 120] {
                tokio::time::sleep(Duration::from_millis(wait)).await;
                self.give_way().await;
                let Some(news) = self.news.of(&app).await else { return };
                if self.toolkit(&app).await == Some(Toolkit::Gtk4)
                    && let Some(focus) = &news.focus
                    && let Some(chain) = self.chain(focus).await
                    && let Some((top, _)) = chain.last()
                {
                    self.popups(top, &news).await;
                }
            }
        }
    }

    async fn link(&self, node: &ObjectRefOwned) -> Option<Link> {
        if let Some(link) = self.links.lock().unwrap().get(node) {
            return Some(link.clone());
        }
        let proxy = node.as_accessible_proxy(&self.bus).await.ok()?;
        let (role, parent) = tokio::join!(proxy.get_role(), proxy.parent());
        let role = role.ok()?;
        // Above the application there is only the registry, and above that an object
        // without a name. The bus throws out whoever sends something there.
        let is_top = matches!(role, Role::Application | Role::DesktopFrame);
        let link = Link { role, parent: parent.ok().filter(|parent| !is_top && is_real(parent)) };
        // One that is not part of anything yet soon will be.
        if link.parent.is_some() && link.role != Role::Invalid {
            let mut links = self.links.lock().unwrap();
            if links.len() > 10_000 {
                links.clear();
            }
            links.insert(node.clone(), link.clone());
        }
        Some(link)
    }

    async fn match_window(&self, window: &Window, key: (String, String)) -> Option<Front> {
        let mut found = match window.pid {
            Some(pid) => self.windows(Some(&HashSet::from([pid]))).await,
            None => Vec::new(),
        };
        if found.is_empty() {
            // In a sandbox the process has another number. The title is the next best.
            found = self.windows(None).await;
            found.retain(|front| front.title == window.title);
        }
        let front = which(&found, window)?.clone();
        let mut known = self.known.lock().unwrap();
        if known.len() > 200 {
            known.clear();
        }
        known.insert(key, front.clone());
        Some(front)
    }

    async fn pid(&self, bus_name: &str) -> Option<u32> {
        if let Some(pid) = self.pids.lock().unwrap().get(bus_name) {
            return Some(*pid);
        }
        let dbus = Some("org.freedesktop.DBus");
        let ask = self.bus.call_method(dbus, "/org/freedesktop/DBus", dbus, "GetConnectionUnixProcessID", &(bus_name));
        let pid = ask.await.ok()?.body().deserialize().ok()?;
        self.pids.lock().unwrap().insert(bus_name.to_owned(), pid);
        Some(pid)
    }

    async fn toolkit(&self, bus_name: &str) -> Option<Toolkit> {
        if let Some(toolkit) = self.toolkits.lock().unwrap().get(bus_name) {
            return Some(*toolkit);
        }
        let application = ApplicationProxy::builder(&self.bus).cache_properties(CacheProperties::No);
        let application = application.destination(bus_name.to_owned()).ok()?.build().await.ok()?;
        let (name, version) = tokio::join!(application.toolkit_name(), application.version());
        let is_gtk4 = name.ok()?.eq_ignore_ascii_case("gtk") && version.ok()?.starts_with("4.");
        let toolkit = if is_gtk4 { Toolkit::Gtk4 } else { Toolkit::Other };
        self.toolkits.lock().unwrap().insert(bus_name.to_owned(), toolkit);
        Some(toolkit)
    }

    async fn children(&self, node: &ObjectRefOwned) -> Vec<ObjectRefOwned> {
        let ask = async { node.as_accessible_proxy(&self.bus).await.ok()?.get_children().await.ok() };
        ask.await.unwrap_or_default().into_iter().filter(is_real).collect()
    }

    async fn stage(&self) -> Option<Vec<Rect>> {
        let group = self.window_group().await?;
        let children = self.children(&group).await;
        let windows = join_all(children.iter().map(async |node| {
            let known = self.on_stage.lock().unwrap().get(node).copied();
            let is_window = async {
                if let Some(known) = known {
                    return Some(known);
                }
                // The other thing in there is the background.
                let name = node.as_accessible_proxy(&self.bus).await.ok()?.name().await.ok()?;
                let is_window = name.ends_with("window");
                self.on_stage.lock().unwrap().insert(node.clone(), is_window);
                Some(is_window)
            };
            let (is_window, area) = tokio::join!(is_window, self.extents_on_screen(node));
            area.filter(|_| is_window == Some(true))
        }));
        let windows: Vec<_> = windows.await.into_iter().flatten().collect();
        if windows.is_empty() {
            *self.window_group.lock().unwrap() = None;
        }
        self.on_stage.lock().unwrap().retain(|node, _| children.contains(node));
        Some(windows)
    }

    async fn window_group(&self) -> Option<ObjectRefOwned> {
        if let Some(group) = self.window_group.lock().unwrap().clone() {
            return Some(group);
        }
        // Finding it takes longer than anybody here may wait, so it goes on without them.
        let tree = self.clone();
        let find = tokio::spawn(async move {
            let _one_at_a_time = tree.finding.lock().await;
            let known = tree.window_group.lock().unwrap().clone();
            if known.is_some() {
                return known;
            }
            let found = tree.find_window_group().await;
            tree.window_group.lock().unwrap().clone_from(&found);
            found
        });
        find.await.ok()?
    }

    async fn find_window_group(&self) -> Option<ObjectRefOwned> {
        for app in self.apps().await {
            if app.as_accessible_proxy(&self.bus).await.ok()?.name().await.ok()? != "gnome-shell" {
                continue;
            }
            let mut level = vec![app];
            for _ in 0..4 {
                level = join_all(level.iter().map(|node| self.children(node))).await.into_iter().flatten().collect();
                for node in &level {
                    if node
                        .as_accessible_proxy(&self.bus)
                        .await
                        .ok()?
                        .name()
                        .await
                        .is_ok_and(|name| name == "Window group")
                    {
                        return Some(node.clone());
                    }
                }
            }
        }
        None
    }

    async fn extents_on_screen(&self, node: &ObjectRefOwned) -> Option<Rect> {
        let (x, y, w, h) = self.component(node).await?.get_extents(CoordType::Screen).await.ok()?;
        (w > 0 && h > 0).then(|| Rect::new(x.into(), y.into(), w.into(), h.into()))
    }

    async fn states(&self, node: &ObjectRefOwned) -> Option<StateSet> {
        node.as_accessible_proxy(&self.bus).await.ok()?.get_state().await.ok()
    }

    async fn active(&self) -> Option<Front> {
        // Usually it is still the same one, and then nobody else has to be asked.
        let last = self.active.lock().unwrap().clone();
        if let Some(last) = last {
            let front = self.front(last.node.clone(), &last.app_name, last.pid);
            let (states, front) = tokio::join!(self.states(&last.node), front);
            if front.is_some() && states.is_some_and(|states| states.contains(State::Active)) {
                return front;
            }
        }
        let is_active = async |app: ObjectRefOwned| {
            for window in self.children(&app).await {
                let Some(states) = self.states(&window).await else { continue };
                if states.contains(State::Active) {
                    let name = app.as_accessible_proxy(&self.bus).await.ok()?.name().await.unwrap_or_default();
                    let pid = self.pid(app.name_as_str()?).await;
                    // The menu of an older toolkit is an active window as well.
                    if let Some(front) = self.front(window, &name, pid).await {
                        return Some(front);
                    }
                }
            }
            None
        };
        // The first that says yes: some applications are slow to say no.
        let mut answers: FuturesUnordered<_> = self.apps().await.into_iter().map(is_active).collect();
        while let Some(answer) = answers.next().await {
            if answer.is_some() {
                self.active.lock().unwrap().clone_from(&answer);
                return answer;
            }
        }
        None
    }

    async fn apps(&self) -> Vec<ObjectRefOwned> {
        let list = async { self.connection.root_accessible_on_registry().await.ok()?.get_children().await.ok() };
        let mut apps = list.await.unwrap_or_default();
        apps.retain(is_real);
        apps
    }

    /// Top-level windows, of some processes or of all.
    async fn windows(&self, pids: Option<&HashSet<u32>>) -> Vec<Front> {
        let apps = self.apps().await;
        let of_app = async |app: &ObjectRefOwned| {
            let own = self.pid(app.name_as_str()?).await;
            if pids.is_some_and(|pids| own.is_none_or(|own| !pids.contains(&own))) {
                return None;
            }
            // One application that hangs must not hide all the others.
            let look = async {
                let app_name = app.as_accessible_proxy(&self.bus).await.ok()?.name().await.unwrap_or_default();
                let windows = self.children(app).await;
                let fronts = join_all(windows.into_iter().map(|node| self.front(node, &app_name, own)));
                Some(fronts.await.into_iter().flatten().collect::<Vec<_>>())
            };
            timeout(Duration::from_millis(150), look).await.ok()?
        };
        join_all(apps.iter().map(of_app)).await.into_iter().flatten().flatten().collect()
    }

    /// `None` for what is a window only to the toolkit, such as an open menu.
    async fn front(&self, node: ObjectRefOwned, app: &str, pid: Option<u32>) -> Option<Front> {
        let proxy = node.as_accessible_proxy(&self.bus).await.ok()?;
        let (role, title, area) = tokio::join!(proxy.get_role(), proxy.name(), self.extents(&node));
        let title = title.unwrap_or_default();
        if role.ok()? == Role::Window && title.is_empty() {
            return None;
        }
        let size = area.map_or((0.0, 0.0), |area| (area.w, area.h));
        drop(proxy);
        Some(Front { node, title, app_name: app.to_owned(), pid, size })
    }

    async fn component(&self, node: &ObjectRefOwned) -> Option<ComponentProxy<'static>> {
        let builder = ComponentProxy::builder(&self.bus).cache_properties(CacheProperties::No);
        let builder = builder.destination(node.name()?.clone()).ok()?.path(node.path().clone()).ok()?;
        builder.build().await.ok()
    }

    async fn extents(&self, node: &ObjectRefOwned) -> Option<Rect> {
        let (x, y, w, h) = self.component(node).await?.get_extents(CoordType::Window).await.ok()?;
        (w > 0 && h > 0).then(|| Rect::new(x.into(), y.into(), w.into(), h.into()))
    }

    async fn describe(&self, node: &ObjectRefOwned, origin: Option<Point>) -> Option<(Element, Role, StateSet)> {
        let proxy = node.as_accessible_proxy(&self.bus).await.ok()?;
        let (role, name, states, area) =
            tokio::join!(proxy.get_role(), proxy.name(), proxy.get_state(), self.extents(node));
        let (role, states) = (role.ok()?, states.ok()?);
        let bounds = origin.zip(area).map(|(origin, area)| Rect { x: area.x + origin.x, y: area.y + origin.y, ..area });
        let element = Element {
            role: role_name(role, &states).into(),
            name: name.unwrap_or_default(),
            bounds,
            focused: states.contains(State::Focused),
            enabled: states.contains(State::Enabled) || states.contains(State::Sensitive),
            state: None,
        };
        Some((element, role, states))
    }

    /// Lets questions with a deadline go first.
    async fn give_way(&self) {
        while self.urgent.load(Ordering::SeqCst) > 0 {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    /// The way from the focused control to its window. `None` if it does not lead to one:
    /// a popup that is just opening is not part of anything yet.
    async fn chain<'a>(&self, focus: &'a Focus) -> Option<&'a Chain> {
        let climb = async || {
            let mut chain = Chain::new();
            let mut next = Some(focus.node.clone());
            while let Some(node) = next.take()
                && chain.len() < MOST_LEVELS
            {
                let link = self.link(&node).await.ok_or(())?;
                if link.role == Role::Application {
                    break;
                }
                chain.push((node, link.role));
                next = link.parent;
            }
            let (_, top) = chain.last().ok_or(())?;
            matches!(top, Role::Frame | Role::Dialog | Role::Window | Role::Alert).then_some(chain).ok_or(())
        };
        focus.chain.get_or_try_init(climb).await.ok()
    }

    /// The popups that are open over a window, from the inside out. `None` if that is
    /// uncertain. Every popup takes the keyboard when it opens, so all that are open are
    /// around the focused control.
    async fn popups(&self, window: &ObjectRefOwned, news: &AppNews) -> Option<Vec<ObjectRefOwned>> {
        let Some(focus) = &news.focus else {
            if !news.searched {
                self.search(window);
            }
            return news.searched.then(Vec::new);
        };
        let chain = self.chain(focus).await?;
        // The focus may be in another window of the same application.
        if chain.last().is_some_and(|(top, _)| top != window) {
            return Some(Vec::new());
        }
        let look = async || {
            let areas = join_all(chain.iter().map(|(node, _)| self.extents(node))).await;
            let steps: Vec<_> = chain.iter().map(|(_, role)| *role).zip(areas).collect();
            let open = popups_in(&steps).ok_or(())?;
            // The innermost popup, or the window, has to be able to find the control that
            // has the focus. If it is not, there is something in between: a popup that is
            // neither a menu nor lies outside of what it belongs to.
            let mut open = open;
            if open.is_empty()
                && let Some(popup) = self.unreachable(chain, &steps).await
            {
                open.push(popup);
            }
            let base = open.first().copied().unwrap_or(chain.len() - 1);
            if base > 0 {
                let (index, at) = visible_middle(&steps[..=base]).ok_or(())?;
                let hit = match open.first() {
                    Some(_) => Some(self.hit_in_popup(&chain[base].0, at).await),
                    None => self.hit(&chain[base].0, Toolkit::Gtk4, at).await,
                };
                let hit = hit.ok_or(())?;
                if !self.is_inside(hit, &chain[index].0).await {
                    return Err(());
                }
            }
            Ok(open.into_iter().map(|index| chain[index].0.clone()).collect())
        };
        focus.popups.get_or_try_init(look).await.ok().cloned()
    }

    /// The outermost step on the way to the focused control that the window's own hit
    /// test does not lead into. It lies on something else than the window.
    async fn unreachable(&self, chain: &Chain, steps: &[(Role, Option<Rect>)]) -> Option<usize> {
        let window = chain.len() - 1;
        for index in (0..window).rev() {
            // Only where the step itself can be seen, not one inside of it.
            let Some((shown, middle)) = visible_middle(&steps[index..]) else { continue };
            if shown > 0 {
                continue;
            }
            let hit = self.hit(&chain[window].0, Toolkit::Gtk4, middle).await?;
            if !self.is_inside(hit, &chain[index].0).await {
                return Some(index);
            }
        }
        None
    }

    /// Looks for the focus of an application that has not said anything yet: it may have
    /// started before we did. Too slow for whoever is waiting, but in time for the next.
    fn search(&self, window: &ObjectRefOwned) {
        if !self.searching.lock().unwrap().insert(window.clone()) {
            return;
        }
        let (tree, window) = (self.clone(), window.clone());
        tokio::spawn(async move {
            let _ = timeout(LIST, tree.search_focus(&window)).await;
            tree.searching.lock().unwrap().remove(&window);
        });
    }

    async fn is_inside(&self, node: ObjectRefOwned, around: &ObjectRefOwned) -> bool {
        let mut next = Some(node);
        for _ in 0..MOST_LEVELS {
            let Some(node) = next else { return false };
            if node == *around {
                return true;
            }
            next = self.link(&node).await.and_then(|link| link.parent);
        }
        false
    }

    async fn element_at(
        &self,
        window: &Front,
        news: &AppNews,
        origin: Point,
        at: Point,
        covered: bool,
    ) -> Option<Element> {
        let local = Point::new(at.x - origin.x, at.y - origin.y);
        let toolkit = self.toolkit(window.node.name_as_str()?).await?;
        // Most of the time nothing is open, so the window is asked right away.
        let behind = self.hit(&window.node, toolkit, local);
        let node = if toolkit == Toolkit::Gtk4 {
            let (popups, behind) = tokio::join!(self.popups(&window.node, news), behind);
            let popups = popups?;
            // Where they are is asked every time: menus slide open and move about.
            let areas = join_all(popups.iter().map(|node| self.extents(node))).await;
            let mut inside = None;
            for (popup, area) in popups.iter().zip(areas) {
                // It is open, and if it does not say where, nothing is certain.
                if area?.contains(local) {
                    inside = Some(popup);
                    break;
                }
            }
            if covered && inside.is_none() {
                return None;
            }
            match inside {
                Some(popup) => {
                    let node = self.hit_in_popup(popup, local).await;
                    let element = self.whole_control(node, Some(origin)).await?;
                    return element.bounds.is_some_and(|bounds| well_inside(bounds, at)).then_some(element);
                }
                None => behind?,
            }
        } else if covered {
            return None;
        } else {
            let in_menu = async {
                let chain = match &news.focus {
                    Some(focus) => self.chain(focus).await,
                    None => None,
                };
                chain.is_some_and(|chain| chain.iter().any(|(_, role)| is_menu(*role)))
            };
            let states = join_all(news.floating.iter().map(|node| self.states(node)));
            let (in_menu, states, behind) = tokio::join!(in_menu, states, behind);
            if in_menu || states.into_iter().flatten().any(|states| states.contains(State::Showing)) {
                return None;
            }
            behind?
        };
        // Nothing in the window itself is not worth a name, but a gap in a menu is
        // still the menu and not what lies behind it.
        if node == window.node {
            return None;
        }
        let element = self.whole_control(node, Some(origin)).await?;
        element.bounds.is_none_or(|bounds| bounds.contains(at)).then_some(element)
    }

    async fn hit(&self, inside: &ObjectRefOwned, toolkit: Toolkit, at: Point) -> Option<ObjectRefOwned> {
        let (x, y) = (at.x.floor() as i32, at.y.floor() as i32);
        let mut node = inside.clone();
        for _ in 0..MOST_LEVELS {
            let hit = self.component(&node).await?.get_accessible_at_point(x, y, CoordType::Window).await;
            match hit {
                Ok(next) if is_real(&next) && next != node => node = next,
                Ok(_) => break,
                // The window is gone, or this kind of control cannot be asked.
                Err(_) if node == *inside => return None,
                Err(_) => break,
            }
            // This one goes all the way at once, others one level at a time.
            if toolkit == Toolkit::Gtk4 {
                break;
            }
        }
        Some(node)
    }

    /// What is at a place inside a popup of GTK 4, or the popup itself.
    async fn hit_in_popup(&self, popup: &ObjectRefOwned, at: Point) -> ObjectRefOwned {
        let covers = |area: &Option<Rect>| area.is_some_and(|area| area.contains(at));
        let mut node = popup.clone();
        for level in 0..MOST_LEVELS {
            // GTK answers for the wrong place when the popup itself is asked, and inside of
            // it stops at some levels for no reason, but it saves most of the way.
            if level > 0
                && let Some(next) = self.hit(&node, Toolkit::Gtk4, at).await
                && next != node
                && covers(&self.extents(&next).await)
            {
                node = next;
                continue;
            }
            let children = self.children(&node).await;
            let areas = join_all(children.iter().map(|child| self.extents(child))).await;
            // The last one is drawn on top of the others.
            let Some(index) = areas.iter().rposition(covers) else { break };
            node = children[index].clone();
        }
        node
    }

    /// The label on a button is found first, but the button is what gets clicked.
    async fn whole_control(&self, node: ObjectRefOwned, origin: Option<Point>) -> Option<Element> {
        // Only what decides about going on is asked on the way up.
        let mut way: Vec<(ObjectRefOwned, &'static str)> = Vec::new();
        let mut next = Some(node);
        let mut found = None;
        while let Some(node) = next.take()
            && way.len() < 12
        {
            let Some(Link { role, parent }) = self.link(&node).await else { break };
            // Only text needs its states to be told apart.
            let states =
                if role == Role::Text { self.states(&node).await.unwrap_or_default() } else { StateSet::empty() };
            if matches!(role, Role::Frame | Role::Window | Role::Dialog | Role::Application) {
                break;
            }
            let name = role_name(role, &states);
            way.push((node, name));
            let last = way.len() - 1;
            // Text in a password box, too, belongs to the password box, so one more level
            // decides whether the text stands for itself.
            let inside_text = last > 0 && role_is_text(way[last - 1].1);
            if is_actionable(name) && !(last == 0 && role == Role::Text) {
                let wraps =
                    !inside_text || matches!(name, "password_field" | "text_field" | "combo_box" | "spin_button");
                found = Some(if wraps { last } else { last - 1 });
                break;
            }
            if inside_text {
                found = Some(last - 1);
                break;
            }
            next = parent;
        }
        // Where nothing does anything, it is whatever is there.
        let target = found.unwrap_or(0);
        let (node, _) = way.get(target)?;
        let inner = async {
            // The words on it are what was hit first, if they were.
            let (node, role) = way.first().filter(|_| target > 0)?;
            if *role == "label" { self.text(node, true).await } else { None }
        };
        let (described, inner) = tokio::join!(self.describe(node, origin), inner);
        let (mut element, ..) = described?;
        if element.name.is_empty() && is_actionable(&element.role) {
            element.name = match inner.filter(|name| !name.is_empty()) {
                Some(name) => name,
                None => self.label(node).await.unwrap_or_default(),
            };
        }
        Some(element)
    }

    /// What is written on a control that does not give its own name.
    async fn label(&self, node: &ObjectRefOwned) -> Option<String> {
        let related = async {
            let relations = node.as_accessible_proxy(&self.bus).await.ok()?.get_relation_set().await.ok()?;
            let labels = relations.into_iter().filter(|(kind, _)| *kind == RelationType::LabelledBy);
            Some(labels.flat_map(|(_, labels)| labels).filter(is_real).collect::<Vec<_>>())
        };
        let (related, mut level) = tokio::join!(related, self.children(node));
        for label in related.unwrap_or_default().iter().take(3) {
            // Whatever it is, it is there to be read. Of anything else only the name is
            // asked, never what somebody has typed into it.
            if let Some(text) = self.text(label, true).await.filter(|text| !text.is_empty()) {
                return Some(text);
            }
        }
        for _ in 0..3 {
            level.truncate(8);
            let texts = join_all(level.iter().map(|node| self.text(node, false))).await;
            if let Some(text) = texts.into_iter().flatten().find(|text| !text.is_empty()) {
                return Some(text);
            }
            level = join_all(level.iter().map(|node| self.children(node))).await.into_iter().flatten().collect();
        }
        None
    }

    /// The entry that is selected in a closed list.
    async fn chosen(&self, node: &ObjectRefOwned) -> Option<String> {
        let mut level = self.children(node).await;
        for _ in 0..2 {
            level.truncate(300);
            let looked = join_all(level.iter().map(|entry| async move {
                self.states(entry).await.is_some_and(|states| states.contains(State::Selected)).then_some(entry)
            }));
            if let Some(entry) = looked.await.into_iter().flatten().next() {
                return entry.as_accessible_proxy(&self.bus).await.ok()?.name().await.ok();
            }
            level = self.all_children(&level).await;
        }
        None
    }

    /// What a control is set to, as far as it says so. Password fields are never read.
    async fn setting(&self, node: &ObjectRefOwned, role: &str, states: &StateSet) -> Option<String> {
        if role == "password_field" {
            return None;
        }
        if matches!(role, "text_field" | "text_area" | "combo_box" | "spin_button") {
            let text = async {
                let proxy = TextProxy::builder(&self.bus).cache_properties(CacheProperties::No);
                let proxy =
                    proxy.destination(node.name()?.clone()).ok()?.path(node.path().clone()).ok()?.build().await.ok()?;
                proxy.get_text(0, if role == "text_area" { 2000 } else { 120 }).await.ok()
            }
            .await;
            let text = match text {
                // A browser puts a mark where the chosen entry is, and only the list itself says which one that is.
                Some(text) if text.contains('\u{fffc}') => self.chosen(node).await.unwrap_or_default(),
                Some(text) => text,
                None if role == "combo_box" => self.chosen(node).await?,
                None => return None,
            };
            return Some(format_text_state(&text));
        }
        state_from_flags(role, states).map(str::to_owned)
    }

    async fn text(&self, node: &ObjectRefOwned, is_label: bool) -> Option<String> {
        let proxy = node.as_accessible_proxy(&self.bus).await.ok()?;
        let name = proxy.name().await.ok()?;
        if !name.is_empty() || !is_label && proxy.get_role().await.ok()? != Role::Label {
            return Some(name);
        }
        let text = TextProxy::builder(&self.bus).cache_properties(CacheProperties::No);
        let text = text.destination(node.name()?.clone()).ok()?.path(node.path().clone()).ok()?.build().await.ok()?;
        text.get_text(0, 200).await.ok()
    }

    /// The control with the keyboard, as far as the window's application is concerned.
    async fn focused_node(&self, front: &Front) -> Option<ObjectRefOwned> {
        let app = front.node.name_as_str()?;
        let news = self.news.of(app).await?;
        if let Some(focus) = &news.focus
            && self.states(&focus.node).await.is_some_and(|states| states.contains(State::Focused))
        {
            return Some(focus.node.clone());
        }
        self.search_focus(&front.node).await
    }

    /// Goes through a whole window, for when the application has not said where it is.
    async fn search_focus(&self, window: &ObjectRefOwned) -> Option<ObjectRefOwned> {
        let app = window.name_as_str()?;
        let news = self.news.of(app).await?;
        let mut level = vec![window.clone()];
        let mut visited = 0;
        while !level.is_empty() && visited < MOST_VISITED {
            let mut deeper = Vec::new();
            for few in level.chunks(4) {
                self.give_way().await;
                visited += few.len();
                let states = join_all(few.iter().map(|node| self.states(node))).await;
                for (node, states) in few.iter().zip(states) {
                    let Some(states) = states else { continue };
                    if states.contains(State::Focused) {
                        self.news.found(app, Some(node.clone()), news.count).await;
                        return Some(node.clone());
                    }
                    if states.contains(State::Showing) {
                        deeper.push(node.clone());
                    }
                }
            }
            level = self.all_children(&deeper).await;
        }
        self.news.found(app, None, news.count).await;
        None
    }

    async fn all_children(&self, nodes: &[ObjectRefOwned]) -> Vec<ObjectRefOwned> {
        let mut all = Vec::new();
        for few in nodes.chunks(4) {
            self.give_way().await;
            all.extend(join_all(few.iter().map(|node| self.children(node))).await.into_iter().flatten());
        }
        all
    }

    async fn actionable(
        &self,
        window: &ObjectRefOwned,
        origin: Option<Point>,
        limit: usize,
        found: &Mutex<Vec<Element>>,
    ) {
        let mut level = self.children(window).await;
        let mut visited = 0;
        let mut beyond = Beyond::default();
        'walk: while !level.is_empty() && visited < MOST_VISITED {
            let mut deeper = Vec::new();
            for few in level.chunks(4) {
                self.give_way().await;
                visited += few.len();
                let seen = join_all(few.iter().map(|node| self.describe(node, origin))).await;
                for (node, seen) in few.iter().zip(seen) {
                    let Some((mut element, _, states)) = seen else { continue };
                    if !(states.contains(State::Visible) && states.contains(State::Showing)) {
                        if states.contains(State::Visible)
                            && let Some(bounds) = element.bounds
                        {
                            beyond.record(&element.role, bounds);
                        }
                        continue;
                    }
                    if !is_actionable(&element.role) {
                        deeper.push(node.clone());
                        // What is written there says where one is. Nobody can click it.
                        if matches!(element.role.as_str(), "heading" | "label") && !element.name.trim().is_empty() {
                            let mut found = found.lock().unwrap();
                            if found.len() < limit {
                                found.push(element);
                            }
                        }
                        continue;
                    }
                    if element.name.is_empty() {
                        element.name = self.label(node).await.unwrap_or_default();
                    }
                    element.state = self.setting(node, &element.role, &states).await;
                    // What is inside a button is part of it. Lists and rows have more to offer.
                    if matches!(element.role.as_str(), "list_item" | "table_cell" | "tree_item" | "combo_box" | "menu")
                    {
                        deeper.push(node.clone());
                    }
                    let mut found = found.lock().unwrap();
                    if found.len() >= limit {
                        break 'walk;
                    }
                    found.push(element);
                }
            }
            level = self.all_children(&deeper).await;
        }
        let mut found = found.lock().unwrap();
        let markers = beyond.markers(&found);
        found.extend(markers);
    }
}

/// Bounds of controls that exist in the window but are scrolled out of view.
struct Beyond {
    min_y: f64,
    max_y: f64,
    has_content: bool,
}

impl Default for Beyond {
    fn default() -> Self {
        Self { min_y: f64::MAX, max_y: f64::MIN, has_content: false }
    }
}

impl Beyond {
    fn record(&mut self, role: &str, bounds: Rect) {
        if bounds.w <= 1.0 || bounds.h <= 1.0 {
            return;
        }
        self.min_y = self.min_y.min(bounds.y);
        self.max_y = self.max_y.max(bounds.y + bounds.h);
        // Closed menus keep invisible items; those do not mean the page scrolls.
        self.has_content |= role != "menu_item";
    }

    fn markers(&self, visible: &[Element]) -> Vec<Element> {
        if !self.has_content {
            return Vec::new();
        }
        let page = visible
            .iter()
            .filter_map(|element| element.bounds)
            .fold((f64::MAX, f64::MIN), |(top, bottom), rect| (top.min(rect.y), bottom.max(rect.y + rect.h)));
        if page.0 > page.1 {
            return Vec::new();
        }
        let note = |name: &str, y: f64| Element {
            role: "label".into(),
            name: name.into(),
            bounds: Some(Rect::new(0.0, y, 0.0, 0.0)),
            ..Element::default()
        };
        let mut out = Vec::new();
        if self.max_y > page.1 + 4.0 {
            out.push(note(freesky_api::platform::GOES_ON_BELOW, page.1));
        }
        if self.min_y < page.0 - 4.0 {
            out.push(note(freesky_api::platform::GOES_ON_ABOVE, page.0));
        }
        out
    }
}

fn format_text_state(text: &str) -> String {
    if text.trim().is_empty() { "empty".into() } else { format!("\"{}\"", text.trim()) }
}

fn state_from_flags(role: &str, states: &StateSet) -> Option<&'static str> {
    if role == "password_field" {
        return None;
    }
    let is = |state| states.contains(state);
    if is(State::Checkable) || matches!(role, "check_box" | "radio_button" | "switch") {
        return Some(if is(State::Checked) { "on" } else { "off" });
    }
    if is(State::Selected) {
        Some("selected")
    } else if is(State::Expanded) {
        Some("open")
    } else {
        None
    }
}

/// GTK 4 places the contents of a popup up to nine pixels away from where they are drawn.
/// Closer to its edge than that, a control could be the one next to it.
fn well_inside(bounds: Rect, at: Point) -> bool {
    const ERROR: f64 = 9.0;
    let (w, h) = (bounds.w - 2.0 * ERROR, bounds.h - 2.0 * ERROR);
    w > 0.0 && h > 0.0 && Rect::new(bounds.x + ERROR, bounds.y + ERROR, w, h).contains(at)
}

/// Whether this refers to anything. Toolkits say "nothing" in several ways.
fn is_real(node: &ObjectRefOwned) -> bool {
    !node.is_null()
        && node.path_as_str() != "/org/a11y/atspi/null"
        && node.name_as_str().is_some_and(|name| name.starts_with(':'))
}

fn is_menu(role: Role) -> bool {
    matches!(role, Role::Menu | Role::PopupMenu | Role::MenuItem | Role::CheckMenuItem | Role::RadioMenuItem)
}

/// Which steps on the way from the focused control to its window are popups. They are
/// recognised by being a menu, or by lying outside of what they belong to. `None` while
/// something on the way does not say where it is.
fn popups_in(chain: &[(Role, Option<Rect>)]) -> Option<Vec<usize>> {
    const SLACK: f64 = 4.0;
    let mut found = Vec::new();
    for (index, (role, area)) in chain.iter().enumerate() {
        if matches!(role, Role::Frame | Role::Dialog | Role::Window | Role::Alert) {
            break;
        }
        // A text field's context menu belongs to a part of it that is not described.
        if *role == Role::Invalid {
            continue;
        }
        let above = &chain[index + 1..];
        // What scrolls is larger than what it scrolls in, and is cut off there.
        let scrolls = above.iter().take(2).any(|(role, _)| matches!(role, Role::ScrollPane | Role::Viewport));
        let menu = matches!(role, Role::Menu | Role::PopupMenu);
        let outside = match (area, above.first()) {
            (Some(area), Some((_, Some(around)))) => {
                area.x < around.x - SLACK
                    || area.y < around.y - SLACK
                    || area.x + area.w > around.x + around.w + SLACK
                    || area.y + area.h > around.y + around.h + SLACK
            }
            // Only a menu is recognised without knowing where it is.
            _ if menu => true,
            _ => return None,
        };
        if menu || outside && !scrolls {
            found.push(index);
        }
    }
    Some(found)
}

/// The middle of the innermost step that is not scrolled out of sight, and which it is.
/// The last step is what it is all inside of.
fn visible_middle(steps: &[(Role, Option<Rect>)]) -> Option<(usize, Point)> {
    let (_, inner) = steps.split_last()?;
    (0..inner.len()).find_map(|index| {
        let middle = steps[index].1?.center();
        let shown = steps[index + 1..].iter().all(|(_, area)| area.is_none_or(|area| area.contains(middle)));
        shown.then_some((index, middle))
    })
}

/// Toolkit-neutral names, as in the contract.
fn role_name(role: Role, states: &StateSet) -> &'static str {
    match role {
        Role::Button | Role::PushButtonMenu => "button",
        Role::ToggleButton => "toggle_button",
        Role::PasswordText => "password_field",
        Role::Entry | Role::Editbar | Role::Text if states.contains(State::MultiLine) => "text_area",
        Role::Entry | Role::Editbar => "text_field",
        Role::Text if states.contains(State::Editable) => "text_field",
        Role::Text | Role::Label | Role::Static => "label",
        Role::Link => "link",
        Role::CheckBox => "check_box",
        Role::RadioButton => "radio_button",
        Role::ComboBox => "combo_box",
        Role::Menu | Role::MenuBar => "menu",
        Role::MenuItem | Role::CheckMenuItem | Role::RadioMenuItem => "menu_item",
        Role::PageTab => "tab",
        Role::Slider => "slider",
        Role::SpinButton => "spin_button",
        Role::ListItem => "list_item",
        Role::TableCell => "table_cell",
        Role::TreeItem => "tree_item",
        Role::Image | Role::Icon | Role::ImageMap => "image",
        Role::Heading => "heading",
        Role::Terminal => "terminal",
        Role::DocumentFrame | Role::DocumentText | Role::DocumentWeb | Role::Page => "document",
        Role::Frame | Role::Window => "window",
        Role::Dialog | Role::Alert => "dialog",
        _ => "group",
    }
}

fn role_is_text(role: &str) -> bool {
    matches!(role, "text_field" | "text_area" | "password_field")
}

fn is_actionable(role: &str) -> bool {
    !matches!(role, "label" | "image" | "heading" | "document" | "window" | "dialog" | "group")
}

/// Finds a window by its size among what GNOME Shell has drawn. Gives its place in the
/// stack and where its content starts. `None` if several could be it, or if it has a
/// shadow that is not known exactly: a few pixels decide which menu entry is meant.
pub fn find_on_stage(size: (f64, f64), stage: &[Rect]) -> Option<(usize, Point)> {
    /// Left, top, right and bottom. The light comes from above, so they differ.
    const SHADOWS: [[f64; 4]; 3] = [
        // Maximised, tiled, fullscreen, or without decorations.
        [0.0, 0.0, 0.0, 0.0],
        // GTK 4 on its own.
        [14.0, 12.0, 14.0, 17.0],
        // GTK 4 with libadwaita.
        [61.0, 55.0, 61.0, 67.0],
    ];
    let close = |a: f64, b: f64| (a - b).abs() <= 1.0;
    let content = |drawn: &Rect| {
        let fits = |[left, top, right, bottom]: &&[f64; 4]| {
            close(drawn.w, size.0 + left + right) && close(drawn.h, size.1 + top + bottom)
        };
        SHADOWS.iter().find(fits).map(|[left, top, ..]| Point::new(drawn.x + left, drawn.y + top))
    };
    let mut found = stage.iter().enumerate().rev().filter_map(|(index, drawn)| Some((index, content(drawn)?)));
    let first = found.next()?;
    // Of several alike, the one with the keyboard is on top of everything, or else it does
    // not matter which it is, as with maximised ones.
    let same_place = found.all(|(_, place)| place == first.1);
    (same_place || first.0 + 1 == stage.len()).then_some(first)
}

/// Where a window has to be when nobody says: one that is as large as a display fills
/// it, and one that only leaves out a panel is maximised below it.
pub fn inferred_origin(size: (f64, f64), displays: &[Rect]) -> Option<Point> {
    let [display] = displays else { return None };
    let close = |a: f64, b: f64| (a - b).abs() <= 1.0;
    if !close(size.0, display.w) {
        return None;
    }
    let panel = display.h - size.1;
    // GNOME has one panel, at the top, and it is about this high at any text size.
    (close(panel, 0.0) || (24.0..=64.0).contains(&panel)).then(|| Point::new(display.x, display.y + panel.max(0.0)))
}

/// The application a process belongs to, according to its sandbox or systemd scope.
pub fn app_ids_of_process(pid: u32) -> Vec<String> {
    let mut names = Vec::new();
    if let Ok(info) = fs::read_to_string(format!("/proc/{pid}/root/.flatpak-info")) {
        names.extend(info.lines().find_map(|line| line.strip_prefix("name=")).map(str::to_owned));
    }
    if let Ok(groups) = fs::read_to_string(format!("/proc/{pid}/cgroup")) {
        names.extend(groups.lines().filter_map(|line| app_of_scope(line.rsplit('/').next()?)));
    }
    names
}

pub fn program_of_process(pid: u32) -> Option<String> {
    let program = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    Some(program.file_name()?.to_string_lossy().into_owned())
}

/// `app-gnome-org.gnome.Calculator-1234.scope` and the forms KDE and Flatpak use.
fn app_of_scope(unit: &str) -> Option<String> {
    let name = unit.strip_prefix("app-")?;
    let name = name.strip_suffix(".scope").or_else(|| name.strip_suffix(".service"))?;
    let name = name.split_once('@').map_or(name, |(name, _)| name);
    // The process number, and a launcher in front. A dash in the id itself is escaped.
    let name = match name.rsplit_once('-') {
        Some((rest, number)) if number.chars().all(|ch| ch.is_ascii_hexdigit()) => rest,
        _ => name,
    };
    let name = name.split_once('-').map_or(name, |(_, id)| id);
    Some(name.replace("\\x2d", "-"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_have_neutral_names() {
        let role = |role, states: &[State]| role_name(role, &states.iter().copied().collect());
        assert_eq!(role(Role::Button, &[]), "button");
        assert_eq!(role(Role::PasswordText, &[State::Editable]), "password_field");
        assert_eq!(role(Role::Entry, &[]), "text_field");
        assert_eq!(role(Role::Text, &[State::Editable, State::MultiLine]), "text_area");
        assert_eq!(role(Role::Text, &[State::Editable]), "text_field");
        assert_eq!(role(Role::Text, &[]), "label");
        assert!(is_actionable("password_field") && !is_actionable("label"));
    }

    #[test]
    fn a_window_position_is_only_inferred_when_there_is_one_possibility() {
        let display = Rect::new(0.0, 0.0, 1280.0, 800.0);
        assert_eq!(inferred_origin((1280.0, 800.0), &[display]), Some(Point::new(0.0, 0.0)));
        assert_eq!(inferred_origin((1280.0, 768.0), &[display]), Some(Point::new(0.0, 32.0)));
        assert_eq!(inferred_origin((640.0, 800.0), &[display]), None);
        assert_eq!(inferred_origin((1280.0, 500.0), &[display]), None);
        assert_eq!(inferred_origin((1280.0, 800.0), &[display, display]), None);
    }

    #[test]
    fn a_window_is_found_on_the_stage_by_its_size() {
        // As measured on GNOME 48, with a menu open on top.
        let editor = Rect::new(229.0, 101.0, 822.0, 642.0);
        let calculator = Rect::new(399.0, 53.0, 482.0, 738.0);
        let menu = Rect::new(603.0, 127.0, 309.0, 457.0);
        let stage = [editor, calculator, menu];
        assert_eq!(find_on_stage((360.0, 616.0), &stage), Some((1, Point::new(460.0, 108.0))));
        assert_eq!(find_on_stage((700.0, 520.0), &stage), Some((0, Point::new(290.0, 156.0))));
        let plain = [Rect::new(246.0, 94.0, 788.0, 649.0)];
        assert_eq!(find_on_stage((760.0, 620.0), &plain), Some((0, Point::new(260.0, 106.0))));
        assert_eq!(find_on_stage((740.0, 600.0), &plain), None, "an unknown shadow");
        let other = Rect { x: 500.0, ..calculator };
        assert_eq!(find_on_stage((360.0, 616.0), &[other, calculator, menu]), None, "two alike");
        let full = Rect::new(0.0, 0.0, 1280.0, 800.0);
        assert_eq!(find_on_stage((1280.0, 800.0), &[full, full, menu]).unwrap().0, 1, "in the same place");
        assert_eq!(find_on_stage((360.0, 616.0), &[calculator, editor, calculator]).unwrap().0, 2);
    }

    #[test]
    fn systemd_scopes_name_the_application() {
        let app = |unit| app_of_scope(unit);
        assert_eq!(app("app-gnome-org.gnome.Calculator-1234.scope").as_deref(), Some("org.gnome.Calculator"));
        assert_eq!(app("app-gnome-libreoffice\\x2dcalc-99.scope").as_deref(), Some("libreoffice-calc"));
        assert_eq!(app("app-org.kde.dolphin@4f3b.service").as_deref(), Some("org.kde.dolphin"));
        assert_eq!(app("app-flatpak-org.keepassxc.KeePassXC-77.scope").as_deref(), Some("org.keepassxc.KeePassXC"));
        assert_eq!(app("session-2.scope"), None);
    }

    #[test]
    fn control_states_format_values_and_flags_without_exposing_passwords() {
        assert_eq!(format_text_state("   "), "empty");
        assert_eq!(format_text_state("  Alice  "), "\"Alice\"");

        let flags = |items: &[State]| items.iter().copied().collect::<StateSet>();
        assert_eq!(state_from_flags("password_field", &flags(&[State::Checked, State::Selected])), None);
        assert_eq!(state_from_flags("check_box", &flags(&[State::Checked])), Some("on"));
        assert_eq!(state_from_flags("check_box", &flags(&[])), Some("off"));
        assert_eq!(state_from_flags("toggle_button", &flags(&[State::Checkable, State::Checked])), Some("on"));
        assert_eq!(state_from_flags("tab", &flags(&[State::Selected])), Some("selected"));
        assert_eq!(state_from_flags("combo_box", &flags(&[State::Expanded])), Some("open"));
        assert_eq!(state_from_flags("button", &flags(&[])), None);
    }

    #[test]
    fn offscreen_bounds_produce_scroll_markers_except_for_menus() {
        let visible = vec![Element {
            role: "button".into(),
            name: "Middle".into(),
            bounds: Some(Rect::new(20.0, 100.0, 100.0, 30.0)),
            ..Element::default()
        }];
        let mut menu_only = Beyond::default();
        menu_only.record("menu_item", Rect::new(20.0, 500.0, 100.0, 30.0));
        assert!(menu_only.markers(&visible).is_empty());

        let mut scrolled = Beyond::default();
        scrolled.record("button", Rect::new(20.0, 40.0, 100.0, 30.0));
        scrolled.record("button", Rect::new(20.0, 400.0, 100.0, 30.0));
        let markers = scrolled.markers(&visible);
        let names: Vec<_> = markers.iter().map(|element| element.name.as_str()).collect();
        assert_eq!(names, [freesky_api::platform::GOES_ON_BELOW, freesky_api::platform::GOES_ON_ABOVE]);
    }
}

#[cfg(test)]
mod popups {
    use super::*;

    const fn at(x: f64, y: f64, w: f64, h: f64) -> Option<Rect> {
        Some(Rect::new(x, y, w, h))
    }

    /// As GTK 4 describes an open drop-down list, from the focused row to the window.
    const LIST: [(Role, Option<Rect>); 8] = [
        (Role::ListItem, at(152.0, 150.0, 1090.0, 34.0)),
        (Role::List, at(152.0, 150.0, 1090.0, 136.0)),
        (Role::ScrollPane, at(144.0, 142.0, 1106.0, 152.0)),
        (Role::Panel, at(144.0, 142.0, 1108.0, 154.0)),
        (Role::ListBox, at(141.0, 140.0, 1114.0, 160.0)),
        (Role::ComboBox, at(144.0, 108.0, 1108.0, 34.0)),
        (Role::Panel, at(24.0, 20.0, 1228.0, 733.0)),
        (Role::Frame, at(0.0, 0.0, 1276.0, 773.0)),
    ];

    #[test]
    fn an_open_list_is_found_around_the_focus() {
        assert_eq!(popups_in(&LIST), Some(vec![4]));
        assert_eq!(popups_in(&LIST[5..]), Some(vec![]), "closed");
    }

    #[test]
    fn the_edge_of_a_menu_entry_belongs_to_nobody() {
        let entry = Rect::new(100.0, 50.0, 200.0, 30.0);
        assert!(well_inside(entry, Point::new(150.0, 65.0)));
        assert!(!well_inside(entry, Point::new(150.0, 57.0)) && !well_inside(entry, Point::new(150.0, 73.0)));
        assert!(!well_inside(Rect::new(0.0, 0.0, 200.0, 16.0), Point::new(50.0, 8.0)), "too small to tell");
    }

    #[test]
    fn a_context_menu_is_found_although_its_parent_is_not_described() {
        let chain = [
            (Role::MenuItem, at(1004.0, 17.0, 255.0, 30.0)),
            (Role::Menu, at(1001.0, 15.0, 273.0, 241.0)),
            (Role::Invalid, None),
            (Role::Text, at(982.0, 0.0, 298.0, 35.0)),
            (Role::Frame, at(0.0, 0.0, 1280.0, 800.0)),
        ];
        assert_eq!(popups_in(&chain), Some(vec![1]));
    }

    #[test]
    fn a_submenu_comes_before_its_menu() {
        let chain = [
            (Role::MenuItem, at(110.0, 60.0, 80.0, 30.0)),
            (Role::Menu, at(100.0, 50.0, 100.0, 100.0)),
            (Role::MenuItem, at(10.0, 60.0, 80.0, 30.0)),
            (Role::Menu, at(0.0, 30.0, 130.0, 200.0)),
            (Role::Button, at(0.0, 0.0, 100.0, 30.0)),
            (Role::Frame, at(0.0, 0.0, 500.0, 500.0)),
        ];
        assert_eq!(popups_in(&chain), Some(vec![1, 3]));
    }

    #[test]
    fn a_popup_that_has_no_place_yet_makes_everything_uncertain() {
        let mut opening = LIST;
        opening[4].1 = None;
        assert_eq!(popups_in(&opening), None);
    }

    #[test]
    fn what_scrolls_is_not_a_popup() {
        let chain = [
            (Role::Entry, at(0.0, 900.0, 100.0, 30.0)),
            (Role::Panel, at(0.0, -300.0, 100.0, 2000.0)),
            (Role::Viewport, at(0.0, 0.0, 100.0, 400.0)),
            (Role::ScrollPane, at(0.0, 0.0, 100.0, 400.0)),
            (Role::Frame, at(0.0, 0.0, 500.0, 500.0)),
        ];
        assert_eq!(popups_in(&chain), Some(vec![]));
        // The field is out of sight, the middle of the page is not on the page, so to say,
        // but what it scrolls in is there to be looked for.
        assert_eq!(visible_middle(&chain), Some((2, Point::new(50.0, 200.0))));
    }

    #[test]
    fn nothing_is_recognised_in_every_form() {
        let node = |name: &'static str, path: &'static str| {
            ObjectRefOwned::from(atspi::ObjectRef::new(name.try_into().unwrap(), path.try_into().unwrap()))
        };
        assert!(is_real(&node(":1.4", "/org/a11y/atspi/accessible/root")));
        assert!(!is_real(&node(":1.4", "/org/a11y/atspi/null")));
        assert!(!is_real(&ObjectRefOwned::default()));
    }

    #[test]
    fn two_windows_that_look_the_same_are_not_guessed_between() {
        let front = |title: &str, w: f64| Front {
            node: ObjectRefOwned::default(),
            title: title.into(),
            app_name: String::new(),
            pid: None,
            size: (w, 100.0),
        };
        let window = |title: &str, w: f64| Window {
            id: String::new(),
            app_id: String::new(),
            title: title.into(),
            pid: None,
            content: Rect::new(0.0, 0.0, w, 100.0),
            outer: Rect::new(0.0, 0.0, w, 100.0),
            focused: true,
            visible: true,
            popup: false,
        };
        let open = [front("Untitled", 300.0), front("Untitled", 500.0), front("Save?", 200.0)];
        let size = |title, w| which(&open, &window(title, w)).map(|front| front.size.0);
        assert_eq!(size("Save?", 999.0), Some(200.0));
        assert_eq!(size("Untitled", 500.0), Some(500.0));
        assert_eq!(size("Untitled", 400.0), None);
        assert_eq!(size("Something else", 400.0), None);
        assert_eq!(which(&open[2..], &window("Another name", 1.0)).unwrap().title, "Save?", "the only one there is");
    }
}
