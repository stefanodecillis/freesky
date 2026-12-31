//! High-visibility confirmation card with a 400 ms accidental-input guard and
//! default focus on "Don't Allow".

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use freesky_api::{Rect, Risk, protocol::Picture};
use gtk4::{gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use crate::{
    state::{CONFIRMATION_INPUT_GUARD_MS, PendingConfirmation},
    strings,
    ui::{monitor_rect_for_window, panel::BAR_BOTTOM, window_size},
};

const CARD_WIDTH: i32 = 350;
/// The room around the card for its shadow, as in the style sheet.
const SHADOW: i32 = 22;
/// Just below the bar.
const MARGIN_TOP: i32 = BAR_BOTTOM + 6 - SHADOW;

struct ActiveCard {
    id: u64,
    /// Or when a key was pressed that was not meant for it.
    opened_at: Cell<Instant>,
}

/// `None` if it cannot be read.
fn texture(picture: &Picture) -> Option<gdk::Texture> {
    gdk::Texture::from_bytes(&glib::Bytes::from(&picture.jpeg[..])).ok()
}

pub struct ConfirmationCard {
    window: gtk4::Window,
    card: gtk4::Box,
    risk_badge: gtk4::Box,
    risk_icon: gtk4::Image,
    risk_label: gtk4::Label,
    message_label: gtk4::Label,
    explanation_label: gtk4::Label,
    /// The window it wants to do it in, if it works behind the user's. They may not see it.
    place: gtk4::Picture,
    voice_label: gtk4::Label,
    deny_btn: gtk4::Button,
    allow_btn: gtk4::Button,
    active: Rc<RefCell<Option<ActiveCard>>>,
}

impl ConfirmationCard {
    pub fn new(
        app: &libadwaita::Application,
        layer_shell: bool,
        on_answer: impl Fn(u64, bool) + 'static,
        on_geometry_changed: impl Fn() + 'static,
    ) -> Rc<Self> {
        let on_answer = Rc::new(on_answer);
        let active: Rc<RefCell<Option<ActiveCard>>> = Rc::new(RefCell::new(None));

        let window = gtk4::Window::builder()
            .application(app)
            .title(strings::CONFIRM_TITLE)
            .default_width(CARD_WIDTH)
            .resizable(false)
            .decorated(false)
            .build();
        window.add_css_class("freesky-confirm-window");
        window.update_property(&[gtk4::accessible::Property::Label(strings::A11Y_CONFIRM_WINDOW)]);

        if layer_shell {
            window.init_layer_shell();
            window.set_namespace(Some("freesky-confirmation"));
            window.set_layer(Layer::Overlay);
            // It hangs from the bar, which has turned to the same colour.
            window.set_anchor(Edge::Top, true);
            window.set_margin(Edge::Top, MARGIN_TOP);
            window.set_keyboard_mode(KeyboardMode::Exclusive);
            window.set_exclusive_zone(0);
        }

        let card = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        card.set_width_request(CARD_WIDTH);
        card.add_css_class("freesky-confirm-card");

        // Risk header badge (icon + explicit text, never colour alone)
        let risk_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        let risk_badge = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        risk_badge.add_css_class("freesky-risk-badge");
        let risk_icon = gtk4::Image::from_icon_name("dialog-warning-symbolic");
        risk_icon.set_pixel_size(15);
        risk_badge.append(&risk_icon);
        let risk_label = gtk4::Label::new(None);
        risk_badge.append(&risk_label);
        risk_row.append(&risk_badge);
        card.append(&risk_row);

        let message_label = gtk4::Label::new(None);
        message_label.add_css_class("freesky-confirm-message");
        message_label.set_xalign(0.0);
        message_label.set_wrap(true);
        message_label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
        card.append(&message_label);

        let explanation_label = gtk4::Label::new(None);
        explanation_label.add_css_class("freesky-confirm-sub");
        explanation_label.set_xalign(0.0);
        explanation_label.set_wrap(true);
        card.append(&explanation_label);

        let place = gtk4::Picture::new();
        place.set_content_fit(gtk4::ContentFit::Contain);
        place.set_size_request(-1, 200);
        place.update_property(&[gtk4::accessible::Property::Label(strings::INSIDE_PICTURE)]);
        place.set_visible(false);
        card.append(&place);

        let voice_label = gtk4::Label::new(Some(strings::CONFIRM_BY_VOICE));
        voice_label.add_css_class("freesky-confirm-sub");
        voice_label.set_xalign(0.0);
        voice_label.set_wrap(true);
        card.append(&voice_label);

        // The card has the keyboard. Nobody would know how to use it.
        let keys_label = gtk4::Label::new(Some(strings::CONFIRM_BY_KEYS));
        keys_label.add_css_class("freesky-confirm-sub");
        keys_label.set_xalign(0.0);
        keys_label.set_wrap(true);
        card.append(&keys_label);

        let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        actions.set_halign(gtk4::Align::End);
        actions.set_margin_top(4);

        let allow_btn = gtk4::Button::with_label(strings::CONFIRM_ALLOW_ONCE);
        allow_btn.set_sensitive(false);
        allow_btn.update_property(&[gtk4::accessible::Property::Label(strings::CONFIRM_ALLOW_ONCE)]);

        let deny_btn = gtk4::Button::with_label(strings::CONFIRM_DENY);
        deny_btn.add_css_class("suggested-action");
        deny_btn.set_sensitive(false);
        deny_btn.update_property(&[gtk4::accessible::Property::Label(strings::CONFIRM_DENY)]);

        // The safe one has the keyboard, and stands where the hand goes first. The same order as on macOS:
        // whoever uses both must not press the wrong one by habit.
        actions.append(&allow_btn);
        actions.append(&deny_btn);
        card.append(&actions);

        window.set_child(Some(&card));

        // Defense-in-depth: verify the 400 ms guard inside every click handler too.
        {
            let active = active.clone();
            let cb = on_answer.clone();
            deny_btn.connect_clicked(move |_| {
                if let Some(id) = ready_id(&active) {
                    cb(id, false);
                }
            });
        }
        {
            let active = active.clone();
            let cb = on_answer.clone();
            allow_btn.connect_clicked(move |_| {
                if let Some(id) = ready_id(&active) {
                    cb(id, true);
                }
            });
        }

        // Swallow all key events during the 400 ms guard window; Escape denies afterwards.
        {
            let active = active.clone();
            let cb = on_answer.clone();
            let key_ctrl = gtk4::EventControllerKey::new();
            key_ctrl.set_propagation_phase(gtk4::PropagationPhase::Capture);
            key_ctrl.connect_key_pressed(move |_, key, _, _| {
                let guard = active.borrow();
                let Some(card_state) = guard.as_ref() else {
                    return glib::Propagation::Proceed;
                };
                if card_state.opened_at.get().elapsed() < Duration::from_millis(CONFIRMATION_INPUT_GUARD_MS) {
                    // Somebody is typing for another window. Nothing counts until they have paused.
                    card_state.opened_at.set(Instant::now());
                    return glib::Propagation::Stop;
                }
                if key == gdk::Key::Escape {
                    let id = card_state.id;
                    drop(guard);
                    cb(id, false);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            window.add_controller(key_ctrl);
        }

        // Closing the window denies safely once open.
        {
            let active = active.clone();
            let cb = on_answer.clone();
            window.connect_close_request(move |_| {
                if let Some(card_state) = active.borrow().as_ref() {
                    cb(card_state.id, false);
                }
                glib::Propagation::Stop
            });
        }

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

        Rc::new(Self {
            window,
            card,
            risk_badge,
            risk_icon,
            risk_label,
            message_label,
            explanation_label,
            place,
            voice_label,
            deny_btn,
            allow_btn,
            active,
        })
    }

    /// `place`: what the window looks like that the agent works in, if it is in one.
    pub fn render(&self, confirmation: Option<&PendingConfirmation>, listening: bool, place: Option<&Picture>) {
        let Some(conf) = confirmation else {
            *self.active.borrow_mut() = None;
            if self.window.is_visible() {
                self.window.set_visible(false);
            }
            return;
        };

        self.voice_label.set_visible(listening);
        // Do not restart the 400 ms timer if the same confirmation is already displayed.
        if self.active.borrow().as_ref().is_some_and(|a| a.id == conf.id) {
            return;
        }

        if conf.is_high_risk() {
            self.card.add_css_class("high-risk");
            self.risk_badge.add_css_class("high-risk");
        } else {
            self.card.remove_css_class("high-risk");
            self.risk_badge.remove_css_class("high-risk");
        }
        self.risk_icon.set_icon_name(Some(match conf.risk {
            Risk::Delete => "user-trash-symbolic",
            Risk::Communicate => "mail-send-symbolic",
            Risk::Credential => "dialog-password-symbolic",
            // Not the shield, which stands for "all is safe".
            Risk::Security => "system-lock-screen-symbolic",
            _ => "dialog-warning-symbolic",
        }));

        let place = place.and_then(texture);
        self.place.set_visible(place.is_some());
        self.place.set_paintable(place.as_ref());
        self.risk_label.set_text(strings::risk_title(conf.risk));
        // The first line says what would happen, the others why that matters.
        let (what, details) = conf.message.split_once('\n').unwrap_or((&conf.message, ""));
        self.message_label.set_text(what);
        let explanation = strings::risk_explanation(conf.risk);
        self.explanation_label.set_text(format!("{details}\n{explanation}").trim_start());
        self.deny_btn.set_sensitive(false);
        self.allow_btn.set_sensitive(false);

        let id = conf.id;
        *self.active.borrow_mut() = Some(ActiveCard { id, opened_at: Cell::new(Instant::now()) });

        self.window.present();
        self.window.announce(&conf.message, gtk4::AccessibleAnnouncementPriority::High);

        let (active, deny, allow) = (self.active.clone(), self.deny_btn.clone(), self.allow_btn.clone());
        glib::timeout_add_local(Duration::from_millis(40), move || {
            if active.borrow().as_ref().is_none_or(|card| card.id != id) {
                return glib::ControlFlow::Break;
            }
            if ready_id(&active).is_none() {
                return glib::ControlFlow::Continue;
            }
            deny.set_sensitive(true);
            allow.set_sensitive(true);
            deny.grab_focus();
            glib::ControlFlow::Break
        });
    }

    pub fn desktop_rect(&self) -> Option<Rect> {
        if !self.window.is_visible() {
            return None;
        }
        let mon = monitor_rect_for_window(&self.window)?;
        let (w, h) = window_size(&self.window).unwrap_or((f64::from(CARD_WIDTH), 220.0));
        Some(crate::state::top_center_layer_rect(mon, f64::from(MARGIN_TOP), w, h))
    }
}

fn ready_id(active: &RefCell<Option<ActiveCard>>) -> Option<u64> {
    let guard = active.borrow();
    let card = guard.as_ref()?;
    if card.opened_at.get().elapsed() >= Duration::from_millis(CONFIRMATION_INPUT_GUARD_MS) {
        Some(card.id)
    } else {
        None
    }
}
