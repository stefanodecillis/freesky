//! FreeSky's eyes and hands on Wayland.
#![cfg(target_os = "linux")]

mod accessibility;
mod apps;
mod devices;
mod error;
mod frames;
mod guard;
mod held;
mod keys;
mod layout;
mod platform;
mod portal;
mod scene;
mod takeover;
mod wayland;
mod windows;
mod wlroots;

pub use platform::LinuxPlatform;
