//! Four dots beside the text: they rise with the voice, and a wave runs through them while the
//! agent works.

use std::{cell::Cell, rc::Rc};

use gtk4::{glib, prelude::*};

use crate::{state::BarMode, style};

const COUNT: usize = 4;
const WIDE: f64 = 3.0;
const GAP: f64 = 3.0;
const HIGH: f64 = 16.0;

#[derive(Clone, Copy, PartialEq)]
enum Motion {
    Still,
    Voice(f64),
    Wave,
}

pub struct Dots {
    area: gtk4::DrawingArea,
    motion: Rc<Cell<Motion>>,
}

impl Dots {
    pub fn new() -> Self {
        let motion = Rc::new(Cell::new(Motion::Still));
        let heights = Rc::new(Cell::new([0.0; COUNT]));
        let seconds = Rc::new(Cell::new(0.0));
        let area = gtk4::DrawingArea::builder()
            .content_width((COUNT as f64 * (WIDE + GAP)) as i32)
            .content_height(HIGH as i32)
            .valign(gtk4::Align::Center)
            .can_target(false)
            .accessible_role(gtk4::AccessibleRole::Presentation)
            .visible(false)
            .build();
        area.add_css_class("bar-dots");
        area.set_draw_func({
            let heights = heights.clone();
            move |area, context, _, height| {
                let color = area.color();
                context.set_source_rgba(
                    f64::from(color.red()),
                    f64::from(color.green()),
                    f64::from(color.blue()),
                    f64::from(color.alpha()),
                );
                context.set_line_cap(gtk4::cairo::LineCap::Round);
                context.set_line_width(WIDE);
                for (n, rise) in heights.get().into_iter().enumerate() {
                    let x = GAP / 2.0 + WIDE / 2.0 + n as f64 * (WIDE + GAP);
                    let half = rise * (HIGH - WIDE) / 2.0;
                    let middle = f64::from(height) / 2.0;
                    context.move_to(x, middle - half);
                    // A line without length has round ends, and that is a dot.
                    context.line_to(x, middle + half + 0.01);
                    let _ = context.stroke();
                }
            }
        });
        area.add_tick_callback({
            let motion = motion.clone();
            move |area, clock| {
                let now = clock.frame_time() as f64 / 1e6;
                let passed = (now - seconds.replace(now)).clamp(0.0, 0.1);
                let mut next = heights.get();
                let moving = style::animations_enabled();
                for (n, height) in next.iter_mut().enumerate() {
                    let wanted = match motion.get() {
                        Motion::Voice(level) => level * [0.7, 1.0, 0.85, 0.6][n],
                        Motion::Wave if moving => 0.45 * (now * 5.0 - n as f64 * 0.8).sin().max(0.0),
                        Motion::Wave | Motion::Still => 0.0,
                    };
                    *height += (wanted - *height) * (passed * 16.0).min(1.0);
                }
                if next.iter().zip(heights.get()).any(|(new, old)| (new - old).abs() > 0.002) {
                    heights.set(next);
                    area.queue_draw();
                }
                glib::ControlFlow::Continue
            }
        });
        Self { area, motion }
    }

    pub fn widget(&self) -> &gtk4::DrawingArea {
        &self.area
    }

    pub fn show(&self, mode: BarMode, level: f32) {
        let motion = match mode {
            // Quiet speech is meant to be seen, too.
            BarMode::Listening => Motion::Voice(f64::from(level).sqrt().min(1.0)),
            BarMode::Working => Motion::Wave,
            _ => Motion::Still,
        };
        self.motion.set(motion);
        self.area.set_visible(matches!(mode, BarMode::Listening | BarMode::Working));
    }
}
