//! Transparent full-screen click-through layer-shell overlays (one per monitor)
//! drawing highlights, arrows, dismissible notes, and a gliding agent cursor.

use std::{cell::RefCell, f64::consts::PI, rc::Rc, time::Instant};

use freesky_api::{
    Point, Rect,
    protocol::{OverlayItem, OverlayShape},
};
use gtk4::{cairo, gdk, glib, pango, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use crate::{state::ViewState, strings, style, ui::monitor_geometry};

const CURSOR_GLIDE_MS: f64 = 140.0;
const NOTE_WIDTH: f64 = 248.0;
const NOTE_PAD: f64 = 12.0;
const NOTE_CLOSE_SIZE: i32 = 24;

#[derive(Debug, Clone)]
struct NoteLayout {
    id: u64,
    card_rect: Rect,
    close_rect: cairo::RectangleInt,
    text: String,
}

struct CursorAnim {
    from: Point,
    to: Point,
    current: Point,
    started: Instant,
    animating: bool,
}

struct MonitorOverlayData {
    monitor_rect: Rect,
    overlays: Vec<OverlayItem>,
    notes: Vec<NoteLayout>,
    cursor: Option<CursorAnim>,
}

struct MonitorOverlay {
    monitor: gdk::Monitor,
    window: gtk4::Window,
    drawing_area: gtk4::DrawingArea,
    close_layer: gtk4::Fixed,
    data: Rc<RefCell<MonitorOverlayData>>,
}

impl MonitorOverlay {
    fn new(app: &libadwaita::Application, monitor: gdk::Monitor, on_dismiss: Rc<dyn Fn(u64)>) -> Rc<Self> {
        let monitor_rect = monitor_geometry(&monitor);
        let data = Rc::new(RefCell::new(MonitorOverlayData {
            monitor_rect,
            overlays: Vec::new(),
            notes: Vec::new(),
            cursor: None,
        }));

        let window = gtk4::Window::builder()
            .application(app)
            .title("FreeSky Overlay")
            .decorated(false)
            .default_width(monitor_rect.w.round() as i32)
            .default_height(monitor_rect.h.round() as i32)
            .focusable(false)
            .build();
        window.add_css_class("freesky-overlay-surface");

        window.init_layer_shell();
        window.set_namespace(Some("freesky-overlay"));
        window.set_layer(Layer::Overlay);
        window.set_monitor(Some(&monitor));
        window.set_anchor(Edge::Top, true);
        window.set_anchor(Edge::Bottom, true);
        window.set_anchor(Edge::Left, true);
        window.set_anchor(Edge::Right, true);
        window.set_exclusive_zone(-1);
        window.set_keyboard_mode(KeyboardMode::None);

        let drawing_area = gtk4::DrawingArea::new();
        drawing_area.set_hexpand(true);
        drawing_area.set_vexpand(true);
        drawing_area.set_can_target(false);

        {
            let data = data.clone();
            drawing_area.set_draw_func(move |area, cr, width, height| {
                draw_overlay(area, cr, width, height, &data.borrow());
            });
        }

        // Fixed container holds only the small accessible close buttons for notes.
        let close_layer = gtk4::Fixed::new();
        close_layer.set_hexpand(true);
        close_layer.set_vexpand(true);

        let container = gtk4::Overlay::new();
        container.set_child(Some(&drawing_area));
        container.add_overlay(&close_layer);
        window.set_child(Some(&container));

        // Drive smooth agent cursor glide at vsync; jump directly when reduced motion is on.
        {
            let data = data.clone();
            drawing_area.add_tick_callback(move |area, _| {
                let mut d = data.borrow_mut();
                let Some(anim) = &mut d.cursor else {
                    return glib::ControlFlow::Continue;
                };
                if !anim.animating {
                    return glib::ControlFlow::Continue;
                }
                let elapsed = anim.started.elapsed().as_secs_f64() * 1000.0;
                let t = (elapsed / CURSOR_GLIDE_MS).clamp(0.0, 1.0);
                // Cubic ease-out
                let ease = 1.0 - (1.0 - t).powi(3);
                anim.current = Point::new(
                    anim.from.x + (anim.to.x - anim.from.x) * ease,
                    anim.from.y + (anim.to.y - anim.from.y) * ease,
                );
                if t >= 1.0 {
                    anim.current = anim.to;
                    anim.animating = false;
                }
                drop(d);
                area.queue_draw();
                glib::ControlFlow::Continue
            });
        }

        // Re-apply the exact click-through input region whenever the surface maps or resizes.
        {
            let data = data.clone();
            window.connect_map(move |win| {
                apply_input_region(win, &data.borrow().notes);
                if let Some(surface) = win.surface() {
                    let data_layout = data.clone();
                    let win_weak = win.downgrade();
                    surface.connect_layout(move |_, _, _| {
                        if let Some(w) = win_weak.upgrade() {
                            apply_input_region(&w, &data_layout.borrow().notes);
                        }
                    });
                }
            });
        }

        let _ = on_dismiss;
        Rc::new(Self { monitor, window, drawing_area, close_layer, data })
    }

    fn sync(&self, state: &ViewState, on_dismiss: &Rc<dyn Fn(u64)>) {
        let mon_rect = monitor_geometry(&self.monitor);
        let should_show = state.has_visual_overlays();

        let pango_ctx = self.drawing_area.pango_context();
        let notes = compute_note_layouts(&pango_ctx, state.visible_overlays(), mon_rect);
        {
            let mut d = self.data.borrow_mut();
            d.monitor_rect = mon_rect;
            d.overlays = state.visible_overlays().to_vec();
            d.notes = notes.clone();

            match state.agent_cursor {
                Some(target) => {
                    let animate = style::animations_enabled();
                    match &mut d.cursor {
                        Some(existing) if existing.to == target => {}
                        Some(existing) => {
                            if animate {
                                existing.from = existing.current;
                                existing.to = target;
                                existing.started = Instant::now();
                                existing.animating = true;
                            } else {
                                existing.from = target;
                                existing.to = target;
                                existing.current = target;
                                existing.animating = false;
                            }
                        }
                        None => {
                            d.cursor = Some(CursorAnim {
                                from: target,
                                to: target,
                                current: target,
                                started: Instant::now(),
                                animating: false,
                            });
                        }
                    }
                }
                None => {
                    d.cursor = None;
                }
            }
        }

        // Rebuild small interactive close buttons for notes on this monitor.
        while let Some(child) = self.close_layer.first_child() {
            self.close_layer.remove(&child);
        }
        for note in &notes {
            let btn = gtk4::Button::from_icon_name("window-close-symbolic");
            btn.add_css_class("freesky-overlay-close");
            btn.set_width_request(NOTE_CLOSE_SIZE);
            btn.set_height_request(NOTE_CLOSE_SIZE);
            btn.set_tooltip_text(Some(strings::BTN_CLOSE_NOTE));
            btn.update_property(&[gtk4::accessible::Property::Label(strings::BTN_CLOSE_NOTE)]);
            let id = note.id;
            let cb = on_dismiss.clone();
            btn.connect_clicked(move |_| cb(id));
            self.close_layer.put(&btn, f64::from(note.close_rect.x()), f64::from(note.close_rect.y()));
        }

        if should_show {
            if !self.window.is_visible() {
                self.window.set_visible(true);
            }
            apply_input_region(&self.window, &notes);
            // Re-apply once GTK finishes laying out the newly mapped surface.
            let win_weak = self.window.downgrade();
            let notes_idle = notes;
            glib::idle_add_local_once(move || {
                if let Some(w) = win_weak.upgrade() {
                    apply_input_region(&w, &notes_idle);
                }
            });
            self.drawing_area.queue_draw();
        } else if self.window.is_visible() {
            self.window.set_visible(false);
        }
    }

    fn destroy(&self) {
        self.window.close();
    }
}

/// Manages one click-through overlay window per connected monitor.
pub struct OverlayManager {
    app: libadwaita::Application,
    layer_shell: bool,
    on_dismiss: Rc<dyn Fn(u64)>,
    surfaces: Rc<RefCell<Vec<Rc<MonitorOverlay>>>>,
}

impl OverlayManager {
    pub fn new(app: &libadwaita::Application, layer_shell: bool, on_dismiss: impl Fn(u64) + 'static) -> Rc<Self> {
        let on_dismiss: Rc<dyn Fn(u64)> = Rc::new(on_dismiss);
        let surfaces: Rc<RefCell<Vec<Rc<MonitorOverlay>>>> = Rc::new(RefCell::new(Vec::new()));

        let manager = Rc::new(Self { app: app.clone(), layer_shell, on_dismiss, surfaces });

        if layer_shell {
            manager.rebuild_monitors();
            if let Some(display) = gdk::Display::default() {
                let mgr = manager.clone();
                display.monitors().connect_items_changed(move |_, _, _, _| {
                    mgr.rebuild_monitors();
                });
            }
        }

        manager
    }

    fn rebuild_monitors(&self) {
        if !self.layer_shell {
            return;
        }
        let Some(display) = gdk::Display::default() else {
            return;
        };
        for existing in self.surfaces.borrow_mut().drain(..) {
            existing.destroy();
        }
        let monitors = display.monitors();
        for idx in 0..monitors.n_items() {
            if let Some(monitor) = monitors.item(idx).and_then(|o| o.downcast::<gdk::Monitor>().ok()) {
                let overlay = MonitorOverlay::new(&self.app, monitor, self.on_dismiss.clone());
                self.surfaces.borrow_mut().push(overlay);
            }
        }
    }

    pub fn render(&self, state: &ViewState) {
        if !self.layer_shell {
            return;
        }
        if self.surfaces.borrow().is_empty() {
            self.rebuild_monitors();
        }
        for surface in self.surfaces.borrow().iter() {
            surface.sync(state, &self.on_dismiss);
        }
    }
}

fn apply_input_region(window: &gtk4::Window, notes: &[NoteLayout]) {
    let Some(surface) = window.surface() else {
        return;
    };
    let region = cairo::Region::create();
    for note in notes {
        let _ = region.union_rectangle(&note.close_rect);
    }
    surface.set_input_region(Some(&region));
}

fn note_text_layout(pango_ctx: &pango::Context, text: &str) -> pango::Layout {
    let layout = pango::Layout::new(pango_ctx);
    layout.set_text(text);
    let font = pango::FontDescription::from_string("Sans 9.5");
    layout.set_font_description(Some(&font));
    let text_w = (NOTE_WIDTH - NOTE_PAD * 2.0 - f64::from(NOTE_CLOSE_SIZE) - 10.0).max(60.0);
    layout.set_width((text_w * f64::from(pango::SCALE)) as i32);
    layout.set_wrap(pango::WrapMode::WordChar);
    layout
}

fn compute_note_layouts(pango_ctx: &pango::Context, items: &[OverlayItem], mon: Rect) -> Vec<NoteLayout> {
    let mut out = Vec::new();
    for item in items {
        let OverlayShape::Note { at, text } = &item.shape else {
            continue;
        };
        if !mon.contains(*at) {
            continue;
        }
        let layout = note_text_layout(pango_ctx, text);
        let (_, text_h) = layout.pixel_size();
        let h = (NOTE_PAD * 2.0 + f64::from(text_h) + 2.0).max(46.0);
        let local_x = (at.x - mon.x).clamp(8.0, (mon.w - NOTE_WIDTH - 8.0).max(8.0));
        let local_y = (at.y - mon.y).clamp(8.0, (mon.h - h - 8.0).max(8.0));
        let close_x = (local_x + NOTE_WIDTH - f64::from(NOTE_CLOSE_SIZE) - 8.0).round() as i32;
        let close_y = (local_y + 8.0).round() as i32;
        out.push(NoteLayout {
            id: item.id,
            card_rect: Rect::new(local_x, local_y, NOTE_WIDTH, h),
            close_rect: cairo::RectangleInt::new(close_x, close_y, NOTE_CLOSE_SIZE, NOTE_CLOSE_SIZE),
            text: text.clone(),
        });
    }
    out
}

fn accent_rgba() -> (f64, f64, f64) {
    let mgr = libadwaita::StyleManager::default();
    let rgba = mgr.accent_color_rgba();
    (f64::from(rgba.red()), f64::from(rgba.green()), f64::from(rgba.blue()))
}

fn draw_overlay(area: &gtk4::DrawingArea, cr: &cairo::Context, _width: i32, _height: i32, data: &MonitorOverlayData) {
    // Fully transparent canvas
    cr.save().ok();
    cr.set_operator(cairo::Operator::Source);
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.0);
    let _ = cr.paint();
    cr.restore().ok();

    let (ar, ag, ab) = accent_rgba();
    let is_dark = libadwaita::StyleManager::default().is_dark();
    let mon = data.monitor_rect;
    let pango_ctx = area.pango_context();

    for item in &data.overlays {
        match &item.shape {
            OverlayShape::Highlight { bounds, label } => {
                let lx = bounds.x - mon.x;
                let ly = bounds.y - mon.y;
                if lx + bounds.w < 0.0 || ly + bounds.h < 0.0 || lx > mon.w || ly > mon.h {
                    continue;
                }
                draw_highlight(cr, &pango_ctx, Rect::new(lx, ly, bounds.w, bounds.h), label.as_deref(), (ar, ag, ab));
            }
            OverlayShape::Arrow { from, to, label } => {
                let local_from = Point::new(from.x - mon.x, from.y - mon.y);
                let local_to = Point::new(to.x - mon.x, to.y - mon.y);
                draw_arrow(cr, &pango_ctx, local_from, local_to, label.as_deref(), (ar, ag, ab));
            }
            OverlayShape::Note { .. } => {}
        }
    }

    for note in &data.notes {
        draw_note_card(cr, &pango_ctx, note, (ar, ag, ab), is_dark);
    }

    if let Some(anim) = &data.cursor
        && mon.contains(anim.current)
    {
        let local = Point::new(anim.current.x - mon.x, anim.current.y - mon.y);
        draw_agent_cursor(cr, &pango_ctx, local, (ar, ag, ab));
    }
}

