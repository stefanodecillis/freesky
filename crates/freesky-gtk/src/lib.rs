//! FreeSky Linux desktop application built with GTK4, libadwaita, and gtk4-layer-shell.
//!
//! Runtime dependencies on Linux include GTK 4, libadwaita, gtk4-layer-shell,
//! `adwaita-icon-theme`, and `librsvg2-common` (for SVG symbolic icons).

pub mod ai;
mod answer;
pub mod app;
mod autostart;
pub mod backend;
pub mod cli;
mod core;
pub mod shortcuts;
pub mod state;
pub mod strings;
pub mod style;
pub mod ui;
pub mod updates;
