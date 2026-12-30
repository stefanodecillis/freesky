//! What darkens the screen behind an answer. The bar lies below it, because nothing on Wayland decides which of
//! two such surfaces is above, so it is left out in its own shape.

use std::cell::RefCell;

use gtk4::{gdk, glib, graphene, gsk, prelude::*, subclass::prelude::*};

/// Dark enough for what is written behind it not to be read along with the answer.
const DARK: gdk::RGBA = gdk::RGBA::new(0.04, 0.047, 0.067, 0.9);

mod inner {
    use super::*;

    #[derive(Default)]
    pub struct Shade {
        /// Each with the radius of its corners.
        pub left_out: RefCell<Vec<(graphene::Rect, f32)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Shade {
        const NAME: &'static str = "FreeSkyShade";
        type Type = super::Shade;
        type ParentType = gtk4::Widget;
    }

    impl ObjectImpl for Shade {}

    impl WidgetImpl for Shade {
        fn snapshot(&self, snapshot: &gtk4::Snapshot) {
            let widget = self.obj();
            let whole = graphene::Rect::new(0.0, 0.0, widget.width() as f32, widget.height() as f32);
            snapshot.push_mask(gsk::MaskMode::InvertedAlpha);
            for (place, radius) in &*self.left_out.borrow() {
                snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(*place, *radius));
                snapshot.append_color(&gdk::RGBA::BLACK, place);
                snapshot.pop();
            }
            snapshot.pop();
            snapshot.append_color(&DARK, &whole);
            snapshot.pop();
        }
    }
}

glib::wrapper! {
    pub struct Shade(ObjectSubclass<inner::Shade>)
        @extends gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

impl Shade {
    pub fn new() -> Self {
        glib::Object::builder().property("hexpand", true).property("vexpand", true).build()
    }

    pub fn leave_out(&self, places: Vec<(graphene::Rect, f32)>) {
        if *self.imp().left_out.borrow() != places {
            self.imp().left_out.replace(places);
            self.queue_draw();
        }
    }
}