fn rounded_rect(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 3.0 * PI / 2.0);
    cr.close_path();
}

fn draw_pill_label(
    cr: &cairo::Context,
    pango_ctx: &pango::Context,
    x: f64,
    y: f64,
    text: &str,
    accent: (f64, f64, f64),
) {
    let layout = pango::Layout::new(pango_ctx);
    layout.set_text(text);
    let mut font = pango::FontDescription::from_string("Sans Bold 9");
    font.set_weight(pango::Weight::Semibold);
    layout.set_font_description(Some(&font));
    let (tw, th) = layout.pixel_size();
    let pad_x = 8.0;
    let pad_y = 4.0;
    let pw = f64::from(tw) + pad_x * 2.0;
    let ph = f64::from(th) + pad_y * 2.0;

    // Backing shadow for contrast on any wallpaper
    rounded_rect(cr, x, y + 1.0, pw, ph, ph / 2.0);
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.35);
    let _ = cr.fill();

    rounded_rect(cr, x, y, pw, ph, ph / 2.0);
    cr.set_source_rgba(accent.0, accent.1, accent.2, 0.95);
    let _ = cr.fill_preserve();
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.9);
    cr.set_line_width(1.2);
    let _ = cr.stroke();

    cr.move_to(x + pad_x, y + pad_y);
    cr.set_source_rgba(1.0, 1.0, 1.0, 1.0);
    pangocairo::functions::show_layout(cr, &layout);
}

