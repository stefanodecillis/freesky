//! What windows there are and where, from whichever interface the desktop has.

pub mod hyprland;
pub mod kwin;
pub mod sway;

use async_trait::async_trait;
use freesky_api::{Point, Rect};

use crate::{apps, apps::App, error::Result, layout};

#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    /// Whatever the compositor calls it. Only used to talk back to the compositor.
    pub id: String,
    pub app_id: String,
    pub title: String,
    pub pid: Option<u32>,
    /// What the application draws. Accessibility positions are relative to this.
    pub content: Rect,
    /// Including borders and title bars.
    pub outer: Rect,
    pub focused: bool,
    pub visible: bool,
    /// A menu or the like, which belongs to a window below it.
    pub popup: bool,
}

/// Answers at once, from memory or a local socket.
#[async_trait]
pub trait Windows: Send + Sync {
    /// From the bottom of the stack to the top. `None` when the compositor did not answer.
    fn list(&self) -> Option<Vec<Window>>;
    async fn focus(&self, id: &str) -> Result<()>;
    fn cursor(&self) -> Option<Point> {
        None
    }
}

pub fn focused(windows: &[Window]) -> Option<&Window> {
    windows.iter().rev().find(|window| window.focused)
}

/// The window at a place, and whether one of its popups is on top of it there.
pub fn at(windows: &[Window], point: Point) -> Option<(&Window, bool)> {
    let top = windows.iter().rposition(|window| window.visible && window.outer.contains(point))?;
    if !windows[top].popup {
        return Some((&windows[top], false));
    }
    let owner = |window: &&Window| !window.popup && window.visible && window.pid == windows[top].pid;
    windows[..top].iter().rev().find(owner).map(|window| (window, true))
}

/// Where the excluded applications are.
pub fn excluded_areas(windows: &[Window], excluded: &[String], apps: &[App]) -> Vec<Rect> {
    let hidden =
        |window: &&Window| window.visible && excluded.iter().any(|id| apps::same_app(id, &window.app_id, apps));
    windows.iter().filter(hidden).map(|window| layout::union(window.outer, window.content)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(app_id: &str, x: f64, visible: bool) -> Window {
        let area = Rect::new(x, 0.0, 100.0, 100.0);
        Window {
            id: String::new(),
            app_id: app_id.into(),
            title: String::new(),
            pid: None,
            content: area,
            outer: area,
            focused: false,
            visible,
            popup: false,
        }
    }

    #[test]
    fn the_topmost_visible_window_is_the_one_under_the_pointer() {
        let windows = [window("below", 0.0, true), window("above", 50.0, true), window("hidden", 0.0, false)];
        let name = |x| at(&windows, Point::new(x, 5.0)).map(|(window, popup)| (window.app_id.as_str(), popup));
        assert_eq!(name(60.0), Some(("above", false)));
        assert_eq!(name(10.0), Some(("below", false)));
        assert_eq!(name(500.0), None);
    }

    #[test]
    fn a_popup_leads_to_the_window_it_belongs_to() {
        let of = |window: Window, pid| Window { pid: Some(pid), ..window };
        let menu = Window { popup: true, ..of(window("", 80.0, true), 7) };
        let windows = [of(window("editor", 0.0, true), 7), of(window("other", 0.0, true), 8), menu.clone()];
        let found = at(&windows, Point::new(90.0, 5.0)).unwrap();
        assert_eq!((found.0.app_id.as_str(), found.1), ("editor", true));
        assert_eq!(at(&[menu], Point::new(90.0, 5.0)), None, "nobody to ask about it");
    }

    #[test]
    fn only_visible_excluded_windows_are_blanked() {
        let windows = [window("editor", 0.0, true), window("KeePassXC", 200.0, true), window("KeePassXC", 0.0, false)];
        let areas = excluded_areas(&windows, &["org.keepassxc.KeePassXC".into()], &[]);
        assert_eq!(areas, [Rect::new(200.0, 0.0, 100.0, 100.0)]);
    }
}
