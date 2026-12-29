//! Answers, written large on the screen itself, which darkens for them as a whole. There is no window
//! and no box around them.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use freesky_api::Rect;
use gtk4::{cairo, gdk, glib, graphene, pango, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use crate::{
    answer::{Block, blocks, shares},
    state::Canvas,
    strings, style,
    ui::{monitor_geometry, shade::Shade},
};

/// So much around the text still belongs to it for the pointer: the button to close it is there.
const REACH: i32 = 30;
/// The same as in the style sheet.
const LEAVING: Duration = Duration::from_millis(240);
/// Whoever was just about to click somewhere has not seen it yet.
const NOTICED: Duration = Duration::from_millis(600);
/// From a few words to a page. The largest that fits is taken. The first two are only for a fact.
const SIZES: [(&str, f64); 8] = [
    ("canvas-1", 92.0),
    ("canvas-2", 74.0),
    ("canvas-3", 58.0),
    ("canvas-4", 49.0),
    ("canvas-5", 41.0),
    ("canvas-6", 35.0),
    ("canvas-7", 29.0),
    ("canvas-8", 24.0),
];
/// In smaller letters it may take more than one line.
const SMALLEST_FACT: f64 = 29.0;
/// So long the button says that it has copied.
const COPIED: Duration = Duration::from_millis(1400);
/// Between the columns of a table, and around code, in letters.
const GAP: f64 = 1.2;
const CODE: f64 = 0.72;
/// In the letters of the code.
const CODE_ROOM: f64 = 0.8;
/// At its right, for the button to copy it.
const COPY_ROOM: f64 = 60.0;
const DELAYS: [&str; 8] =
    ["canvas-d0", "canvas-d1", "canvas-d2", "canvas-d3", "canvas-d4", "canvas-d5", "canvas-d6", "canvas-d7"];

/// One part of the bar, counted from the middle of the upper edge of the screen.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub place: Rect,
    /// How round its corners are, if it can be seen. What cannot, may still be clicked.
    pub corners: Option<f32>,
}

/// What it needs to know of the rest of the screen.
#[derive(Default)]
pub struct Around {
    /// Where FreeSky's bar is.
    pub monitor: Option<gdk::Monitor>,
    /// The answer goes with drawings on the screen, so that has to stay bright and in reach.
    pub drawn: bool,
}

pub struct CanvasView {
    window: gtk4::Window,
    layers: gtk4::Overlay,
    /// The text with its corner.
    writing: gtk4::Overlay,
    sheet: gtk4::Box,
    layer_shell: bool,
    around: RefCell<Around>,
    shade: Shade,
    bar: RefCell<Vec<Part>>,
    shown: Rc<RefCell<Option<Canvas>>>,
    shown_at: Cell<Instant>,
}

