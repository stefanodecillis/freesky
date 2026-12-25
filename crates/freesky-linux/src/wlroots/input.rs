//! Input through FreeSky's own virtual pointer and keyboard.

use std::{fs::File, io::Write, os::fd::AsFd, sync::Arc};

use freesky_api::{MouseButton, Point, platform::InputEvent};
use rustix::{fs::MemfdFlags, time::ClockId};
use tokio::sync::Mutex;
use wayland_client::protocol::{
    wl_keyboard::KeymapFormat,
    wl_pointer::{Axis, AxisSource, ButtonState},
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;

use crate::{
    error::{Context, Result, failed, lost, unsupported},
    held::Held,
    keys::{self, KEY_CAPSLOCK, KEY_LEFTSHIFT, Keymap, MOD_LOCK, Stroke},
    layout,
    takeover::Takeover,
    wayland::Wayland,
};

/// What a wheel notch is worth in the units of a continuous scroll.
const NOTCH: f64 = 15.0;

pub fn button_code(button: MouseButton) -> u32 {
    match button {
        MouseButton::Left => 0x110,
        MouseButton::Right => 0x111,
        MouseButton::Middle => 0x112,
    }
}

pub struct VirtualInput {
    wayland: Arc<Wayland>,
    takeover: Arc<Takeover>,
    devices: Mutex<Option<Devices>>,
}

struct Devices {
    pointer: ZwlrVirtualPointerV1,
    keyboard: ZwpVirtualKeyboardV1,
    keymap: Keymap,
    held: Held,
    locked: u32,
}

impl VirtualInput {
    pub fn new(wayland: Arc<Wayland>, takeover: Arc<Takeover>) -> Self {
        Self { wayland, takeover, devices: Mutex::default() }
    }

    /// Creates the devices ahead of time. On a machine without a mouse, applications
    /// need a moment to notice that there is a pointer at all.
    pub async fn prepare(&self) -> Result<()> {
        let mut devices = self.devices.lock().await;
        if devices.is_none() {
            *devices = Some(self.create()?);
            self.wayland.inject(|| ()).await?;
        }
        Ok(())
    }

    pub async fn perform(&self, event: InputEvent) -> Result<()> {
        let mut guard = self.devices.lock().await;
        if guard.is_none() {
            *guard = Some(self.create()?);
        }
        let devices = guard.as_mut().expect("just created");
        match event {
            InputEvent::PointerMove { to } => {
                let motion = self.motion(devices, to)?;
                self.wayland.inject(motion).await
            }
            InputEvent::Button { button, down, at, .. } => {
                let motion = self.motion(devices, at)?;
                let code = button_code(button);
                devices.held.button(code, down);
                let pointer = &devices.pointer;
                self.wayland
                    .inject(|| {
                        motion();
                        press(pointer, code, down);
                    })
                    .await
            }
            InputEvent::Scroll { dx, dy } => {
                let pointer = &devices.pointer;
                self.wayland.inject(|| scroll(pointer, dx, dy)).await
            }
            InputEvent::Key { key, down } => {
                let strokes = devices.held.key(&key, down, || {
                    if let Some(code) = keys::named(&key) {
                        return Ok(Stroke::plain(code));
                    }
                    let ch = keys::shortcut_char(&key).ok_or_else(|| failed(format!("there is no key named {key}")))?;
                    let (stroke, changed) = devices.keymap.stroke(ch);
                    if changed {
                        upload(&devices.keyboard, &devices.keymap)?;
                    }
                    Ok(stroke)
                })?;
                if down && strokes.contains(&KEY_CAPSLOCK) {
                    devices.locked ^= MOD_LOCK;
                }
                let modifiers = devices.held.modifiers();
                let (keyboard, locked) = (&devices.keyboard, devices.locked);
                self.wayland
                    .inject(|| {
                        for code in strokes {
                            keyboard.key(now(), code, down.into());
                        }
                        keyboard.modifiers(modifiers, 0, locked, 0);
                    })
                    .await
            }
            InputEvent::Text { grapheme } => {
                let mut strokes = Vec::new();
                for ch in keys::characters(&grapheme) {
                    let (stroke, changed) = devices.keymap.stroke(ch);
                    if changed {
                        upload(&devices.keyboard, &devices.keymap)?;
                    }
                    strokes.push(stroke);
                }
                let (keyboard, held, locked) = (&devices.keyboard, devices.held.modifiers(), devices.locked);
                self.wayland
                    .inject(|| {
                        // Our own Caps Lock must not change what is typed.
                        if locked != 0 {
                            keyboard.modifiers(held, 0, 0, 0);
                        }
                        for stroke in strokes {
                            tap(keyboard, stroke, held);
                        }
                        if locked != 0 {
                            keyboard.modifiers(held, 0, locked, 0);
                        }
                    })
                    .await
            }
        }
    }

    pub async fn release_all(&self) {
        let mut guard = self.devices.lock().await;
        let Some(devices) = guard.as_mut() else { return };
        let (codes, buttons) = devices.held.take();
        if codes.is_empty() && buttons.is_empty() {
            return;
        }
        let Devices { pointer, keyboard, locked, .. } = devices;
        let released = self.wayland.inject(|| {
            for code in codes {
                keyboard.key(now(), code, 0);
            }
            keyboard.modifiers(0, 0, *locked, 0);
            for code in buttons {
                press(pointer, code, false);
            }
        });
        // Only fails when the compositor is gone, and then nothing is held either.
        let _ = released.await;
    }

    fn create(&self) -> Result<Devices> {
        let (pointer, keyboard) = self.wayland.virtual_devices()?;
        let keymap = Keymap::default();
        upload(&keyboard, &keymap)?;
        Ok(Devices { pointer, keyboard, keymap, held: Held::default(), locked: 0 })
    }

    fn motion(&self, devices: &Devices, to: Point) -> Result<impl FnOnce() + use<>> {
        let whole = self.wayland.extent().ok_or_else(|| unsupported("there is no display to point at"))?;
        let to = self.wayland.on_screen(to).ok_or_else(|| lost("every display was disconnected"))?;
        self.takeover.moving(to);
        let (x, y, width, height) = layout::absolute(to, whole);
        let pointer = devices.pointer.clone();
        Ok(move || {
            pointer.motion_absolute(now(), x, y, width, height);
            pointer.frame();
        })
    }
}

/// Milliseconds on the clock compositors use for input events.
fn now() -> u32 {
    let time = rustix::time::clock_gettime(ClockId::Monotonic);
    (time.tv_sec as u64 * 1000 + time.tv_nsec as u64 / 1_000_000) as u32
}

fn press(pointer: &ZwlrVirtualPointerV1, code: u32, down: bool) {
    pointer.button(now(), code, if down { ButtonState::Pressed } else { ButtonState::Released });
    pointer.frame();
}

fn scroll(pointer: &ZwlrVirtualPointerV1, dx: f64, dy: f64) {
    for (axis, notches) in [(Axis::HorizontalScroll, dx), (Axis::VerticalScroll, dy)] {
        if notches == 0.0 {
            continue;
        }
        pointer.axis_source(AxisSource::Wheel);
        // Part of a notch is still scrolled, just without a click of the wheel.
        match notches.trunc() as i32 {
            0 => pointer.axis(now(), axis, notches * NOTCH),
            whole => pointer.axis_discrete(now(), axis, notches * NOTCH, whole),
        }
        pointer.frame();
    }
}

fn tap(keyboard: &ZwpVirtualKeyboardV1, stroke: Stroke, held: u32) {
    if stroke.shift {
        keyboard.key(now(), KEY_LEFTSHIFT, 1);
        keyboard.modifiers(held | keys::MOD_SHIFT, 0, 0, 0);
    }
    keyboard.key(now(), stroke.code, 1);
    keyboard.key(now(), stroke.code, 0);
    if stroke.shift {
        keyboard.key(now(), KEY_LEFTSHIFT, 0);
        keyboard.modifiers(held, 0, 0, 0);
    }
}

fn upload(keyboard: &ZwpVirtualKeyboardV1, keymap: &Keymap) -> Result<()> {
    let text =
        keymap.text().ok_or_else(|| failed("the keyboard map could not be built. Is xkeyboard-config installed?"))?;
    let fd = rustix::fs::memfd_create("freesky-keymap", MemfdFlags::CLOEXEC).context("could not share the keymap")?;
    let mut file = File::from(fd);
    file.write_all(text.as_bytes()).and_then(|()| file.write_all(&[0])).context("could not share the keymap")?;
    keyboard.keymap(KeymapFormat::XkbV1.into(), file.as_fd(), text.len() as u32 + 1);
    Ok(())
}
