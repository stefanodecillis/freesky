//! Names and positions of controls, from AT-SPI.

use std::{
    collections::{HashMap, HashSet},
    fs,
    sync::{Arc, Mutex},
    time::Duration,
};

use atspi::{
    AccessibilityConnection, CoordType, ObjectRefOwned, Role, State, StateSet,
    proxy::{accessible::ObjectRefExt, component::ComponentProxy},
    zbus::{self, MatchRule, MessageStream, message::Type, proxy::CacheProperties},
};
use freesky_api::{Point, Rect, platform::Element};
use futures_util::{StreamExt, future::join_all, stream::FuturesUnordered};
use tokio::{sync::OnceCell, time::timeout};

use crate::{error::Result, error::failed, windows::Window};

/// Looking something up before a click must not delay it noticeably.
const AT_POINT: Duration = Duration::from_millis(45);
const LOOK_UP: Duration = Duration::from_millis(300);
const LIST: Duration = Duration::from_millis(1500);
/// No single control is worth a search through an endless list.
const MOST_VISITED: usize = 3000;

#[derive(Clone, Default)]
pub struct Accessibility {
    connection: Arc<OnceCell<Option<Tree>>>,
}

#[derive(Clone)]
struct Tree {
    connection: AccessibilityConnection,
    bus: zbus::Connection,
    focused: Arc<Mutex<Option<ObjectRefOwned>>>,
    active: Arc<Mutex<Option<Front>>>,
    pids: Arc<Mutex<HashMap<String, u32>>>,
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

impl Accessibility {
    pub async fn enabled() -> bool {
        atspi::connection::read_session_accessibility().await.unwrap_or(false)
    }

    /// Qt, Firefox and Chromium describe themselves only once this is on.
    pub async fn enable() -> Result<()> {
        let done = atspi::connection::set_session_accessibility(true).await;
        done.map_err(|_| failed("accessibility could not be turned on. Is at-spi2-core installed?"))
    }

    async fn tree(&self) -> Option<&Tree> {
        self.connection.get_or_init(Tree::connect).await.as_ref()
    }

    /// The control at a place inside a window. `origin` is where the window's content
    /// starts on the desktop.
    pub async fn at(&self, window: &Front, origin: Point, at: Point) -> Option<Element> {
        let tree = self.tree().await?;
        timeout(AT_POINT, tree.element_at(&window.node, origin, at)).await.ok()?
    }

    pub async fn focused(&self, windows: &[(Front, Option<Point>)]) -> Option<Element> {
        let tree = self.tree().await?;
        timeout(LOOK_UP, tree.focused_element(windows)).await.ok()?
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

    /// The accessible side of a window the compositor told us about.
    pub async fn window(&self, window: &Window) -> Option<Front> {
        let tree = self.tree().await?;
        let mut found = match window.pid {
            Some(pid) => tree.windows(Some(&HashSet::from([pid]))).await,
            None => Vec::new(),
        };
        if found.is_empty() {
            // In a sandbox the process has another number. The title is the next best.
            found = tree.windows(None).await;
            found.retain(|front| front.title == window.title);
        }
        let exact = found.iter().position(|front| front.title == window.title);
        (!found.is_empty()).then(|| found.swap_remove(exact.unwrap_or(0)))
    }

    /// Whether the control with the keyboard is a terminal, where Ctrl+V does not paste.
    pub async fn in_terminal(&self) -> bool {
        let look = async {
            let tree = self.tree().await?;
            let node = tree.focused.lock().unwrap().clone()?;
            let role = node.as_accessible_proxy(&tree.bus).await.ok()?.get_role().await.ok()?;
            Some(role == Role::Terminal)
        };
        timeout(AT_POINT, look).await.ok().flatten().unwrap_or(false)
    }
}

impl Tree {
    async fn connect() -> Option<Self> {
        let connection = AccessibilityConnection::new().await.ok()?;
        let bus = connection.connection().clone();
        let tree = Self { connection, bus, focused: Arc::default(), active: Arc::default(), pids: Arc::default() };
        tree.follow_focus().await;
        Some(tree)
    }

