//! What the user wanted to know, on a card of its own that stays until they close it or ask
//! for something else.

use std::{cell::RefCell, rc::Rc};

use freesky_api::Rect;
use gtk4::{gdk, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use crate::{
    state::Answer,
    strings,
    ui::{monitor_rect_for_window, window_size},
};

const WIDTH: i32 = 460;
const MARGIN: i32 = 24;

pub struct AnswerCard {
    window: gtk4::Window,
    question: gtk4::Label,
    text: gtk4::Label,
    scroller: gtk4::ScrolledWindow,
    close: gtk4::Button,
    shown: RefCell<Option<Answer>>,
}

impl AnswerCard {
    pub fn new(
        app: &libadwaita::Application,
        layer_shell: bool,
        on_close: impl Fn() + 'static,
        on_geometry_changed: impl Fn() + 'static,
    ) -> Rc<Self> {
        let on_close = Rc::new(on_close);
        let window = gtk4::Window::builder()
            .application(app)
            .title(strings::ANSWER_TITLE)
            .default_width(WIDTH)
            .resizable(false)
            .decorated(false)
            .build();
        window.add_css_class("freesky-confirm-window");
        if layer_shell {
            window.init_layer_shell();
            window.set_namespace(Some("freesky-answer"));
            window.set_layer(Layer::Top);
            for edge in [Edge::Top, Edge::Left] {
                window.set_anchor(edge, true);
                window.set_margin(edge, MARGIN);
            }
            // It comes by itself, so it must not take the keyboard from what the user is doing.
            window.set_keyboard_mode(KeyboardMode::OnDemand);
            window.set_exclusive_zone(0);
        }

        let card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
        card.set_width_request(WIDTH);
        card.add_css_class("freesky-confirm-card");
        card.add_css_class("answer");
        let question = gtk4::Label::new(None);
        question.add_css_class("dim-label");
        question.set_xalign(0.0);
        question.set_wrap(true);
        question.set_lines(2);
        question.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        card.append(&question);

        let text = gtk4::Label::new(None);
        text.set_xalign(0.0);
        text.set_yalign(0.0);
        text.set_wrap(true);
        text.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
        text.set_selectable(true);
        let scroller = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(520)
            .child(&text)
            .build();
        card.append(&scroller);

        let actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        actions.set_halign(gtk4::Align::End);
        let copy = gtk4::Button::with_label(strings::ANSWER_COPY);
        let close = gtk4::Button::with_label(strings::ANSWER_CLOSE);
        close.add_css_class("suggested-action");
        actions.append(&copy);
        actions.append(&close);
        card.append(&actions);
        window.set_child(Some(&card));

        copy.connect_clicked({
            let text = text.clone();
            move |button| button.clipboard().set_text(&text.text())
        });
        close.connect_clicked({
            let on_close = on_close.clone();
            move |_| on_close()
        });
        let keys = gtk4::EventControllerKey::new();
        keys.connect_key_pressed({
            let on_close = on_close.clone();
            move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    on_close();
                    return gtk4::glib::Propagation::Stop;
                }
                gtk4::glib::Propagation::Proceed
            }
        });
        window.add_controller(keys);
        window.connect_close_request(move |_| {
            on_close();
            gtk4::glib::Propagation::Stop
        });
        let on_geometry_changed = Rc::new(on_geometry_changed);
        window.connect_map({
            let changed = on_geometry_changed.clone();
            move |window| {
                if let Some(surface) = window.surface() {
                    let changed = changed.clone();
                    surface.connect_layout(move |_, _, _| changed());
                }
                changed();
            }
        });
        window.connect_unmap(move |_| on_geometry_changed());
        Rc::new(Self { window, question, text, scroller, close, shown: RefCell::new(None) })
    }

    pub fn render(&self, answer: Option<&Answer>) {
        if self.shown.borrow().as_ref() == answer {
            return;
        }
        *self.shown.borrow_mut() = answer.cloned();
        let Some(answer) = answer else { return self.window.set_visible(false) };
        self.question.set_text(&answer.question);
        self.question.set_visible(!answer.question.is_empty());
        self.text.set_markup(&bold(&answer.text));
        self.scroller.vadjustment().set_value(0.0);
        self.window.present();
        // A label that gets the focus selects all of its text.
        self.close.grab_focus();
        self.text.select_region(0, 0);
    }

    pub fn desktop_rect(&self) -> Option<Rect> {
        if !self.window.is_visible() {
            return None;
        }
        let monitor = monitor_rect_for_window(&self.window)?;
        let (width, height) = window_size(&self.window).unwrap_or((f64::from(WIDTH), 220.0));
        let margin = f64::from(MARGIN);
        Some(Rect::new(monitor.x + margin, monitor.y + margin, width, height))
    }
}

/// The one kind of Markdown models cannot do without.
fn bold(text: &str) -> String {
    let parts: Vec<_> = text.split("**").map(|part| gtk4::glib::markup_escape_text(part).to_string()).collect();
    if parts.len() % 2 == 0 {
        return gtk4::glib::markup_escape_text(text).to_string();
    }
    parts.iter().enumerate().map(|(n, part)| if n % 2 == 1 { format!("<b>{part}</b>") } else { part.clone() }).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn stars_become_bold_and_nothing_else_is_markup() {
        assert_eq!(super::bold("**A & B** <i>"), "<b>A &amp; B</b> &lt;i&gt;");
        assert_eq!(super::bold("2 ** 3"), "2 ** 3");
    }
}
