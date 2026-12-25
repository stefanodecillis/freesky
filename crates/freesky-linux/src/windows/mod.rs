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

pub fn at(windows: &[Window], point: Point) -> Option<&Window> {
    windows.iter().rev().find(|window| window.visible && window.outer.contains(point))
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
        }
    }

    #[test]
    fn the_topmost_visible_window_is_the_one_under_the_pointer() {
        let windows = [window("below", 0.0, true), window("above", 50.0, true), window("hidden", 0.0, false)];
        assert_eq!(at(&windows, Point::new(60.0, 5.0)).unwrap().app_id, "above");
        assert_eq!(at(&windows, Point::new(10.0, 5.0)).unwrap().app_id, "below");
        assert_eq!(at(&windows, Point::new(500.0, 5.0)), None);
    }

    #[test]
    fn only_visible_excluded_windows_are_blanked() {
        let windows = [window("editor", 0.0, true), window("KeePassXC", 200.0, true), window("KeePassXC", 0.0, false)];
        let areas = excluded_areas(&windows, &["org.keepassxc.KeePassXC".into()], &[]);
        assert_eq!(areas, [Rect::new(200.0, 0.0, 100.0, 100.0)]);
    }
}
