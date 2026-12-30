//! The marks of the services on their tiles, as in the macOS application. The drawings are in
//! `assets/icons`.

use freesky_api::config::ModelRef;
use freesky_providers::CHATGPT;
use gtk4::{gdk, glib};

struct Tile {
    drawing: &'static str,
    top: &'static str,
    bottom: &'static str,
    ink: &'static str,
}

/// `service`: the id of its preset, or this computer itself. Anything else is a server.
fn tile(service: Option<&str>) -> Tile {
    macro_rules! drawing {
        ($name:literal) => {
            include_str!(concat!("../../../../assets/icons/", $name, ".svg"))
        };
    }
    let (drawing, top, bottom, ink) = match service {
        Some(CHATGPT) => (drawing!("openai"), "#2a2a2d", "#0b0b0c", "#fff"),
        Some("anthropic") => (drawing!("claude"), "#e08b6d", "#c9603f", "#fff"),
        Some("gemini") => (drawing!("gemini"), "#fff", "#f1f3f8", "#fff"),
        Some("openai") => (drawing!("openai"), "#fff", "#efeff1", "#111"),
        Some("openrouter") => (drawing!("openrouter"), "#7c7ff5", "#5457e0", "#fff"),
        Some("ollama") => (drawing!("ollama"), "#fff", "#efeff1", "#111"),
        Some("lmstudio") => (drawing!("lmstudio"), "#6d5ae6", "#4433b8", "#fff"),
        Some(ModelRef::ON_DEVICE) => (drawing!("computer"), "#4aa3ff", "#1569e6", "#fff"),
        _ => (drawing!("server"), "#7387a3", "#475972", "#fff"),
    };
    Tile { drawing, top, bottom, ink }
}

/// Larger than it is shown, for screens with small dots.
fn svg(Tile { drawing, top, bottom, ink }: &Tile) -> String {
    let drawing = drawing.replace("#fff", ink).replacen("<svg ", "<svg x=\"9\" y=\"9\" width=\"30\" height=\"30\" ", 1);
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 48 48\" width=\"96\" height=\"96\"><defs>\
         <linearGradient id=\"tile\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"{top}\"/>\
         <stop offset=\"1\" stop-color=\"{bottom}\"/></linearGradient></defs>\
         <rect x=\".5\" y=\".5\" width=\"47\" height=\"47\" rx=\"12\" fill=\"url(#tile)\" stroke=\"#808080\" \
         stroke-opacity=\".35\"/>{drawing}</svg>"
    )
}

pub fn mark(service: Option<&str>) -> gtk4::Image {
    let image = gtk4::Image::new();
    image.set_pixel_size(32);
    let bytes = glib::Bytes::from_owned(svg(&tile(service)));
    // Without the loader for SVG the row does without it.
    match gdk::Texture::from_bytes(&bytes) {
        Ok(texture) => image.set_paintable(Some(&texture)),
        Err(_) => gtk4::prelude::WidgetExt::set_visible(&image, false),
    }
    image
}