fn draw_highlight(
    cr: &cairo::Context,
    pango_ctx: &pango::Context,
    rect: Rect,
    label: Option<&str>,
    accent: (f64, f64, f64),
) {
    // Translucent fill
    rounded_rect(cr, rect.x, rect.y, rect.w, rect.h, 10.0);
    cr.set_source_rgba(accent.0, accent.1, accent.2, 0.13);
    let _ = cr.fill();

    // Contrasting outer halo so border stays visible over matching colours
    rounded_rect(cr, rect.x, rect.y, rect.w, rect.h, 10.0);
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.72);
    cr.set_line_width(5.0);
    let _ = cr.stroke();

    // Crisp accent stroke
    rounded_rect(cr, rect.x, rect.y, rect.w, rect.h, 10.0);
    cr.set_source_rgba(accent.0, accent.1, accent.2, 0.96);
    cr.set_line_width(2.5);
    let _ = cr.stroke();

    if let Some(text) = label
        && !text.trim().is_empty()
    {
        let label_y = if rect.y >= 30.0 { rect.y - 26.0 } else { rect.y + 8.0 };
        draw_pill_label(cr, pango_ctx, rect.x + 4.0, label_y, text, accent);
    }
}

fn draw_arrow(
    cr: &cairo::Context,
    pango_ctx: &pango::Context,
    from: Point,
    to: Point,
    label: Option<&str>,
    accent: (f64, f64, f64),
) {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let len = dx.hypot(dy);
    if len < 4.0 {
        return;
    }
    let angle = dy.atan2(dx);
    let head_len = 14.0;
    let head_angle = 0.48;
    let shaft_end = Point::new(to.x - angle.cos() * (head_len * 0.75), to.y - angle.sin() * (head_len * 0.75));

    // Contrasting outline under the shaft
    cr.set_line_cap(cairo::LineCap::Round);
    cr.move_to(from.x, from.y);
    cr.line_to(shaft_end.x, shaft_end.y);
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.82);
    cr.set_line_width(6.0);
    let _ = cr.stroke();

    // Main shaft
    cr.move_to(from.x, from.y);
    cr.line_to(shaft_end.x, shaft_end.y);
    cr.set_source_rgba(accent.0, accent.1, accent.2, 0.96);
    cr.set_line_width(3.0);
    let _ = cr.stroke();

    // Arrowhead
    let left = Point::new(to.x - head_len * (angle - head_angle).cos(), to.y - head_len * (angle - head_angle).sin());
    let right = Point::new(to.x - head_len * (angle + head_angle).cos(), to.y - head_len * (angle + head_angle).sin());
    cr.new_path();
    cr.move_to(to.x, to.y);
    cr.line_to(left.x, left.y);
    cr.line_to(right.x, right.y);
    cr.close_path();
    cr.set_source_rgba(accent.0, accent.1, accent.2, 0.98);
    let _ = cr.fill_preserve();
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.9);
    cr.set_line_width(1.5);
    let _ = cr.stroke();

    if let Some(text) = label
        && !text.trim().is_empty()
    {
        let mid_x = (from.x + to.x) / 2.0 + 8.0;
        let mid_y = (from.y + to.y) / 2.0 - 22.0;
        draw_pill_label(cr, pango_ctx, mid_x, mid_y, text, accent);
    }
}

