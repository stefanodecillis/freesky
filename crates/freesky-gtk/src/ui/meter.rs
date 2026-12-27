//! Shows that the microphone hears the user, and when it has heard them out: bars that follow the voice,
//! and once the user has finished, a wave that runs through them until their words are understood.

use std::{
    cell::Cell,
    f64::consts::{PI, TAU},
    rc::Rc,
    time::{Duration, Instant},
};

use freesky_api::protocol::Hearing;
use gtk4::{cairo, glib, prelude::*};

use crate::style;

/// How far each bar goes along with the voice.
const BARS: [f64; 5] = [0.5, 0.85, 1.0, 0.7, 0.45];
const THICK: f64 = 2.5;
const STEP: f64 = 5.0;
/// Low enough to stay below the animation above the small bar.
const HEIGHT: i32 = 13;
/// A quiet room, and a voice near the microphone, on the scale of the core.
const QUIET: f64 = 0.08;
const LOUD: f64 = 0.38;
const EVERY: Duration = Duration::from_millis(33);
/// For one wave.
const WAVE: f64 = 1.1;

pub struct Meter {
    area: gtk4::DrawingArea,
    hearing: Cell<Hearing>,
    level: Cell<f64>,
    /// What is seen follows the level softly.
    shown: Cell<f64>,
    since: Cell<Instant>,
    is_running: Cell<bool>,
}

/// From 0, a dot, to 1, as high as there is room.
fn height(bar: usize, hearing: Hearing, level: f64, seconds: f64) -> f64 {
    match hearing {
        Hearing::Understanding => {
            let phase = seconds / WAVE - bar as f64 / BARS.len() as f64;
            0.55 * (phase * TAU).sin().max(0.0)
        }
        Hearing::Speech => BARS[bar] * level.max(0.12),
        // A noise is not a voice yet, but the microphone is seen to be alive.
        Hearing::Nothing => 0.5 * BARS[bar] * level,
    }
}

fn loudness(level: f32) -> f64 {
    ((f64::from(level) - QUIET) / (LOUD - QUIET)).clamp(0.0, 1.0)
}

impl Meter {
    pub fn new() -> Rc<Self> {
        let area = gtk4::DrawingArea::builder()
            .content_width((STEP * (BARS.len() - 1) as f64 + THICK).ceil() as i32)
            .content_height(HEIGHT)
            .valign(gtk4::Align::Center)
            .can_target(false)
            .visible(false)
            .accessible_role(gtk4::AccessibleRole::Img)
            .build();
        let meter = Rc::new(Self {
            area,
            hearing: Cell::default(),
            level: Cell::default(),
            shown: Cell::default(),
            since: Cell::new(Instant::now()),
            is_running: Cell::default(),
        });
        let this = Rc::downgrade(&meter);
        meter.area.set_draw_func(move |_, context, _, room| {
            if let Some(this) = this.upgrade() {
                this.draw(context, f64::from(room));
            }
        });
        meter
    }

    pub fn widget(&self) -> &gtk4::DrawingArea {
        &self.area
    }

    /// `is_on`: the microphone is.
    pub fn show(self: &Rc<Self>, is_on: bool, hearing: Hearing, label: &str) {
        if !is_on {
            self.level.set(0.0);
        }
        // What was said last is still being understood when somebody mutes right after it.
        self.area.set_visible(is_on || hearing == Hearing::Understanding);
        if self.hearing.replace(hearing) == hearing {
            return;
        }
        self.since.set(Instant::now());
        self.area.update_property(&[gtk4::accessible::Property::Label(label)]);
        self.run();
    }

    pub fn hear(self: &Rc<Self>, level: f32) {
        self.level.set(loudness(level));
        self.run();
    }

    /// Nothing counts the time while the bars rest.
    fn run(self: &Rc<Self>) {
        self.area.queue_draw();
        if self.rests() || self.is_running.replace(true) {
            return;
        }
        let this = Rc::downgrade(self);
        glib::timeout_add_local(EVERY, move || {
            let Some(this) = this.upgrade() else { return glib::ControlFlow::Break };
            let (level, shown) = (this.level.get(), this.shown.get());
            // Up at once, down slowly, as one hears it.
            this.shown.set(shown + (level - shown) * if level > shown { 0.5 } else { 0.2 });
            if this.rests() {
                this.shown.set(level);
                this.is_running.set(false);
            }
            this.area.queue_draw();
            if this.is_running.get() { glib::ControlFlow::Continue } else { glib::ControlFlow::Break }
        });
    }

    fn rests(&self) -> bool {
        let is_still = (self.level.get() - self.shown.get()).abs() < 0.01;
        !self.area.is_mapped() || is_still && self.hearing.get() != Hearing::Understanding
    }

    fn draw(&self, context: &cairo::Context, room: f64) {
        let hearing = self.hearing.get();
        // Whoever has switched animations off in their system sees the wave stand still.
        let seconds = if style::animations_enabled() { self.since.get().elapsed().as_secs_f64() } else { WAVE * 0.55 };
        match hearing {
            Hearing::Nothing => context.set_source_rgba(1.0, 1.0, 1.0, 0.5),
            Hearing::Speech | Hearing::Understanding => context.set_source_rgb(0.77, 0.65, 1.0),
        }
        let radius = THICK / 2.0;
        for bar in 0..BARS.len() {
            let long = (room - THICK) * height(bar, hearing, self.shown.get(), seconds) / 2.0;
            let (x, middle) = (radius + bar as f64 * STEP, room / 2.0);
            context.new_sub_path();
            context.arc(x, middle - long, radius, PI, TAU);
            context.arc(x, middle + long, radius, 0.0, PI);
            context.close_path();
        }
        let _ = context.fill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bars_tell_silence_a_voice_and_the_end_of_it_apart() {
        let all = |hearing, level, at| (0..5).map(|bar| height(bar, hearing, level, at)).collect::<Vec<_>>();
        assert_eq!(all(Hearing::Nothing, loudness(0.06), 0.0), [0.0; 5], "a quiet room moves nothing");
        let (soft, loud) = (all(Hearing::Speech, loudness(0.15), 0.0), all(Hearing::Speech, loudness(0.5), 0.0));
        assert!(soft.iter().zip(&loud).all(|(soft, loud)| 0.0 < *soft && soft < loud && *loud <= 1.0));
        // The wave needs no voice, and goes from one bar to the next.
        let highest = |at| {
            let now = all(Hearing::Understanding, 0.0, at);
            (0..5).max_by(|a, b| now[*a].total_cmp(&now[*b])).unwrap()
        };
        assert_eq!([0.25, 0.45, 0.65].map(|part| highest(part * WAVE)), [0, 1, 2]);
    }
}
