//! Input through libei, the protocol portal sessions carry input over.

use std::{
    collections::HashMap,
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::UnixStream,
    },
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use freesky_api::Point;
use reis::{
    PendingRequestResult, ei,
    event::{Connection, Device, DeviceCapability, EiEvent, EiEventConverter},
};
use rustix::{
    event::{PollFd, PollFlags},
    time::ClockId,
};
use tokio::sync::{oneshot, watch};

use crate::{
    error::{Context, Result, failed, lost},
    keys::UserLayout,
    wayland::read_keymap,
};

/// One thing to do. Each becomes an event of its own for applications.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Do {
    /// In logical desktop coordinates.
    Move(Point),
    Button {
        code: u32,
        down: bool,
    },
    Key {
        code: u32,
        down: bool,
    },
    /// Whole wheel notches.
    Notches {
        x: i32,
        y: i32,
    },
    /// Part of a notch, in the units of a touchpad.
    Smooth {
        x: f64,
        y: f64,
    },
}

pub struct Eis {
    connection: Connection,
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    devices: Mutex<Vec<Ready>>,
    /// Waiting to hear that the compositor has read everything up to here.
    waiting: Mutex<Option<HashMap<ei::Callback, oneshot::Sender<()>>>>,
    layout: Mutex<Option<Arc<UserLayout>>>,
    sequence: AtomicU32,
    /// Counts changes to the devices.
    changes: watch::Sender<u32>,
}

struct Ready {
    device: Device,
    /// The compositor pauses devices while it does not want input from them.
    active: bool,
}

impl Eis {
    pub async fn connect(fd: OwnedFd) -> Result<Self> {
        let connected = tokio::task::spawn_blocking(move || {
            let context = ei::Context::new(UnixStream::from(fd))?;
            let handshake =
                reis::handshake::ei_handshake_blocking(&context, "FreeSky", ei::handshake::ContextType::Sender);
            let handshake = handshake.map_err(std::io::Error::other)?;
            let shared = Arc::new(Shared { waiting: Mutex::new(Some(HashMap::new())), ..Default::default() });
            let (sender, receiver) = std::sync::mpsc::channel();
            // The converter cannot move between threads, so it is made where it is used.
            std::thread::Builder::new().name("freesky-input".into()).spawn({
                let shared = shared.clone();
                move || {
                    let converter = EiEventConverter::new(&context, handshake);
                    let _ = sender.send(converter.connection().clone());
                    receive(&context, converter, &shared);
                    // Dropping the senders tells everybody who still waits.
                    shared.waiting.lock().unwrap().take();
                    shared.devices.lock().unwrap().clear();
                }
            })?;
            let connection = receiver.recv().map_err(std::io::Error::other)?;
            Ok::<_, std::io::Error>(Self { connection, shared })
        });
        let eis = connected.await.context("could not start")?.context("the desktop did not open its input channel")?;
        eis.wait_for_devices().await?;
        Ok(eis)
    }

    async fn wait_for_devices(&self) -> Result<()> {
        let mut changes = self.shared.changes.subscribe();
        let complete = || {
            let devices = self.shared.devices.lock().unwrap();
            let has = |capability| devices.iter().any(|ready| ready.active && ready.device.has_capability(capability));
            has(DeviceCapability::PointerAbsolute) && has(DeviceCapability::Button) && has(DeviceCapability::Keyboard)
        };
        let wait = changes.wait_for(|_| complete());
        let done = tokio::time::timeout(Duration::from_secs(3), wait).await.is_ok_and(|done| done.is_ok());
        if done { Ok(()) } else { Err(failed("the desktop did not give FreeSky a pointer and a keyboard")) }
    }

    pub fn layout(&self) -> Option<Arc<UserLayout>> {
        self.shared.layout.lock().unwrap().clone()
    }

    /// Whether the compositor types text for us, whatever the keyboard layout.
    pub fn can_type_text(&self) -> bool {
        self.find(DeviceCapability::Text, None).is_ok()
    }

    pub async fn type_text(&self, text: &str) -> Result<()> {
        let device = self.find(DeviceCapability::Text, None)?;
        device.interface::<ei::Text>().ok_or_else(no_device)?.utf8(text);
        self.end_frame(&device);
        self.confirm().await
    }

    /// Returns once the compositor has read it all.
    pub async fn perform(&self, steps: &[Do]) -> Result<()> {
        for step in steps {
            let device = match *step {
                Do::Move(to) => {
                    let device = self.find(DeviceCapability::PointerAbsolute, Some(to))?;
                    let pointer = device.interface::<ei::PointerAbsolute>().ok_or_else(no_device)?;
                    pointer.motion_absolute(to.x as f32, to.y as f32);
                    device
                }
                Do::Button { code, down } => {
                    let device = self.find(DeviceCapability::Button, None)?;
                    let state = if down { ei::button::ButtonState::Press } else { ei::button::ButtonState::Released };
                    device.interface::<ei::Button>().ok_or_else(no_device)?.button(code, state);
                    device
                }
                Do::Key { code, down } => {
                    let device = self.find(DeviceCapability::Keyboard, None)?;
                    let state = if down { ei::keyboard::KeyState::Press } else { ei::keyboard::KeyState::Released };
                    device.interface::<ei::Keyboard>().ok_or_else(no_device)?.key(code, state);
                    device
                }
                Do::Notches { x, y } => {
                    let device = self.find(DeviceCapability::Scroll, None)?;
                    device.interface::<ei::Scroll>().ok_or_else(no_device)?.scroll_discrete(x * 120, y * 120);
                    device
                }
                Do::Smooth { x, y } => {
                    let device = self.find(DeviceCapability::Scroll, None)?;
                    let scroll = device.interface::<ei::Scroll>().ok_or_else(no_device)?;
                    scroll.scroll(x as f32, y as f32);
                    self.end_frame(&device);
                    scroll.scroll_stop(u32::from(x != 0.0), u32::from(y != 0.0), 0);
                    device
                }
            };
            self.end_frame(&device);
        }
        self.confirm().await
    }

