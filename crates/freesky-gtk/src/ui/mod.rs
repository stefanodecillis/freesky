//! GTK4 / libadwaita UI surfaces for FreeSky.

pub mod ai;
mod apps;
pub mod canvas;
pub mod confirmation;
mod connect;
pub mod diagnostics;
pub mod indicator;
mod keyboard;
mod mark;
mod memory;
mod meter;
mod motion;
pub mod onboarding;
pub mod overlay;
pub mod panel;
mod recorder;
pub mod settings;
mod shade;
pub mod telemetry;
pub mod tray;

use freesky_api::Rect;
use gtk4::{gdk, prelude::*};

/// Checks once whether the active Wayland compositor supports `wlr-layer-shell`.
pub fn layer_shell_supported() -> bool {
    gtk4_layer_shell::is_supported()
}

/// Returns the logical desktop geometry of the monitor containing `window`,
/// falling back to the primary (first) monitor.
pub fn monitor_rect_for_window(window: &impl IsA<gtk4::Window>) -> Option<Rect> {
    let win: &gtk4::Window = window.upcast_ref();
    let display = gdk::Display::default()?;
    let monitor = win
        .surface()
        .and_then(|surface| display.monitor_at_surface(&surface))
        .or_else(|| display.monitors().item(0).and_then(|obj| obj.downcast::<gdk::Monitor>().ok()))?;
    Some(monitor_geometry(&monitor))
}

pub fn monitor_geometry(monitor: &gdk::Monitor) -> Rect {
    let g = monitor.geometry();
    Rect::new(f64::from(g.x()), f64::from(g.y()), f64::from(g.width()), f64::from(g.height()))
}

/// Returns the current allocated logical `(width, height)` of a window.
pub fn window_size(window: &impl IsA<gtk4::Window>) -> Option<(f64, f64)> {
    let win: &gtk4::Window = window.upcast_ref();
    let w = win.width();
    let h = win.height();
    if w > 0 && h > 0 { Some((f64::from(w), f64::from(h))) } else { None }
}
