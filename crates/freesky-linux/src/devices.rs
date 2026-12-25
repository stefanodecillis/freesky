//! Watching the real keyboard and mouse, where the user may read `/dev/input`.

use std::{
    collections::HashMap,
    os::fd::{AsFd, BorrowedFd},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use evdev::{AbsoluteAxisCode, Device, EventSummary, KeyCode, RelativeAxisCode};
use freesky_api::platform::HumanActivity;
use rustix::event::{PollFd, PollFlags, Timespec};

use crate::takeover::{DeviceJudge, Takeover};

const RESCAN: Duration = Duration::from_secs(3);

/// The input devices that could be opened. Nothing is read before [`Devices::watch`].
#[derive(Default)]
pub struct Devices(HashMap<PathBuf, Watched>);

struct Watched {
    device: Device,
    keyboard: bool,
    pointer: bool,
    /// Size and last value of each absolute axis, for touchpads and tablets.
    axes: HashMap<AbsoluteAxisCode, (f64, Option<i32>)>,
}

impl Devices {
    pub fn open() -> Self {
        let mut devices = Self::default();
        devices.rescan();
        devices
    }

    pub fn has_keyboard(&self) -> bool {
        self.0.values().any(|watched| watched.keyboard)
    }

    pub fn has_pointer(&self) -> bool {
        self.0.values().any(|watched| watched.pointer)
    }

    fn rescan(&mut self) {
        // FreeSky types through the compositor and creates no device of its own, so
        // there is nothing of ours to leave out. Key remappers show up as virtual
        // devices, and those do carry the user's keys.
        let Ok(entries) = std::fs::read_dir("/dev/input") else { return };
        for path in entries.flatten().map(|entry| entry.path()) {
            let is_event = path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("event"));
            if is_event
                && !self.0.contains_key(&path)
                && let Some(watched) = Device::open(&path).ok().and_then(Watched::new)
            {
                self.0.insert(path, watched);
            }
        }
    }

    pub fn watch(mut self, takeover: Arc<Takeover>, stop: Arc<AtomicBool>) {
        let run = move || {
            let mut judge = DeviceJudge::default();
            let mut scanned = Instant::now();
            while !stop.load(Ordering::SeqCst) {
                if scanned.elapsed() > RESCAN {
                    self.rescan();
                    scanned = Instant::now();
                }
                self.wait();
                let mut gone = Vec::new();
                for (path, watched) in &mut self.0 {
                    let Ok(activity) = watched.read(&mut judge) else {
                        gone.push(path.clone());
                        continue;
                    };
                    activity.into_iter().for_each(|activity| takeover.report(activity));
                }
                gone.iter().for_each(|path| drop(self.0.remove(path)));
            }
        };
        // Without the thread nothing is reported, which is also what a denied read does.
        let _ = std::thread::Builder::new().name("freesky-devices".into()).spawn(run);
    }

    fn wait(&self) {
        let borrowed: Vec<BorrowedFd> = self.0.values().map(|watched| watched.device.as_fd()).collect();
        let mut fds: Vec<_> = borrowed.iter().map(|fd| PollFd::new(fd, PollFlags::IN)).collect();
        let half_a_second = Timespec { tv_sec: 0, tv_nsec: 500_000_000 };
        let _ = rustix::event::poll(&mut fds, Some(&half_a_second));
    }
}

impl Watched {
    fn new(device: Device) -> Option<Self> {
        let keys = device.supported_keys();
        let has = |key| keys.is_some_and(|keys| keys.contains(key));
        let keyboard = has(KeyCode::KEY_ESC) && has(KeyCode::KEY_SPACE);
        let relative = device.supported_relative_axes().is_some_and(|axes| axes.contains(RelativeAxisCode::REL_X));
        let touch = has(KeyCode::BTN_TOUCH) || has(KeyCode::BTN_LEFT);
        let mut axes = HashMap::new();
        if touch && let Ok(info) = device.get_absinfo() {
            for (axis, info) in info {
                if matches!(axis, AbsoluteAxisCode::ABS_X | AbsoluteAxisCode::ABS_Y) {
                    axes.insert(axis, (f64::from(info.maximum() - info.minimum()).max(1.0), None));
                }
            }
        }
        let pointer = relative || !axes.is_empty();
        // Neither: a power button, a lid switch, a game pad.
        if !(keyboard || pointer) || device.set_nonblocking(true).is_err() {
            return None;
        }
        Some(Self { device, keyboard, pointer, axes })
    }

    fn read(&mut self, judge: &mut DeviceJudge) -> std::io::Result<Vec<HumanActivity>> {
        let events = match self.device.fetch_events() {
            Ok(events) => events,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let now = Instant::now();
        let mut found = Vec::new();
        for event in events {
            match event.destructure() {
                EventSummary::Key(_, key, value) if value > 0 => {
                    // BTN_* codes share the number space with keys.
                    let button = (0x100..0x160).contains(&key.code());
                    if button {
                        found.push(HumanActivity::Pointer);
                    } else if value == 1 {
                        found.push(judge.key_down(key.code().into(), now));
                    } else {
                        found.push(HumanActivity::Keyboard);
                    }
                }
                EventSummary::RelativeAxis(_, axis, value) => {
                    let wheel = !matches!(axis, RelativeAxisCode::REL_X | RelativeAxisCode::REL_Y);
                    found.extend(judge.motion(f64::from(value) * if wheel { 10.0 } else { 1.0 }, now));
                }
                EventSummary::AbsoluteAxis(_, axis, value) => {
                    if let Some((size, last)) = self.axes.get_mut(&axis) {
                        // A new touch starts anywhere, and that jump is no distance.
                        let delta = last.replace(value).map_or(0.0, |last| f64::from(value - last) / *size * 1000.0);
                        found.extend(judge.motion(delta, now));
                    }
                }
                _ => {}
            }
        }
        Ok(found)
    }
}