    fn find(&self, capability: DeviceCapability, at: Option<Point>) -> Result<Device> {
        let devices = self.shared.devices.lock().unwrap();
        let mut able = devices.iter().filter(|ready| ready.active && ready.device.has_capability(capability));
        let covers = |ready: &&Ready| {
            let Some(at) = at else { return true };
            let inside = |start: u32, length: u32, value: f64| {
                value >= f64::from(start) && value < f64::from(start) + f64::from(length)
            };
            let regions = ready.device.regions();
            regions.iter().any(|area| inside(area.x, area.width, at.x) && inside(area.y, area.height, at.y))
        };
        able.find(covers).map(|ready| ready.device.clone()).ok_or_else(no_device)
    }

    fn end_frame(&self, device: &Device) {
        let time = rustix::time::clock_gettime(ClockId::Monotonic);
        let micros = time.tv_sec as u64 * 1_000_000 + time.tv_nsec as u64 / 1000;
        device.device().frame(self.connection.serial(), micros);
    }

    async fn confirm(&self) -> Result<()> {
        let gone = || lost("the desktop closed the input channel");
        let (sender, receiver) = oneshot::channel();
        {
            let mut waiting = self.shared.waiting.lock().unwrap();
            let waiting = waiting.as_mut().ok_or_else(gone)?;
            waiting.insert(self.connection.connection().sync(1), sender);
        }
        self.connection.flush().map_err(|_| gone())?;
        receiver.await.map_err(|_| gone())
    }
}

impl Drop for Eis {
    fn drop(&mut self) {
        // The other side answers by hanging up, which ends the receiving thread.
        self.connection.connection().disconnect();
        let _ = self.connection.flush();
    }
}

fn no_device() -> freesky_api::platform::PlatformError {
    failed("the desktop is not accepting this kind of input at the moment")
}

fn receive(context: &ei::Context, mut converter: EiEventConverter, shared: &Shared) {
    loop {
        while let Some(event) = context.pending_event() {
            match event {
                PendingRequestResult::Request(ei::Event::Callback(callback, _)) => {
                    let mut waiting = shared.waiting.lock().unwrap();
                    if let Some(done) = waiting.as_mut().and_then(|waiting| waiting.remove(&callback)) {
                        let _ = done.send(());
                    }
                }
                PendingRequestResult::Request(event) => {
                    if converter.handle_event(event).is_err() {
                        return;
                    }
                }
                // About an object that is already gone, which is normal.
                PendingRequestResult::InvalidObject(_) => {}
                PendingRequestResult::ParseError(_) => return,
            }
        }
        while let Some(event) = converter.next_event() {
            if matches!(event, EiEvent::Disconnected(_)) {
                return;
            }
            handle(event, converter.connection(), shared);
        }
        let _ = context.flush();
        match rustix::event::poll(&mut [PollFd::new(context, PollFlags::IN)], None) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(_) => return,
        }
        if context.read().is_err() {
            return;
        }
    }
}

fn handle(event: EiEvent, connection: &Connection, shared: &Shared) {
    let mut devices = shared.devices.lock().unwrap();
    match event {
        EiEvent::SeatAdded(added) => {
            use DeviceCapability::{Button, Keyboard, PointerAbsolute, Scroll, Text};
            added.seat.bind_capabilities(PointerAbsolute | Button | Scroll | Keyboard | Text);
        }
        EiEvent::DeviceAdded(added) => {
            if let Some(keymap) = added.device.keymap()
                && let Some(text) = read_keymap(keymap.fd.as_fd(), keymap.size as usize)
            {
                *shared.layout.lock().unwrap() = UserLayout::parse(&text).map(Arc::new);
            }
            devices.push(Ready { device: added.device, active: false });
        }
        EiEvent::DeviceRemoved(removed) => devices.retain(|ready| ready.device != removed.device),
        EiEvent::DeviceResumed(resumed) => {
            if let Some(ready) = devices.iter_mut().find(|ready| ready.device == resumed.device) {
                ready.active = true;
                let sequence = shared.sequence.fetch_add(1, Ordering::SeqCst) + 1;
                resumed.device.device().start_emulating(connection.serial(), sequence);
            }
        }
        EiEvent::DevicePaused(paused) => {
            for ready in devices.iter_mut().filter(|ready| ready.device == paused.device) {
                ready.active = false;
            }
        }
        _ => return,
    }
    drop(devices);
    shared.changes.send_modify(|count| *count += 1);
}
