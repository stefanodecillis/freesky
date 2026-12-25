//! Always-visible capture indicator shown whenever screen or microphone capture
//! is active, including while the main floating bar is minimised.

use std::rc::Rc;

use freesky_api::Rect;
use gtk4::prelude::*;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use crate::{
    state::ViewState,
    strings,
    ui::{monitor_rect_for_window, window_size},
};

// Pill uses 10 px outer CSS margin for its shadow, landing 10 px from the top edge visually.
pub const INDICATOR_MARGIN_TOP: i32 = 0;

pub struct CaptureIndicator {
    window: gtk4::Window,
    layer_shell: bool,
    live_dot: gtk4::Box,
    screen_icon: gtk4::Image,
    mic_icon: gtk4::Image,
    label: gtk4::Label,
}

impl CaptureIndicator {
    pub fn new(
        app: &libadwaita::Application,
        layer_shell: bool,
        on_open_panel: impl Fn() + 'static,
        on_stop: impl Fn() + 'static,
        on_geometry_changed: impl Fn() + 'static,
    ) -> Rc<Self> {
        let window = gtk4::Window::builder()
            .application(app)
            .title(strings::A11Y_CAPTURE_PILL)
            .resizable(false)
            .decorated(false)
            .focusable(false)
            .build();
        window.add_css_class("freesky-indicator-window");
        window.update_property(&[gtk4::accessible::Property::Label(strings::A11Y_CAPTURE_PILL)]);

        if layer_shell {
            window.init_layer_shell();
            window.set_namespace(Some("freesky-indicator"));
            window.set_layer(Layer::Overlay);
            window.set_anchor(Edge::Top, true);
            window.set_margin(Edge::Top, INDICATOR_MARGIN_TOP);
            window.set_keyboard_mode(KeyboardMode::None);
            window.set_exclusive_zone(0);
        }

        let pill = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        pill.add_css_class("freesky-capture-pill");

        let status_btn = gtk4::Button::new();
        status_btn.add_css_class("flat");
        status_btn.set_focusable(false);
        let status_inner = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        status_inner.set_valign(gtk4::Align::Center);

        let live_dot = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        live_dot.add_css_class("freesky-live-dot");
        live_dot.set_valign(gtk4::Align::Center);
        status_inner.append(&live_dot);

        let screen_icon = gtk4::Image::from_icon_name("video-display-symbolic");
        screen_icon.set_pixel_size(14);
        status_inner.append(&screen_icon);

        let mic_icon = gtk4::Image::from_icon_name("audio-input-microphone-symbolic");
        mic_icon.set_pixel_size(14);
        status_inner.append(&mic_icon);

        let label = gtk4::Label::new(Some(strings::CAPTURING_SCREEN));
        label.add_css_class("freesky-capture-label");
        status_inner.append(&label);

        status_btn.set_child(Some(&status_inner));
        status_btn.connect_clicked(move |_| on_open_panel());
        pill.append(&status_btn);

        let stop_btn = gtk4::Button::with_label(strings::BTN_STOP);
        stop_btn.add_css_class("destructive-action");
        stop_btn.add_css_class("freesky-capture-stop");
        stop_btn.update_property(&[gtk4::accessible::Property::Label(strings::A11Y_CAPTURE_STOP)]);
        stop_btn.connect_clicked(move |_| on_stop());
        pill.append(&stop_btn);

        window.set_child(Some(&pill));

        let on_geom = Rc::new(on_geometry_changed);
        {
            let cb = on_geom.clone();
            window.connect_map(move |win| {
                let cb_layout = cb.clone();
                if let Some(surface) = win.surface() {
                    surface.connect_layout(move |_, _, _| cb_layout());
                }
                cb();
            });
        }
        {
            let cb = on_geom.clone();
            window.connect_unmap(move |_| cb());
        }

        Rc::new(Self { window, layer_shell, live_dot, screen_icon, mic_icon, label })
    }

    pub fn render(&self, state: &ViewState) {
        let should_show = state.show_floating_capture_pill();
        if !should_show {
            if self.window.is_visible() {
                self.window.set_visible(false);
            }
            return;
        }

        self.screen_icon.set_visible(state.capturing_screen && !state.is_task_active());
        self.mic_icon.set_visible(state.capturing_mic);
        if state.is_capturing() {
            self.live_dot.add_css_class("lit");
        } else {
            self.live_dot.remove_css_class("lit");
        }
        // One word while it works: the rest would change with every picture.
        let label = if state.is_task_active() { strings::STATUS_WORKING } else { state.capture_indicator_label() };
        self.label.set_text(label);
        if !self.window.is_visible() {
            self.window.set_visible(true);
        }
    }

    pub fn desktop_rect(&self) -> Option<Rect> {
        if !self.window.is_visible() {
            return None;
        }
        let mon = monitor_rect_for_window(&self.window)?;
        let (w, h) = window_size(&self.window).unwrap_or((220.0, 34.0));
        if self.layer_shell {
            Some(crate::state::top_center_layer_rect(mon, f64::from(INDICATOR_MARGIN_TOP), w, h))
        } else {
            None
        }
    }
}
