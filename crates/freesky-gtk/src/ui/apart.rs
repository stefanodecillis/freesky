//! A look at the agent's own desktop: the last picture it has taken there. Nothing can be touched in it.

use std::{cell::RefCell, rc::Rc};

use freesky_api::protocol::Picture;
use gtk4::{gdk, glib, prelude::*};

use crate::{state::ViewState, strings};

const WIDTH: i32 = 800;
const HEIGHT: i32 = 560;

/// `None` if it cannot be read.
pub fn texture(picture: &Picture) -> Option<gdk::Texture> {
    gdk::Texture::from_bytes(&glib::Bytes::from(&picture.jpeg[..])).ok()
}

pub struct ApartWindow {
    window: libadwaita::Window,
    image: gtk4::Picture,
    shown: RefCell<Option<Picture>>,
}

impl ApartWindow {
    pub fn new(app: &libadwaita::Application) -> Rc<Self> {
        let image = gtk4::Picture::new();
        image.set_content_fit(gtk4::ContentFit::Contain);
        image.set_vexpand(true);
        image.update_property(&[gtk4::accessible::Property::Label(strings::APART_TITLE)]);
        let about = gtk4::Label::new(Some(strings::APART_ABOUT));
        about.add_css_class("dim-label");
        about.add_css_class("caption");
        about.set_wrap(true);
        about.set_margin_top(8);
        about.set_margin_bottom(10);
        let column = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        column.append(&image);
        column.append(&about);
        let content = libadwaita::ToolbarView::new();
        content.add_top_bar(&libadwaita::HeaderBar::new());
        content.set_content(Some(&column));
        let window = libadwaita::Window::builder()
            .application(app)
            .title(strings::APART_TITLE)
            .default_width(WIDTH)
            .default_height(HEIGHT)
            .hide_on_close(true)
            .content(&content)
            .build();
        Rc::new(Self { window, image, shown: RefCell::default() })
    }

    pub fn present(&self) {
        self.window.present();
    }

    /// It goes with the desktop it shows.
    pub fn render(&self, state: &ViewState) {
        if !state.own_desktop.open {
            self.window.set_visible(false);
        }
        if *self.shown.borrow() != state.own_desktop.picture {
            self.image.set_paintable(state.own_desktop.picture.as_ref().and_then(texture).as_ref());
            self.shown.replace(state.own_desktop.picture.clone());
        }
    }
}
