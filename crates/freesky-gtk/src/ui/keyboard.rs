//! Who has the keyboard while the bar is open.
//!
//! Someone who has just opened the bar starts typing. If the compositor left the keyboard
//! in the window behind it, the instruction and its Enter would go there, perhaps into a
//! chat. Sway gives a layer surface the keyboard only after a click or if it insists, so
//! the bar insists, and behaves like a menu: sending, hiding it, or clicking anywhere else
//! lets go.

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use gtk4::{gdk, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

pub struct Keyboard {
    bar: gtk4::ApplicationWindow,
    /// Invisible, one per display, below the bar. They only wait for a click elsewhere.
    outside: RefCell<Vec<gtk4::Window>>,
}

impl Keyboard {
    pub fn new(bar: &gtk4::ApplicationWindow) -> Rc<Self> {
        Rc::new(Self { bar: bar.clone(), outside: RefCell::default() })
    }

    pub fn hold(self: &Rc<Self>) {
        self.bar.set_keyboard_mode(KeyboardMode::Exclusive);
        if !self.outside.borrow().is_empty() {
            return;
        }
        let Some(display) = gdk::Display::default() else { return };
        let monitors = display.monitors();
        for monitor in monitors.iter::<gdk::Monitor>().flatten() {
            self.outside.borrow_mut().push(outside(&self.bar, &monitor, Rc::downgrade(self)));
        }
    }

    /// Lets go completely: Sway leaves the keyboard with a surface that would still accept it,
    /// even when another window is clicked. The bar takes it back once the pointer is over it.
    pub fn release(&self) {
        self.bar.set_keyboard_mode(KeyboardMode::None);
        for window in self.outside.take() {
            window.destroy();
        }
    }
}

fn outside(bar: &gtk4::ApplicationWindow, monitor: &gdk::Monitor, keyboard: Weak<Keyboard>) -> gtk4::Window {
    let window = gtk4::Window::builder().decorated(false).focusable(false).build();
    window.set_application(bar.application().as_ref());
    window.add_css_class("freesky-overlay-surface");
    window.init_layer_shell();
    window.set_namespace(Some("freesky-outside"));
    window.set_layer(Layer::Top);
    window.set_monitor(Some(monitor));
    for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
        window.set_anchor(edge, true);
    }
    window.set_exclusive_zone(-1);
    window.set_keyboard_mode(KeyboardMode::None);
    // GTK shows no window that has nothing to draw, and what is not shown gets no clicks.
    let paint = gtk4::DrawingArea::new();
    paint.set_draw_func(|_, context, _, _| {
        context.set_source_rgba(0.0, 0.0, 0.0, 1.0 / 255.0);
        let _ = context.paint();
    });
    window.set_child(Some(&paint));
    let click = gtk4::GestureClick::builder().button(0).build();
    click.connect_pressed(move |_, _, _, _| {
        if let Some(keyboard) = keyboard.upgrade() {
            // Not from inside the handler of the window that goes away.
            gtk4::glib::idle_add_local_once(move || keyboard.release());
        }
    });
    window.add_controller(click);
    window.present();
    window
}
