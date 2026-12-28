//! FreeSky's eyes and hands on Wayland.
#![cfg(target_os = "linux")]

mod accessibility;
mod apps;
mod audio;
mod devices;
mod error;
mod frames;
mod guard;
mod held;
mod keys;
mod layout;
mod news;
mod own;
mod platform;
mod portal;
mod scene;
mod secrets;
mod session;
mod shortcuts;
mod takeover;
mod wayland;
mod windows;
mod wlroots;

pub use audio::LinuxAudio;
pub use own::LinuxDesktops;
pub use platform::LinuxPlatform;
pub use secrets::Keyring;
pub use session::is_on_own_desktop;
pub use shortcuts::{Shortcut, Shortcuts};
