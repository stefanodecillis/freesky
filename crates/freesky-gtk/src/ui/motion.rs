//! One of the animations of `freesky-motion`, above the bar or in the settings.

use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::HashMap,
    rc::{Rc, Weak},
    sync::Mutex,
    time::{Duration, Instant},
};

use freesky_motion::{COLUMNS, FRAMES, FRAMES_PER_SECOND, WorkingAnimation, draw_sheet, picture, sheet_length};
use gtk4::{gdk, gio, glib, prelude::*};

use crate::style;

/// As wide and high as it is shown.
pub const SIDE: i32 = 64;
/// Drawn for screens with small dots, whatever this one has.
const PIXELS: u32 = 2 * SIDE as u32;
const FORMAT: gdk::MemoryFormat = gdk::MemoryFormat::R8g8b8a8Premultiplied;
/// As long as the style sheet takes to let it disappear.
const LEAVING: Duration = Duration::from_millis(240);

/// The pictures of one animation, for everybody who shows it.
struct Pictures {
    all: OnceCell<Vec<gdk::MemoryTexture>>,
    /// There at once, until all are drawn.
    first: gdk::MemoryTexture,
}

impl Pictures {
    fn of(animation: WorkingAnimation) -> Rc<Self> {
        thread_local! {
            static KNOWN: RefCell<HashMap<WorkingAnimation, Weak<Pictures>>> = RefCell::default();
        }
        if let Some(known) = KNOWN.with_borrow(|known| known.get(&animation).and_then(Weak::upgrade)) {
            return known;
        }
        let first = glib::Bytes::from_owned(picture(animation, 0, PIXELS));
        let first = gdk::MemoryTexture::new(SIDE * 2, SIDE * 2, FORMAT, &first, PIXELS as usize * 4);
        let new = Rc::new(Self { all: OnceCell::new(), first });
        KNOWN.with_borrow_mut(|known| known.insert(animation, Rc::downgrade(&new)));
        let waiting = Rc::downgrade(&new);
        glib::spawn_future_local(async move {
            let sheet = gio::spawn_blocking(move || {
                // The settings show all of them. At once they would take every processor from the window itself.
                static ONE_AFTER_ANOTHER: Mutex<()> = Mutex::new(());
                let _turn = ONE_AFTER_ANOTHER.lock();
                let mut pixels = vec![0; sheet_length(PIXELS)];
                draw_sheet(animation, PIXELS, &mut pixels);
                pixels
            });
            let Ok(sheet) = sheet.await else { return };
            if let Some(pictures) = waiting.upgrade() {
                let _ = pictures.all.set(cut(sheet));
            }
        });
        new
    }
}

/// All of them share the memory of the sheet.
fn cut(sheet: Vec<u8>) -> Vec<gdk::MemoryTexture> {
    let sheet = glib::Bytes::from_owned(sheet);
    let (side, across) = (PIXELS as usize, COLUMNS as usize);
    let line = side * across * 4;
    (0..FRAMES as usize)
        .map(|frame| {
            let from = frame / across * side * line + frame % across * side * 4;
            let part = glib::Bytes::from_bytes(&sheet, from..from + (side - 1) * line + side * 4);
            gdk::MemoryTexture::new(SIDE * 2, SIDE * 2, FORMAT, &part, line)
        })
        .collect()
}

pub struct Motion {
    picture: gtk4::Image,
    animation: Cell<WorkingAnimation>,
    pictures: RefCell<Rc<Pictures>>,
    shown: Cell<Option<usize>>,
    begun: Instant,
    /// Until when it has to go on.
    until: Cell<Option<Instant>>,
    is_on: Cell<bool>,
    is_running: Cell<bool>,
}

impl Motion {
    pub fn new(animation: WorkingAnimation) -> Rc<Self> {
        // Not a `Picture`, which would be as large as what it shows.
        let picture = gtk4::Image::builder()
            .pixel_size(SIDE)
            .halign(gtk4::Align::Center)
            .valign(gtk4::Align::Start)
            .can_target(false)
            .accessible_role(gtk4::AccessibleRole::Presentation)
            .build();
        picture.add_css_class("bar-motion");
        Rc::new(Self {
            picture,
            animation: Cell::new(animation),
            pictures: RefCell::new(Pictures::of(animation)),
            shown: Cell::default(),
            begun: Instant::now(),
            until: Cell::default(),
            is_on: Cell::default(),
            is_running: Cell::default(),
        })
    }

    pub fn widget(&self) -> &gtk4::Image {
        &self.picture
    }

    pub fn set_animation(&self, animation: WorkingAnimation) {
        if self.animation.replace(animation) != animation {
            *self.pictures.borrow_mut() = Pictures::of(animation);
            self.shown.set(None);
            self.picture.set_paintable(None::<&gdk::Paintable>);
        }
    }

    /// Nothing is drawn, and nothing counts the time, while it is off.
    pub fn show(self: &Rc<Self>, on: bool) {
        if self.is_on.replace(on) == on {
            return;
        }
        self.until.set((!on).then(|| Instant::now() + LEAVING));
        if on {
            self.picture.add_css_class("shown");
        } else {
            self.picture.remove_css_class("shown");
        }
        if self.is_running.replace(true) {
            return;
        }
        self.step();
        let this = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(1000 / u64::from(FRAMES_PER_SECOND)), move || {
            let Some(this) = this.upgrade() else { return glib::ControlFlow::Break };
            if this.until.get().is_some_and(|until| Instant::now() >= until) {
                this.is_running.set(false);
                return glib::ControlFlow::Break;
            }
            this.step();
            glib::ControlFlow::Continue
        });
    }

    fn step(&self) {
        let pictures = self.pictures.borrow();
        let Some(all) = pictures.all.get() else {
            if self.picture.paintable().is_none() {
                self.picture.set_paintable(Some(&pictures.first));
            }
            return;
        };
        // Whoever has switched animations off in their system sees it stand still.
        let seconds = if style::animations_enabled() { self.begun.elapsed().as_secs_f64() } else { 0.0 };
        let now = (seconds * f64::from(FRAMES_PER_SECOND)) as usize % all.len();
        if self.shown.replace(Some(now)) != Some(now) {
            self.picture.set_paintable(Some(&all[now]));
        }
    }
}
