//! Answers and questions, written large on the desktop itself: no window around it, only a
//! dark haze that keeps the letters readable on whatever is behind them.

use std::{cell::RefCell, rc::Rc, time::Duration};

use freesky_api::Rect;
use gtk4::{cairo, gdk, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use crate::{
    state::{Canvas, CanvasKind},
    strings, style,
    ui::monitor_geometry,
};

/// The haze needs this much room around the text to fade away.
const HAZE: i32 = 90;
/// So much of it still belongs to the text for the pointer: the button to close it is there.
const REACH: i32 = 30;
/// The same as in the style sheet.
const LEAVING: Duration = Duration::from_millis(240);
/// From a few words to a page. The largest that fits is taken.
const SIZES: [(&str, f64); 6] = [
    ("canvas-1", 46.0),
    ("canvas-2", 39.0),
    ("canvas-3", 33.0),
    ("canvas-4", 28.0),
    ("canvas-5", 24.0),
    ("canvas-6", 21.0),
];
const DELAYS: [&str; 8] =
    ["canvas-d0", "canvas-d1", "canvas-d2", "canvas-d3", "canvas-d4", "canvas-d5", "canvas-d6", "canvas-d7"];

pub struct CanvasView {
    window: gtk4::Window,
    sheet: gtk4::Box,
    layer_shell: bool,
    /// Where it stands on its monitor.
    monitor: RefCell<Option<gdk::Monitor>>,
    shown: Rc<RefCell<Option<Canvas>>>,
}

impl CanvasView {
    pub fn new(
        app: &libadwaita::Application,
        layer_shell: bool,
        on_close: impl Fn() + 'static,
        on_hover: impl Fn(bool) + 'static,
        on_geometry_changed: impl Fn() + 'static,
    ) -> Rc<Self> {
        let on_close: Rc<dyn Fn()> = Rc::new(on_close);
        let window = gtk4::Window::builder()
            .application(app)
            .title(strings::CANVAS_TITLE)
            .resizable(false)
            .decorated(false)
            .build();
        window.add_css_class("freesky-canvas-window");
        if layer_shell {
            window.init_layer_shell();
            window.set_namespace(Some("freesky-canvas"));
            window.set_layer(Layer::Overlay);
            // It comes by itself, so it must not take the keyboard from what the user is doing.
            window.set_keyboard_mode(KeyboardMode::OnDemand);
            window.set_exclusive_zone(0);
        }
        let sheet = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        sheet.add_css_class("freesky-canvas");
        let haze = gtk4::DrawingArea::new();
        haze.set_draw_func(|_, context, width, height| draw_haze(context, width, height));
        haze.add_css_class("canvas-haze");
        let layers = gtk4::Overlay::new();
        layers.set_child(Some(&haze));
        layers.add_overlay(&sheet);
        layers.set_measure_overlay(&sheet, true);
        layers.add_css_class("canvas-layers");
        // Like at the bar: there for whoever reaches for it.
        let close = gtk4::Button::from_icon_name("window-close-symbolic");
        close.add_css_class("bar-corner");
        close.set_halign(gtk4::Align::Start);
        close.set_valign(gtk4::Align::Start);
        close.set_margin_start(HAZE - REACH + 2);
        close.set_margin_top(HAZE - REACH + 2);
        close.set_tooltip_text(Some(strings::CANVAS_CLOSE));
        close.update_property(&[gtk4::accessible::Property::Label(strings::CANVAS_CLOSE)]);
        close.connect_clicked({
            let on_close = on_close.clone();
            move |_| on_close()
        });
        layers.add_overlay(&close);
        let pointer = gtk4::EventControllerMotion::new();
        pointer.connect_contains_pointer_notify(move |pointer| on_hover(pointer.contains_pointer()));
        layers.add_controller(pointer);
        window.set_child(Some(&layers));

        let keys = gtk4::EventControllerKey::new();
        keys.connect_key_pressed({
            let on_close = on_close.clone();
            move |_, key, _, _| {
                if key == gdk::Key::Escape {
                    on_close();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        });
        window.add_controller(keys);
        window.connect_close_request({
            let on_close = on_close.clone();
            move |_| {
                on_close();
                glib::Propagation::Stop
            }
        });
        let on_geometry_changed = Rc::new(on_geometry_changed);
        window.connect_map({
            let changed = on_geometry_changed.clone();
            move |window| {
                let Some(surface) = window.surface() else { return };
                let (moved, window) = (changed.clone(), window.downgrade());
                surface.connect_layout(move |surface, width, height| {
                    // Beside the text, a click is for what is behind the haze.
                    if window.upgrade().is_some_and(|window| window.is_visible()) {
                        let edge = HAZE - REACH;
                        let inside = |length: i32| (length - 2 * edge).max(1);
                        let text = cairo::RectangleInt::new(edge, edge, inside(width), inside(height));
                        surface.set_input_region(Some(&cairo::Region::create_rectangle(&text)));
                    }
                    moved();
                });
                changed();
            }
        });
        window.connect_unmap(move |_| on_geometry_changed());
        Rc::new(Self { window, sheet, layer_shell, monitor: RefCell::default(), shown: Rc::default() })
    }

    /// `monitor`: where FreeSky's panel is. `working`: the next thing to happen may be a picture of
    /// the screen for the agent, so nothing may linger.
    pub fn render(&self, canvas: Option<&Canvas>, monitor: Option<gdk::Monitor>, working: bool) {
        if canvas.is_none() && working {
            self.window.set_visible(false);
        }
        if self.shown.borrow().as_ref() == canvas {
            return;
        }
        *self.shown.borrow_mut() = canvas.cloned();
        let Some(canvas) = canvas else {
            self.window.add_css_class("leaving");
            let (window, shown) = (self.window.clone(), self.shown.clone());
            let after = if style::animations_enabled() { LEAVING } else { Duration::ZERO };
            glib::timeout_add_local_once(after, move || {
                if shown.borrow().is_none() {
                    window.set_visible(false);
                }
            });
            return;
        };
        self.window.remove_css_class("leaving");
        let monitor = monitor.or_else(|| gdk::Display::default()?.monitors().item(0)?.downcast().ok());
        let screen = monitor.as_ref().map_or(Rect::new(0.0, 0.0, 1280.0, 800.0), monitor_geometry);
        *self.monitor.borrow_mut() = monitor.clone();

        while let Some(child) = self.sheet.first_child() {
            self.sheet.remove(&child);
        }
        let is_answer = canvas.kind == CanvasKind::Answer;
        let text = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let blocks = blocks(&canvas.text);
        for (n, block) in blocks.iter().enumerate() {
            let line = line(block, !is_answer);
            line.add_css_class(DELAYS[n.min(DELAYS.len() - 1)]);
            text.append(&line);
        }
        let scroller = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&text)
            .build();
        self.sheet.append(&scroller);

        // Lines of more than some fifty letters are hard to follow.
        let width = if is_answer { (screen.w * 0.56).min(1100.0) } else { (screen.w * 0.6).min(1000.0) };
        let room = screen.h * if is_answer { 0.8 } else { 0.4 };
        let mut wide = width;
        let mut size = SIZES[SIZES.len() - 1].0;
        for (name, letters) in SIZES {
            let needed = measure(&self.window, &blocks, letters, width);
            wide = needed.0.min(width);
            if needed.1 <= room {
                size = name;
                break;
            }
        }
        text.set_width_request(wide.ceil() as i32);
        SIZES.iter().for_each(|(other, _)| self.sheet.remove_css_class(other));
        self.sheet.add_css_class(size);
        scroller.set_max_content_height(room as i32);

        if self.layer_shell {
            self.window.set_monitor(monitor.as_ref());
            // An answer hangs at the left like on a wall, a question runs below like a subtitle.
            self.window.set_anchor(Edge::Left, is_answer);
            self.window.set_margin(Edge::Left, if is_answer { (screen.w * 0.05) as i32 - HAZE } else { 0 });
            self.window.set_anchor(Edge::Bottom, !is_answer);
            self.window.set_margin(Edge::Bottom, if is_answer { 0 } else { (screen.h * 0.09) as i32 - HAZE });
        }
        // Without this it keeps the size of what was there before.
        self.window.set_default_size(-1, -1);
        self.window.present();
    }

    pub fn desktop_rect(&self) -> Option<Rect> {
        if !self.window.is_visible() {
            return None;
        }
        let screen = monitor_geometry(self.monitor.borrow().as_ref()?);
        let haze = f64::from(HAZE);
        let (width, height) = (f64::from(self.window.width()), f64::from(self.window.height()));
        let is_answer = self.shown.borrow().as_ref().is_some_and(|canvas| canvas.kind == CanvasKind::Answer);
        let (x, y) = if is_answer {
            (screen.w * 0.05 - haze, (screen.h - height) / 2.0)
        } else {
            ((screen.w - width) / 2.0, screen.h * 0.91 + haze - height)
        };
        let text = (width - 2.0 * haze, height - 2.0 * haze);
        (text.0 > 0.0 && text.1 > 0.0).then(|| Rect::new(screen.x + x + haze, screen.y + y + haze, text.0, text.1))
    }
}

#[derive(Debug, PartialEq)]
enum Block<'a> {
    Title(&'a str),
    Point(&'a str, &'a str),
    Text(&'a str),
    /// Where the list above it is from.
    Source(&'a str),
}

/// The little Markdown that models write without being asked.
fn blocks(text: &str) -> Vec<Block<'_>> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    let point = |line: &'_ str| -> Option<(usize, usize)> {
        if ["- ", "• ", "* "].iter().any(|mark| line.starts_with(mark)) {
            return Some((0, line.chars().next()?.len_utf8()));
        }
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        let numbered = (1..=2).contains(&digits) && [". ", ") "].iter().any(|mark| line[digits..].starts_with(mark));
        numbered.then_some((digits, digits + 1))
    };
    let mut found = Vec::new();
    for (n, line) in lines.iter().enumerate() {
        let bare = line.trim_start_matches('#').trim_start();
        found.push(if let Some((number, mark)) = point(line) {
            Block::Point(&line[..number], line[mark..].trim_start())
        } else if bare.len() < line.len() {
            Block::Title(bare)
        } else if n == 0 && line.chars().count() <= 120 && lines.get(1).is_some_and(|next| point(next).is_some()) {
            // "The news of today:" is what the list below is called.
            Block::Title(line.trim_end_matches(':'))
        } else {
            Block::Text(line)
        });
    }
    if let [.., Block::Point(..), last] = &mut found[..]
        && let Block::Text(text) = *last
    {
        *last = Block::Source(text);
    }
    found
}

/// How wide and high the blocks are in letters of that size. The widgets do not know yet: they
/// learn about their style only when they are shown. The numbers are those of the style sheet.
fn measure(window: &gtk4::Window, blocks: &[Block], size: f64, width: f64) -> (f64, f64) {
    let scale = f64::from(gtk4::pango::SCALE);
    let layout = window.create_pango_layout(None);
    let mut font = window.pango_context().font_description().unwrap_or_default();
    let mut needs = |text: &str, letters: f64, indent: f64, weight, below: f64| {
        font.set_absolute_size(size * letters * scale);
        font.set_weight(weight);
        layout.set_font_description(Some(&font));
        layout.set_width(((width - indent) * scale) as i32);
        layout.set_wrap(gtk4::pango::WrapMode::WordChar);
        layout.set_markup(&bold(text));
        let (wide, high) = layout.pixel_size();
        // Rounding must not break a line that has just fitted.
        (f64::from(wide) + indent + 4.0, f64::from(high) + size * below)
    };
    let (normal, heavy) = (gtk4::pango::Weight::Normal, gtk4::pango::Weight::Bold);
    let all = blocks.iter().map(|block| match block {
        Block::Title(text) => needs(text, 1.22, 0.0, heavy, 0.55),
        Block::Point(_, text) => needs(text, 1.0, size * 1.6, normal, 0.5),
        Block::Text(text) => needs(text, 1.0, 0.0, normal, 0.5),
        Block::Source(text) => needs(text, 0.62, 0.0, normal, 0.4),
    });
    all.fold((0.0, 0.0), |(wide, high), (w, h)| (f64::max(wide, w), high + h))
}

/// Dark enough behind the text for white letters on a white window, and gone at the edge.
fn draw_haze(context: &cairo::Context, width: i32, height: i32) {
    const DARKNESS: f64 = 0.88;
    let (w, h, r) = (f64::from(width), f64::from(height), f64::from(HAZE));
    let fading = |gradient: &cairo::Gradient| {
        for n in 0..=16 {
            let t = f64::from(n) / 16.0;
            let smooth = 1.0 - t * t * (3.0 - 2.0 * t);
            gradient.add_color_stop_rgba(t, 0.04, 0.047, 0.067, DARKNESS * smooth);
        }
    };
    // The pieces share edges on whole pixels, so none of them may be softened.
    context.set_antialias(cairo::Antialias::None);
    let fill = |gradient: &cairo::Gradient, x: f64, y: f64, w: f64, h: f64| {
        context.rectangle(x, y, w, h);
        let _ = context.set_source(gradient);
        let _ = context.fill();
    };
    context.set_source_rgba(0.04, 0.047, 0.067, DARKNESS);
    context.rectangle(r, r, w - 2.0 * r, h - 2.0 * r);
    let _ = context.fill();
    for (x0, y0, x1, y1, area) in [
        (r, 0.0, 0.0, 0.0, (0.0, r, r, h - 2.0 * r)),
        (w - r, 0.0, w, 0.0, (w - r, r, r, h - 2.0 * r)),
        (0.0, r, 0.0, 0.0, (r, 0.0, w - 2.0 * r, r)),
        (0.0, h - r, 0.0, h, (r, h - r, w - 2.0 * r, r)),
    ] {
        let gradient = cairo::LinearGradient::new(x0, y0, x1, y1);
        fading(&gradient);
        fill(&gradient, area.0, area.1, area.2, area.3);
    }
    for (x, y, left, top) in
        [(r, r, 0.0, 0.0), (w - r, r, w - r, 0.0), (r, h - r, 0.0, h - r), (w - r, h - r, w - r, h - r)]
    {
        let gradient = cairo::RadialGradient::new(x, y, 0.0, x, y, r);
        fading(&gradient);
        fill(&gradient, left, top, r, r);
    }
}

fn line(block: &Block, centred: bool) -> gtk4::Widget {
    let label = |text: &str| {
        let label = gtk4::Label::new(None);
        label.set_markup(&bold(text));
        label.set_xalign(if centred { 0.5 } else { 0.0 });
        label.set_justify(if centred { gtk4::Justification::Center } else { gtk4::Justification::Left });
        label.set_wrap(true);
        label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
        label.set_hexpand(true);
        label
    };
    match block {
        Block::Title(text) => {
            let title = label(text);
            title.add_css_class("canvas-title");
            title.upcast()
        }
        Block::Text(text) => {
            let text = label(text);
            text.add_css_class("canvas-text");
            text.upcast()
        }
        Block::Source(text) => {
            let text = label(text);
            text.add_css_class("canvas-source");
            text.upcast()
        }
        Block::Point(number, text) => {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            row.add_css_class("canvas-point");
            let mark = gtk4::Label::new(Some(if number.is_empty() { "•" } else { number }));
            mark.add_css_class("canvas-mark");
            mark.set_valign(gtk4::Align::Start);
            row.append(&mark);
            row.append(&label(text));
            row.upcast()
        }
    }
}

fn bold(text: &str) -> String {
    let parts: Vec<_> = text.split("**").map(|part| glib::markup_escape_text(part).to_string()).collect();
    if parts.len() % 2 == 0 {
        return glib::markup_escape_text(text).to_string();
    }
    parts.iter().enumerate().map(|(n, part)| if n % 2 == 1 { format!("<b>{part}</b>") } else { part.clone() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stars_become_bold_and_nothing_else_is_markup() {
        assert_eq!(bold("**A & B** <i>"), "<b>A &amp; B</b> &lt;i&gt;");
        assert_eq!(bold("2 ** 3"), "2 ** 3");
    }

    #[test]
    fn a_list_has_a_title_and_points() {
        assert_eq!(
            blocks("Today:\n\n- **One**: a\n\n• Two\n12) Three\n\nSource: x"),
            [
                Block::Title("Today"),
                Block::Point("", "**One**: a"),
                Block::Point("", "Two"),
                Block::Point("12", "Three"),
                Block::Source("Source: x")
            ]
        );
        assert_eq!(blocks("## News\n1.5 million"), [Block::Title("News"), Block::Text("1.5 million")]);
        assert_eq!(blocks("It is 12.\nReally."), [Block::Text("It is 12."), Block::Text("Really.")]);
        assert_eq!(blocks("-5 °C"), [Block::Text("-5 °C")]);
    }
}
