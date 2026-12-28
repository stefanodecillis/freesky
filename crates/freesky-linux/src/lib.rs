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
mod inside;
mod keys;
mod layout;
mod news;
mod platform;
mod portal;
mod scene;
mod secrets;
mod shortcuts;
mod takeover;
mod wayland;
mod windows;
mod wlroots;

pub use audio::LinuxAudio;
pub use inside::LinuxComputer;
pub use platform::LinuxPlatform;
pub use secrets::Keyring;
pub use shortcuts::{Shortcut, Shortcuts};