impl CanvasView {
    pub fn new(
        app: &libadwaita::Application,
        layer_shell: bool,
        on_close: impl Fn() + 'static,
        on_reading: impl Fn(bool) + 'static,
        on_geometry_changed: impl Fn() + 'static,
    ) -> Rc<Self> {
        let on_close: Rc<dyn Fn()> = Rc::new(on_close);
        let window = gtk4::Window::builder().application(app).title(strings::CANVAS_TITLE).decorated(false).build();
        window.add_css_class("freesky-canvas-window");
        if layer_shell {
            window.init_layer_shell();
            window.set_namespace(Some("freesky-canvas"));
            window.set_layer(Layer::Overlay);
            // It comes by itself, so it must not take the keyboard from what the user is doing. Sway would
            // give it the keyboard at once if it could have it at all.
            window.set_keyboard_mode(KeyboardMode::None);
            // The panels of the desktop stay as they are, and push it down as far as they do the bar.
            window.set_exclusive_zone(0);
            [Edge::Top, Edge::Right, Edge::Bottom, Edge::Left].iter().for_each(|edge| window.set_anchor(*edge, true));
        }
        let shade = Shade::new();
        shade.add_css_class("canvas-shade");
        let sheet = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        sheet.add_css_class("freesky-canvas");
        let writing = gtk4::Overlay::new();
        writing.set_child(Some(&sheet));
        writing.add_css_class("canvas-writing");
        writing.set_halign(gtk4::Align::Start);
        writing.set_valign(gtk4::Align::Center);
        let layers = gtk4::Overlay::new();
        layers.set_child(Some(&shade));
        layers.add_overlay(&writing);
        layers.add_css_class("canvas-layers");
        // Like at the bar: there for whoever reaches for it.
        let close = gtk4::Button::from_icon_name("window-close-symbolic");
        close.add_css_class("bar-corner");
        close.set_halign(gtk4::Align::Start);
        close.set_valign(gtk4::Align::Start);
        close.set_tooltip_text(Some(strings::CANVAS_CLOSE));
        close.update_property(&[gtk4::accessible::Property::Label(strings::CANVAS_CLOSE)]);
        close.connect_clicked({
            let on_close = on_close.clone();
            move |_| on_close()
        });
        writing.add_overlay(&close);
        window.set_child(Some(&layers));

        // Whoever has the pointer on it, or the keyboard in it, is still reading.
        let pointer = gtk4::EventControllerMotion::new();
        let report: Rc<dyn Fn()> = {
            let (pointer, window) = (pointer.clone(), window.downgrade());
            Rc::new(move || {
                let has_keyboard = window.upgrade().is_some_and(|window| window.is_active());
                on_reading(has_keyboard || pointer.contains_pointer());
            })
        };
        pointer.connect_contains_pointer_notify({
            let report = report.clone();
            move |_| report()
        });
        if layer_shell {
            let window = window.downgrade();
            pointer.connect_enter(move |_, _, _| {
                window.upgrade().inspect(|window| window.set_keyboard_mode(KeyboardMode::OnDemand));
            });
        }
        writing.add_controller(pointer);
        window.connect_is_active_notify(move |_| report());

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

        let view = Rc::new(Self {
            window,
            layers,
            writing,
            sheet,
            layer_shell,
            around: RefCell::default(),
            shade,
            bar: RefCell::default(),
            shown: Rc::default(),
            shown_at: Cell::new(Instant::now()),
        });
        let beside = gtk4::GestureClick::new();
        beside.connect_released({
            let view = Rc::downgrade(&view);
            move |_, _, _, _| {
                if view.upgrade().is_some_and(|view| view.shown_at.get().elapsed() >= NOTICED) {
                    on_close();
                }
            }
        });
        view.shade.add_controller(beside);
        let on_geometry_changed = Rc::new(on_geometry_changed);
        view.window.connect_map({
            let (changed, view) = (on_geometry_changed.clone(), Rc::downgrade(&view));
            move |window| {
                let Some(surface) = window.surface() else { return };
                let (moved, view) = (changed.clone(), view.clone());
                surface.connect_layout(move |_, _, _| {
                    if let Some(view) = view.upgrade() {
                        view.let_through();
                    }
                    moved();
                });
                changed();
            }
        });
        view.window.connect_unmap(move |_| on_geometry_changed());
        view
    }

    /// What there is of FreeSky's bar now.
    pub fn leave_out(&self, bar: Vec<Part>) {
        if *self.bar.borrow() != bar {
            self.bar.replace(bar);
            self.let_through();
        }
    }

    /// For whoever reads a long one without a pointer. It goes back when the answer is closed.
    pub fn take_keyboard(&self) {
        if !self.window.is_visible() {
            return;
        }
        if self.layer_shell {
            self.window.set_keyboard_mode(KeyboardMode::Exclusive);
        }
        self.window.present();
        self.sheet.child_focus(gtk4::DirectionType::TabForward);
    }