fn draw_note_card(
    cr: &cairo::Context,
    pango_ctx: &pango::Context,
    note: &NoteLayout,
    accent: (f64, f64, f64),
    is_dark: bool,
) {
    let r = note.card_rect;
    // Soft drop shadow
    rounded_rect(cr, r.x, r.y + 2.0, r.w, r.h, 10.0);
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.28);
    let _ = cr.fill();

    // Card surface following light/dark mode
    rounded_rect(cr, r.x, r.y, r.w, r.h, 10.0);
    if is_dark {
        cr.set_source_rgba(0.14, 0.15, 0.17, 0.95);
    } else {
        cr.set_source_rgba(0.98, 0.98, 0.99, 0.96);
    }
    let _ = cr.fill_preserve();

    cr.set_source_rgba(accent.0, accent.1, accent.2, 0.85);
    cr.set_line_width(1.5);
    let _ = cr.stroke();

    // Accent strip along left edge
    rounded_rect(cr, r.x + 1.0, r.y + 6.0, 3.5, (r.h - 12.0).max(4.0), 2.0);
    cr.set_source_rgba(accent.0, accent.1, accent.2, 0.95);
    let _ = cr.fill();

    // Wrapped note text leaving room on the right for the close button
    let layout = note_text_layout(pango_ctx, &note.text);

    cr.move_to(r.x + NOTE_PAD + 4.0, r.y + NOTE_PAD);
    if is_dark {
        cr.set_source_rgba(0.95, 0.96, 0.98, 1.0);
    } else {
        cr.set_source_rgba(0.11, 0.12, 0.14, 1.0);
    }
    pangocairo::functions::show_layout(cr, &layout);
}

