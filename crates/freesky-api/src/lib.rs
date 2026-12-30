//! The contract between FreeSky's parts.
//!
//! `freesky-core` runs sessions, `freesky-providers` talks to models, the
//! platform crates touch the desktop, and the native shells draw the UI. None of
//! them depend on each other: they meet here.

pub mod action;
pub mod audio;
pub mod config;
pub mod frame;
pub mod geometry;
pub mod model;
pub mod platform;
pub mod protocol;
pub mod speech;
pub mod telemetry;

pub use action::{Action, MouseButton, Risk};
pub use config::Config;
pub use frame::{EncodedImage, Frame, PixelFormat};
pub use geometry::{DisplayId, DisplayInfo, Point, Rect};
pub use protocol::{Command, Event, SessionState};