    /// The bar stays in reach, although this lies over it, and so does all of the screen if something is
    /// pointed out on it.
    fn let_through(&self) {
        let Some(surface) = self.window.surface().filter(|_| self.window.is_visible()) else { return };
        let around = self.around.borrow();
        let area = |r: Rect| {
            cairo::RectangleInt::new(r.x.floor() as i32, r.y.floor() as i32, r.w.ceil() as i32, r.h.ceil() as i32)
        };
        let region = if around.drawn {
            let Some(text) = self.writing.compute_bounds(&self.window) else { return };
            let (x, y) = (f64::from(text.x()), f64::from(text.y()));
            cairo::Region::create_rectangle(&area(Rect::new(x, y, f64::from(text.width()), f64::from(text.height()))))
        } else {
            let region = cairo::Region::create_rectangle(&cairo::RectangleInt::new(0, 0, i32::MAX, i32::MAX));
            // Both hang in the middle of the same edge.
            let middle = f64::from(self.window.width()) / 2.0;
            let mut seen = Vec::new();
            for Part { place, corners } in &*self.bar.borrow() {
                let place = Rect::new(place.x + middle, place.y, place.w, place.h);
                let _ = region.subtract_rectangle(&area(place));
                let (x, y, w, h) = (place.x as f32, place.y as f32, place.w as f32, place.h as f32);
                seen.extend(corners.map(|radius| (graphene::Rect::new(x, y, w, h), radius)));
            }
            self.shade.leave_out(seen);
            region
        };
        surface.set_input_region(Some(&region));
    }

    /// `working`: the next thing to happen may be a picture of the screen for the agent, so nothing may
    /// linger.
    pub fn render(&self, canvas: Option<&Canvas>, around: Around, working: bool) {
        if canvas.is_none() && working {
            self.window.set_visible(false);
        }
        if self.shown.borrow().as_ref() == canvas {
            if canvas.is_some() {
                let monitor = self.around.borrow().monitor.clone();
                self.surround(Around { monitor, ..around });
            }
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
        self.shown_at.set(Instant::now());
        let monitor = around.monitor.clone().or_else(|| gdk::Display::default()?.monitors().item(0)?.downcast().ok());
        let screen = monitor.as_ref().map_or(Rect::new(0.0, 0.0, 1280.0, 800.0), monitor_geometry);

        gtk4::prelude::GtkWindowExt::set_focus(&self.window, None::<&gtk4::Widget>);
        while let Some(child) = self.sheet.first_child() {
            self.sheet.remove(&child);
        }
        let blocks = blocks(&canvas.text);
        let is_fact = matches!(blocks[..], [Block::Fact(_)]);
        let sizes = if is_fact { &SIZES[..] } else { &SIZES[2..] };
        let room = screen.h * 0.78;
        let fits = |letters: f64| {
            // Lines of more than some seventy letters are hard to follow.
            let width = (screen.w * 0.72).min(letters * 36.0);
            let (wide, high) = measure(&self.window, &blocks, letters, width);
            // A fact is seen at a glance only in one line.
            let is_one_line = letters < SMALLEST_FACT || high < letters * 2.0;
            (wide.min(width), high <= room && (is_one_line || !is_fact))
        };
        let found = sizes.iter().map(|(name, letters)| (*name, *letters, fits(*letters))).find(|(.., (_, fits))| *fits);
        let (name, letters) = *sizes.last().expect("there are sizes");
        let (size, letters, (wide, _)) = found.unwrap_or_else(|| (name, letters, fits(letters)));

        let text = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        for (n, block) in blocks.iter().enumerate() {
            let line = line(&self.window, block, letters, wide);
            line.add_css_class(DELAYS[n.min(DELAYS.len() - 1)]);
            text.append(&line);
        }
        // The room around it counts as well.
        text.set_width_request(wide.ceil() as i32 + 2 * REACH);
        text.add_css_class("canvas-lines");
        let scroller = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(room as i32 + 2 * REACH)
            .child(&text)
            .build();
        self.sheet.append(&scroller);
        SIZES.iter().for_each(|(other, _)| self.sheet.remove_css_class(other));
        self.sheet.add_css_class(size);

        // It hangs at the left like on a wall.
        self.writing.set_margin_start((screen.w * 0.06) as i32 - REACH);
        if self.layer_shell {
            self.window.set_monitor(monitor.as_ref());
            self.window.set_keyboard_mode(KeyboardMode::None);
        } else {
            self.window.maximize();
        }
        self.surround(Around { monitor, ..around });
        self.window.present();
        self.window.announce(&spoken(&blocks), gtk4::AccessibleAnnouncementPriority::Medium);
    }

    fn surround(&self, around: Around) {
        if around.drawn {
            self.layers.add_css_class("bare");
        } else {
            self.layers.remove_css_class("bare");
        }
        self.around.replace(around);
        self.let_through();
        // Where the text is, is known only after the next frame.
        let left = Cell::new(3);
        self.window.add_tick_callback({
            let window = self.window.downgrade();
            move |_, _| {
                if let Some(surface) = window.upgrade().and_then(|window| window.surface()) {
                    surface.request_layout();
                }
                left.set(left.get() - 1);
                if left.get() > 0 { glib::ControlFlow::Continue } else { glib::ControlFlow::Break }
            }
        });
    }

    /// Where the agent must not click.
    pub fn desktop_rect(&self) -> Option<Rect> {
        if !self.window.is_visible() {
            return None;
        }
        let around = self.around.borrow();
        let screen = monitor_geometry(around.monitor.as_ref()?);
        if !around.drawn {
            return Some(screen);
        }
        let text = self.writing.compute_bounds(&self.window)?;
        let (x, y) = (screen.x + f64::from(text.x()), screen.y + f64::from(text.y()));
        Some(Rect::new(x, y, f64::from(text.width()), f64::from(text.height())))
    }
}

/// For whoever does not see it.
fn spoken(blocks: &[Block]) -> String {
    let plain = |text: &str| text.replace("**", "").replace('`', "");
    let line = |block: &Block| match block {
        Block::Fact(text) | Block::Title(text) | Block::Text(text) | Block::Aside(text) => plain(text),
        Block::Point(number, text) => {
            if number.is_empty() {
                plain(text)
            } else {
                format!("{number}. {}", plain(text))
            }
        }
        Block::Table(rows) => rows.iter().map(|row| plain(&row.join(", "))).collect::<Vec<_>>().join(". "),
        Block::Code(code) => code.clone(),
    };
    blocks.iter().map(line).collect::<Vec<_>>().join(".\n").replace("..\n", ".\n")
}

/// Measures text before there are widgets with it: those learn about their style only when they are
/// shown. The numbers are those of the style sheet.
struct Ruler {
    layout: pango::Layout,
    font: pango::FontDescription,
}

impl Ruler {
    fn new(window: &gtk4::Window) -> Self {
        Self {
            layout: window.create_pango_layout(None),
            font: window.pango_context().font_description().unwrap_or_default(),
        }
    }

