//! FreeSky's own signs, in the colour of the text around them. The drawings are in `assets/icons`, and the macOS
//! application has the same. The names of icons that desktops bring along are not the same on all of them, and
//! none of them has one for an AI.

use gtk4::{gdk, glib, prelude::*};

/// As a program sees them, so that no file can be missing beside it.
const DRAWINGS: [(&str, &str); 10] = [
    ("ai", include_str!("../../../../assets/icons/ai.svg")),
    ("general", include_str!("../../../../assets/icons/general.svg")),
    ("control", include_str!("../../../../assets/icons/tasks.svg")),
    ("voice", include_str!("../../../../assets/icons/voice.svg")),
    ("memory", include_str!("../../../../assets/icons/memory.svg")),
    ("safety", include_str!("../../../../assets/icons/safety.svg")),
    ("privacy", include_str!("../../../../assets/icons/privacy.svg")),
    ("instructions", include_str!("../../../../assets/icons/instructions.svg")),
    ("diagnostics", include_str!("../../../../assets/icons/diagnostics.svg")),
    ("lab", include_str!("../../../../assets/icons/lab.svg")),
];

/// `page`: the id of a page of the settings.
pub fn icon(page: &str, size: i32) -> gtk4::Image {
    let image = gtk4::Image::new();
    image.set_pixel_size(size);
    let drawing = DRAWINGS.iter().find(|(name, _)| *name == page).and_then(|(_, drawing)| texture(drawing, size * 4));
    match drawing {
        Some(drawing) => image.set_paintable(Some(&Sign::new(drawing, size))),
        // Without the loader for SVG the row does without it.
        None => WidgetExt::set_visible(&image, false),
    }
    image
}

/// Larger than it is shown, for screens with small dots.
pub fn texture(svg: &str, width: i32) -> Option<gdk::Texture> {
    let svg = svg.replacen("<svg ", &format!("<svg width=\"{width}\" height=\"{width}\" "), 1);
    gdk::Texture::from_bytes(&glib::Bytes::from_owned(svg.into_bytes())).ok()
}

glib::wrapper! {
    pub struct Sign(ObjectSubclass<imp::Sign>) @implements gdk::Paintable, gtk4::SymbolicPaintable;
}

impl Sign {
    fn new(drawing: gdk::Texture, size: i32) -> Self {
        let sign: Self = glib::Object::new();
        let inner = gtk4::subclass::prelude::ObjectSubclassIsExt::imp(&sign);
        inner.drawing.replace(Some(drawing));
        inner.size.set(size);
        sign
    }
}

mod imp {
    use std::cell::{Cell, RefCell};

    use gtk4::{gdk, glib, graphene, gsk, prelude::*, subclass::prelude::*};

    #[derive(Default)]
    pub struct Sign {
        /// White, and fainter where something matters less.
        pub drawing: RefCell<Option<gdk::Texture>>,
        pub size: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Sign {
        const NAME: &'static str = "FreeSkySign";
        type Type = super::Sign;
        type Interfaces = (gdk::Paintable, gtk4::SymbolicPaintable);
    }

    impl ObjectImpl for Sign {}

    impl PaintableImpl for Sign {
        fn intrinsic_width(&self) -> i32 {
            self.size.get()
        }

        fn intrinsic_height(&self) -> i32 {
            self.size.get()
        }

        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            self.snapshot_symbolic(snapshot, width, height, &[gdk::RGBA::BLACK]);
        }
    }

    impl SymbolicPaintableImpl for Sign {
        /// The first colour is that of the text.
        fn snapshot_symbolic(&self, snapshot: &gdk::Snapshot, width: f64, height: f64, colors: &[gdk::RGBA]) {
            let Some(snapshot) = snapshot.downcast_ref::<gtk4::Snapshot>() else { return };
            let (drawing, area) = (self.drawing.borrow(), graphene::Rect::new(0.0, 0.0, width as f32, height as f32));
            let (Some(drawing), Some(color)) = (drawing.as_ref(), colors.first()) else { return };
            snapshot.push_mask(gsk::MaskMode::Alpha);
            snapshot.append_scaled_texture(drawing, gsk::ScalingFilter::Trilinear, &area);
            snapshot.pop();
            snapshot.append_color(color, &area);
            snapshot.pop();
        }
    }
}