fn draw_agent_cursor(cr: &cairo::Context, pango_ctx: &pango::Context, tip: Point, accent: (f64, f64, f64)) {
    // The mark of FreeSky, see `assets/icons/mark.svg`, with its name beside it: no other pointer looks
    // like that.
    cr.save().ok();
    cr.translate(tip.x, tip.y);

    // Subtle target ripple around the hotspot
    cr.arc(0.0, 0.0, 9.0, 0.0, 2.0 * PI);
    cr.set_source_rgba(accent.0, accent.1, accent.2, 0.22);
    let _ = cr.fill();

    cr.new_path();
    cr.move_to(0.0, 0.0);
    cr.line_to(23.7, 7.9);
    cr.line_to(11.9, 11.9);
    cr.line_to(7.9, 23.7);
    cr.close_path();

    // Outer dark halo for contrast on white windows
    cr.set_line_join(cairo::LineJoin::Round);
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.55);
    cr.set_line_width(4.5);
    let _ = cr.stroke_preserve();

    // Crisp white inner outline
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.98);
    cr.set_line_width(2.2);
    let _ = cr.stroke_preserve();

    // System accent fill
    cr.set_source_rgba(accent.0, accent.1, accent.2, 1.0);
    let _ = cr.fill();

    // The half in the light, to the left of the fold
    cr.move_to(0.0, 0.0);
    cr.line_to(11.9, 11.9);
    cr.line_to(7.9, 23.7);
    cr.close_path();
    cr.set_source_rgba(1.0, 1.0, 1.0, 0.26);
    let _ = cr.fill();

    cr.restore().ok();

    draw_pill_label(cr, pango_ctx, tip.x + 17.0, tip.y + 18.0, strings::APP_NAME, accent);
}