    /// Searching a whole window for the focused control is slow, being told is not.
    async fn follow_focus(&self) {
        let registry = self.bus.call_method(
            Some("org.a11y.atspi.Registry"),
            "/org/a11y/atspi/registry",
            Some("org.a11y.atspi.Registry"),
            "RegisterEvent",
            &("object:state-changed:focused"),
        );
        let _ = registry.await;
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .interface("org.a11y.atspi.Event.Object")
            .and_then(|rule| rule.member("StateChanged"))
            .and_then(|rule| rule.add_arg("focused"));
        let Ok(rule) = rule else { return };
        let Ok(mut events) = MessageStream::for_match_rule(rule.build(), &self.bus, Some(16)).await else { return };
        let focused = self.focused.clone();
        tokio::spawn(async move {
            while let Some(Ok(message)) = events.next().await {
                let header = message.header();
                let (Some(sender), Some(path)) = (header.sender(), header.path()) else { continue };
                let gained =
                    message.body().deserialize::<(&str, i32, i32, zbus::zvariant::Value)>().is_ok_and(|e| e.1 == 1);
                if gained {
                    *focused.lock().unwrap() =
                        Some(ObjectRefOwned::from(atspi::ObjectRef::new(sender.to_owned(), path.to_owned())));
                }
            }
        });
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

    async fn children(&self, node: &ObjectRefOwned) -> Vec<ObjectRefOwned> {
        let ask = async { node.as_accessible_proxy(&self.bus).await.ok()?.get_children().await.ok() };
        ask.await.unwrap_or_default().into_iter().filter(|child| !child.is_null()).collect()
    }

    async fn states(&self, node: &ObjectRefOwned) -> Option<StateSet> {
        node.as_accessible_proxy(&self.bus).await.ok()?.get_state().await.ok()
    }

    async fn active(&self) -> Option<Front> {
        // Usually it is still the same one, and then nobody else has to be asked.
        let last = self.active.lock().unwrap().clone();
        if let Some(last) = last
            && self.states(&last.node).await.is_some_and(|states| states.contains(State::Active))
            && let Some(front) = self.front(last.node, &last.app_name, last.pid).await
        {
            return Some(front);
        }
        let is_active = async |app: ObjectRefOwned| {
            for window in self.children(&app).await {
                if self.states(&window).await?.contains(State::Active) {
                    let name = app.as_accessible_proxy(&self.bus).await.ok()?.name().await.unwrap_or_default();
                    let pid = self.pid(app.name_as_str()?).await;
                    return self.front(window, &name, pid).await;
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
        apps.retain(|app| !app.is_null());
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

    async fn front(&self, node: ObjectRefOwned, app: &str, pid: Option<u32>) -> Option<Front> {
        let proxy = node.as_accessible_proxy(&self.bus).await.ok()?;
        let (title, area) = tokio::join!(proxy.name(), self.extents(&node));
        let title = title.unwrap_or_default();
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
        };
        Some((element, role, states))
    }

    async fn element_at(&self, window: &ObjectRefOwned, origin: Point, at: Point) -> Option<Element> {
        let (x, y) = ((at.x - origin.x).floor() as i32, (at.y - origin.y).floor() as i32);
        let mut node = window.clone();
        // Some toolkits answer with the innermost control, others one level at a time.
        for _ in 0..32 {
            let hit = self.component(&node).await?.get_accessible_at_point(x, y, CoordType::Window).await;
            match hit {
                Ok(next) if !next.is_null() && next != node => node = next,
                _ => break,
            }
        }
        if node == *window {
            return None;
        }
        self.whole_control(node, Some(origin)).await
    }

    /// The label on a button is found first, but the button is what gets clicked.
    async fn whole_control(&self, node: ObjectRefOwned, origin: Option<Point>) -> Option<Element> {
        let (innermost, role, _) = self.describe(&node, origin).await?;
        if is_actionable(&innermost.role) && role != Role::Text {
            return Some(innermost);
        }
        let mut above = node;
        for _ in 0..3 {
            let parent = above.as_accessible_proxy(&self.bus).await.ok()?.parent().await;
            let Some(parent) = parent.ok().filter(|parent| !parent.is_null()) else { break };
            let Some((mut element, ..)) = self.describe(&parent, origin).await else { break };
            // Also turns the text inside a password box into the password box.
            let wraps = is_actionable(&element.role) && element.role != "list_item" || element.role == "password_field";
            if wraps {
                if element.name.is_empty() {
                    element.name = innermost.name;
                }
                element.focused |= innermost.focused;
                return Some(element);
            }
            above = parent;
        }
        Some(innermost)
    }

    async fn focused_element(&self, windows: &[(Front, Option<Point>)]) -> Option<Element> {
        let known = self.focused.lock().unwrap().clone();
        if let Some(node) = known {
            let window = windows.iter().find(|(front, _)| front.node.name() == node.name());
            if let Some((_, origin)) = window
                && self.describe(&node, None).await.is_some_and(|(element, ..)| element.focused)
            {
                return self.whole_control(node, *origin).await;
            }
        }
        // Nothing has moved the focus since we started, so it has to be looked for.
        let (front, origin) = windows.first()?;
        let mut level = vec![front.node.clone()];
        let mut visited = 0;
        while !level.is_empty() && visited < MOST_VISITED {
            visited += level.len();
            let seen = join_all(level.iter().map(|node| self.describe(node, None))).await;
            if let Some(index) = seen.iter().position(|seen| seen.as_ref().is_some_and(|(element, ..)| element.focused))
            {
                return self.whole_control(level.swap_remove(index), *origin).await;
            }
            let shown = level.iter().zip(&seen).filter(|(_, seen)| is_shown(seen.as_ref()));
            level = join_all(shown.map(|(node, _)| self.children(node))).await.into_iter().flatten().collect();
        }
        None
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
        while !level.is_empty() && visited < MOST_VISITED {
            visited += level.len();
            let seen = join_all(level.iter().map(|node| self.describe(node, origin))).await;
            let mut deeper = Vec::new();
            for (node, seen) in level.iter().zip(seen) {
                if !is_shown(seen.as_ref()) {
                    continue;
                }
                let Some((element, ..)) = seen else { continue };
                if !is_actionable(&element.role) {
                    deeper.push(node);
                    continue;
                }
                // What is inside a button is part of it. Lists and rows have more to offer.
                if matches!(element.role.as_str(), "list_item" | "table_cell" | "tree_item" | "combo_box" | "menu") {
                    deeper.push(node);
                }
                let mut found = found.lock().unwrap();
                if found.len() >= limit {
                    return;
                }
                found.push(element);
            }
            level = join_all(deeper.into_iter().map(|node| self.children(node))).await.into_iter().flatten().collect();
        }
    }
}

fn is_shown(seen: Option<&(Element, Role, StateSet)>) -> bool {
    seen.is_some_and(|(.., states)| states.contains(State::Visible) && states.contains(State::Showing))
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

fn is_actionable(role: &str) -> bool {
    !matches!(role, "label" | "image" | "heading" | "document" | "window" | "dialog" | "group")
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
    fn systemd_scopes_name_the_application() {
        let app = |unit| app_of_scope(unit);
        assert_eq!(app("app-gnome-org.gnome.Calculator-1234.scope").as_deref(), Some("org.gnome.Calculator"));
        assert_eq!(app("app-gnome-libreoffice\\x2dcalc-99.scope").as_deref(), Some("libreoffice-calc"));
        assert_eq!(app("app-org.kde.dolphin@4f3b.service").as_deref(), Some("org.kde.dolphin"));
        assert_eq!(app("app-flatpak-org.keepassxc.KeePassXC-77.scope").as_deref(), Some("org.keepassxc.KeePassXC"));
        assert_eq!(app("session-2.scope"), None);
    }
}