    /// `room`: how long a line may be. Without it, none is broken.
    fn size(&mut self, text: &str, letters: f64, is_bold: bool, room: Option<f64>) -> (f64, f64) {
        self.font.set_absolute_size(letters * f64::from(pango::SCALE));
        self.font.set_weight(if is_bold { pango::Weight::Bold } else { pango::Weight::Normal });
        self.layout.set_font_description(Some(&self.font));
        self.layout.set_width(room.map_or(-1, |room| (room * f64::from(pango::SCALE)) as i32));
        self.layout.set_wrap(pango::WrapMode::WordChar);
        self.layout.set_markup(&markup(text));
        let (wide, high) = self.layout.pixel_size();
        // Rounding must not break a line that has just fitted.
        (f64::from(wide) + 4.0, f64::from(high))
    }

    fn code(&mut self, code: &str, letters: f64, room: Option<f64>) -> (f64, f64) {
        let family = self.font.family();
        self.font.set_family("monospace");
        self.layout.set_attributes(None);
        self.font.set_absolute_size(letters * f64::from(pango::SCALE));
        self.font.set_weight(pango::Weight::Normal);
        self.layout.set_font_description(Some(&self.font));
        self.layout.set_width(room.map_or(-1, |room| (room * f64::from(pango::SCALE)) as i32));
        self.layout.set_wrap(pango::WrapMode::WordChar);
        self.layout.set_text(code);
        let (wide, high) = self.layout.pixel_size();
        family.inspect(|family| self.font.set_family(family));
        (f64::from(wide) + 4.0, f64::from(high))
    }

