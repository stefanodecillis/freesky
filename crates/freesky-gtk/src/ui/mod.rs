//! GTK4 / libadwaita UI surfaces for FreeSky.

pub mod ai;
mod apps;
pub mod canvas;
pub mod confirmation;
mod connect;
pub mod diagnostics;
mod icon;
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
pub mod updates;

use freesky_api::Rect;
use gtk4::{gdk, gio, prelude::*};

/// In the user's browser.
pub fn open_page(from: &impl IsA<gtk4::Widget>, address: &str) {
    let window = from.root().and_downcast::<gtk4::Window>();
    let shown = address.to_string();
    gtk4::UriLauncher::new(address).launch(window.as_ref(), gio::Cancellable::NONE, move |opened| {
        if let Err(error) = opened {
            eprintln!("freesky: {shown} did not open: {error}");
        }
    });
}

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

/// A screen reader asks for the windows one by one. If one has closed since it counted them, GTK (4.18,
/// `gtkatspiroot.c`) answers with the last window there is, seen or not, and crashes if that has no place in the
/// accessibility tree. A window gets one when something about it changes, and loses it when it is hidden.
///
/// To be called when the windows are there that may never be shown.
pub fn keep_the_last_window_known() {
    fn know(windows: &gio::ListModel) {
        let last = windows.n_items().checked_sub(1).and_then(|n| windows.item(n)).and_downcast::<gtk4::Window>();
        if let Some(window) = last.filter(|window| !window.is_visible()) {
            if !window.is_realized() {
                WidgetExt::realize(&window);
            }
            let was = window.is_focusable();
            window.set_focusable(!was);
            window.set_focusable(was);
        }
    }
    let follow = |windows: &gio::ListModel, from: u32, count: u32| {
        let new =
            (from..from + count).filter_map(|n| windows.item(n)).filter_map(|w| w.downcast::<gtk4::Window>().ok());
        for window in new {
            let windows = windows.downgrade();
            window.connect_visible_notify(move |_| windows.upgrade().iter().for_each(know));
        }
    };
    let windows = gtk4::Window::toplevels();
    follow(&windows, 0, windows.n_items());
    know(&windows);
    windows.connect_items_changed(move |windows, from, gone, new| {
        follow(windows, from, new);
        if gone > 0 && new == 0 {
            know(windows);
        }
    });
}