    /// How wide each column of a table becomes.
    fn columns(&mut self, rows: &[Vec<&str>], letters: f64, room: f64) -> Vec<f64> {
        let count = rows.first().map_or(0, Vec::len);
        let mut needs = vec![0.0; count];
        for (n, row) in rows.iter().enumerate() {
            for (need, cell) in needs.iter_mut().zip(row) {
                *need = f64::max(*need, self.size(cell, letters, n == 0, None).0);
            }
        }
        shares(&needs, room - GAP * letters * count.saturating_sub(1) as f64)
    }
}

/// How wide and high the blocks are in letters of that size.
fn measure(window: &gtk4::Window, blocks: &[Block], size: f64, width: f64) -> (f64, f64) {
    let mut ruler = Ruler::new(window);
    let mut needs = |text: &str, letters: f64, indent: f64, is_bold, below: f64| {
        let (wide, high) = ruler.size(text, size * letters, is_bold, Some(width - indent));
        (wide + indent, high + size * below)
    };
    let all: Vec<_> = blocks
        .iter()
        .map(|block| match block {
            Block::Fact(text) => needs(text, 1.0, 0.0, !text.contains("**"), 0.0),
            Block::Title(text) => needs(text, 1.22, 0.0, true, 0.55),
            Block::Point(_, text) => needs(text, 1.0, size * 1.6, false, 0.5),
            Block::Text(text) => needs(text, 1.0, 0.0, false, 0.5),
            Block::Aside(text) => needs(text, 0.62, 0.0, false, 0.4),
            Block::Table(_) | Block::Code(_) => (0.0, 0.0),
        })
        .collect();
    let mut rest = |block: &Block| match block {
        Block::Table(rows) => {
            let columns = ruler.columns(rows, size, width);
            let high = |(n, row): (usize, &Vec<&str>)| {
                let cells = row.iter().zip(&columns).map(|(cell, room)| ruler.size(cell, size, n == 0, Some(*room)).1);
                cells.fold(0.0, f64::max) + size * 0.4
            };
            let high: f64 = rows.iter().enumerate().map(high).sum();
            (columns.iter().sum::<f64>() + GAP * size * columns.len().saturating_sub(1) as f64, high + size * 0.5)
        }
        Block::Code(code) => {
            let letters = size * CODE;
            let around = CODE_ROOM * letters + COPY_ROOM;
            let (needed, _) = ruler.code(code, letters, None);
            let (wide, high) = ruler.code(code, letters, Some(width - around));
            // Two lines of a command look like two commands. Smaller letters are better, while they can be read.
            let broken = if needed + around > width && size >= SMALLEST_FACT { f64::INFINITY } else { 0.0 };
            (wide + around, high + 2.0 * CODE_ROOM * letters + 0.5 * size + broken)
        }
        _ => (0.0, 0.0),
    };
    let more = blocks.iter().map(&mut rest).collect::<Vec<_>>();
    all.into_iter().chain(more).fold((0.0, 0.0), |(wide, high), (w, h)| (f64::max(wide, w), high + h))
}

fn line(window: &gtk4::Window, block: &Block, letters: f64, wide: f64) -> gtk4::Widget {
    let label = |text: &str, class: &str| {
        let label = gtk4::Label::new(None);
        label.set_markup(&markup(text));
        label.set_xalign(0.0);
        label.set_wrap(true);
        label.set_wrap_mode(pango::WrapMode::WordChar);
        label.set_hexpand(true);
        label.set_selectable(true);
        label.add_css_class(class);
        label
    };
    match block {
        Block::Fact(text) => {
            // If a part of it is meant to stand out, the rest must not.
            label(text, if text.contains("**") { "canvas-words" } else { "canvas-fact" }).upcast()
        }
        Block::Title(text) => label(text, "canvas-title").upcast(),
        Block::Text(text) => label(text, "canvas-text").upcast(),
        Block::Aside(text) => label(text, "canvas-aside").upcast(),
        Block::Code(code) => {
            let words = label("", "canvas-code");
            words.set_text(code);
            let copy = gtk4::Button::from_icon_name("edit-copy-symbolic");
            copy.add_css_class("bar-corner");
            copy.set_halign(gtk4::Align::End);
            copy.set_valign(gtk4::Align::Start);
            copy.set_tooltip_text(Some(strings::CANVAS_COPY));
            copy.update_property(&[gtk4::accessible::Property::Label(strings::CANVAS_COPY)]);
            let code = code.clone();
            copy.connect_clicked(move |copy| {
                copy.clipboard().set_text(&code);
                copy.set_icon_name("object-select-symbolic");
                copy.announce(strings::CANVAS_COPIED, gtk4::AccessibleAnnouncementPriority::Medium);
                let copy = copy.downgrade();
                glib::timeout_add_local_once(COPIED, move || {
                    copy.upgrade().inspect(|copy| copy.set_icon_name("edit-copy-symbolic"));
                });
            });
            let place = gtk4::Overlay::new();
            place.add_css_class("canvas-code-place");
            place.set_child(Some(&words));
            place.add_overlay(&copy);
            place.upcast()
        }
        Block::Point(number, text) => {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
            row.add_css_class("canvas-point");
            let mark = gtk4::Label::new(Some(if number.is_empty() { "•" } else { number }));
            mark.add_css_class("canvas-mark");
            mark.set_valign(gtk4::Align::Start);
            row.append(&mark);
            row.append(&label(text, "canvas-words"));
            row.upcast()
        }
        Block::Table(rows) => {
            let table = gtk4::Grid::new();
            table.add_css_class("canvas-table");
            table.set_halign(gtk4::Align::Start);
            table.set_column_spacing((GAP * letters) as u32);
            let columns = Ruler::new(window).columns(rows, letters, wide);
            for (n, row) in rows.iter().enumerate() {
                for (column, (cell, wide)) in row.iter().zip(&columns).enumerate() {
                    let cell = label(cell, if n == 0 { "canvas-column" } else { "canvas-cell" });
                    cell.set_hexpand(false);
                    cell.set_yalign(0.0);
                    cell.set_width_request(wide.ceil() as i32);
                    table.attach(&cell, column as i32, n as i32, 1, 1);
                }
            }
            table.upcast()
        }
    }
}

/// Bold and code as models like to write them.
fn markup(text: &str) -> String {
    let marked = |text: &str, mark: &str, tag: &str| {
        let parts: Vec<&str> = text.split(mark).collect();
        if parts.len().is_multiple_of(2) {
            return text.to_string();
        }
        let part =
            |(n, part): (usize, &&str)| if n % 2 == 1 { format!("<{tag}>{part}</{tag}>") } else { part.to_string() };
        parts.iter().enumerate().map(part).collect()
    };
    let both = marked(&marked(&glib::markup_escape_text(text), "**", "b"), "`", "tt");
    // One may begin inside the other and end outside of it.
    if pango::parse_markup(&both, '\0').is_ok() { both } else { glib::markup_escape_text(text).into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stars_become_bold_and_nothing_else_is_markup() {
        assert_eq!(markup("**A & B** <i>"), "<b>A &amp; B</b> &lt;i&gt;");
        assert_eq!(markup("2 ** 3"), "2 ** 3");
        assert_eq!(markup("Press `Ctrl` or **`x`**"), "Press <tt>Ctrl</tt> or <b><tt>x</tt></b>");
        assert_eq!(markup("**a `b** c`"), "**a `b** c`");
    }

    #[test]
    fn a_screen_reader_gets_the_words_without_marks() {
        let text = "Plans:\n| Plan | Price |\n|---|---|\n| **Free** | 0 € |\n1. Go there.";
        assert_eq!(spoken(&blocks(text)), "Plans.\nPlan, Price. Free, 0 €.\n1. Go there.");
    }
}
