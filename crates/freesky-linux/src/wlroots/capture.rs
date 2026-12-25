//! Screen capture through `zwlr_screencopy_manager_v1`, one picture per change.

use std::{
    collections::{BTreeMap, HashMap},
    os::fd::{AsFd, OwnedFd},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use freesky_api::{Frame, Point, Rect};
use rustix::{
    event::{EventfdFlags, PollFd, PollFlags, Timespec},
    fs::MemfdFlags,
    mm::{MapFlags, ProtFlags},
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{
        wl_buffer::WlBuffer,
        wl_output::WlOutput,
        wl_registry::{self, WlRegistry},
        wl_shm::{Format, WlShm},
        wl_shm_pool::WlShmPool,
    },
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self, Flags, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

use crate::{
    error::{Context, Result, unsupported},
    frames::{FrameSink, Picture, PixelRect, Pool, Source},
    layout::Output,
};

/// What the capture has to know about the rest of the desktop.
pub trait Scene: Send + 'static {
    fn output(&self, id: u32) -> Option<Output>;
    /// Areas that must not be shown, in logical coordinates. `None` if that cannot be
    /// said right now, and then nothing is shown at all.
    fn excluded(&self) -> Option<Vec<Rect>>;
    fn cursor(&self) -> Option<Point>;
}

/// Runs until dropped or until nobody reads the frames.
pub struct Capture {
    stop: Arc<AtomicBool>,
    wake: Arc<OwnedFd>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Capture {
    pub fn start(scene: impl Scene, sink: FrameSink, max_fps: u32) -> Result<Self> {
        let conn = Connection::connect_to_env().context("could not reach the compositor")?;
        let (globals, queue) = registry_queue_init::<State>(&conn).context("could not talk to the compositor")?;
        let qh = queue.handle();
        let manager: ZwlrScreencopyManagerV1 = globals
            .bind(&qh, 1..=3, ())
            .map_err(|_| unsupported("this compositor does not let applications see the screen (no wlr-screencopy)"))?;
        let shm: WlShm = globals.bind(&qh, 1..=1, ()).context("could not share memory with the compositor")?;
        let mut state = State {
            shm,
            manager,
            interval: Duration::from_secs(1) / max_fps.clamp(1, 240),
            targets: BTreeMap::new(),
            scene: Box::new(scene),
            sink,
            pool: Pool::default(),
        };
        for global in globals.contents().clone_list() {
            if global.interface == WlOutput::interface().name {
                state.add(globals.registry(), &qh, global.name, global.version);
            }
        }
        let wake = Arc::new(rustix::event::eventfd(0, EventfdFlags::CLOEXEC).context("could not create an event")?);
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::Builder::new().name("freesky-capture".into()).spawn({
            let (stop, wake) = (stop.clone(), wake.clone());
            move || {
                // An error means the compositor is gone. Dropping the sink says so.
                let _ = run(&conn, queue, &mut state, &stop, &wake);
            }
        });
        Ok(Self { stop, wake, thread: Some(thread.context("could not start a thread")?) })
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = rustix::io::write(&self.wake, &1u64.to_ne_bytes());
        // Once this returns, no frame can follow.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(
    conn: &Connection,
    mut queue: wayland_client::EventQueue<State>,
    state: &mut State,
    stop: &AtomicBool,
    wake: &OwnedFd,
) -> Result<()> {
    let gone = "the compositor closed the connection";
    let qh = queue.handle();
    while !stop.load(Ordering::SeqCst) && !state.sink.is_closed() {
        let next = state.request_due(&qh);
        queue.flush().context(gone)?;
        if let Some(guard) = queue.prepare_read() {
            // Also look up now and then in case the reader has gone.
            let wait = next.unwrap_or(Duration::MAX).min(Duration::from_millis(500));
            let timeout = Timespec::try_from(wait).expect("half a second fits");
            let connection = guard.connection_fd();
            let mut fds = [PollFd::new(&connection, PollFlags::IN), PollFd::new(wake, PollFlags::IN)];
            match rustix::event::poll(&mut fds, Some(&timeout)) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(error) => return Err(error).context(gone),
            }
            if fds[0].revents().is_empty() {
                drop(guard);
            } else {
                guard.read().context(gone)?;
            }
        }
        queue.dispatch_pending(state).context(gone)?;
    }
    drop(conn.flush());
    Ok(())
}

/// Keeps to a schedule instead of adding the interval to when a picture arrived: those
/// come on screen refreshes, and always waiting for the one after would lose a third.
fn next_due(due: Instant, now: Instant, interval: Duration) -> Instant {
    let next = due + interval;
    if next + interval < now { now } else { next }
}

struct State {
    shm: WlShm,
    manager: ZwlrScreencopyManagerV1,
    interval: Duration,
    targets: BTreeMap<u32, Target>,
    scene: Box<dyn Scene>,
    sink: FrameSink,
    pool: Pool,
}

struct Target {
    output: WlOutput,
    seq: u64,
    /// Take the next picture as it is instead of waiting for something to change.
    at_once: bool,
    phase: Phase,
    memory: Option<Memory>,
    offers: HashMap<Format, (u32, u32, u32)>,
    y_invert: bool,
    /// Excluded areas when the picture was asked for. A window may have moved since.
    before: Vec<Rect>,
}

enum Phase {
    Due(Instant),
    Waiting { due: Instant, frame: ZwlrScreencopyFrameV1 },
}

/// Formats in order of preference, with how to read them.
const FORMATS: &[(Format, Source)] = &[
    (Format::Xrgb8888, Source::Bgra8),
    (Format::Argb8888, Source::Bgra8),
    (Format::Xbgr8888, Source::Rgba8),
    (Format::Abgr8888, Source::Rgba8),
    (Format::Xrgb2101010, Source::Bgr10),
    (Format::Argb2101010, Source::Bgr10),
    (Format::Xbgr2101010, Source::Rgb10),
    (Format::Abgr2101010, Source::Rgb10),
    // Named from the most significant byte, so the names read backwards.
    (Format::Rgb888, Source::Bgr8),
    (Format::Bgr888, Source::Rgb8),
];

impl State {
    fn add(&mut self, registry: &WlRegistry, qh: &QueueHandle<Self>, id: u32, version: u32) {
        let target = Target {
            output: registry.bind(id, version.min(4), qh, ()),
            seq: 0,
            at_once: true,
            phase: Phase::Due(Instant::now()),
            memory: None,
            offers: HashMap::new(),
            y_invert: false,
            before: Vec::new(),
        };
        self.targets.insert(id, target);
    }

    /// Asks for every picture that is due and says how long until the next one is.
    fn request_due(&mut self, qh: &QueueHandle<Self>) -> Option<Duration> {
        let now = Instant::now();
        let mut next = None;
        for (&id, target) in &mut self.targets {
            let Phase::Due(due) = target.phase else { continue };
            if due > now {
                let wait = due - now;
                next = Some(next.map_or(wait, |next: Duration| next.min(wait)));
                continue;
            }
            target.before = self.scene.excluded().unwrap_or_default();
            target.offers.clear();
            target.y_invert = false;
            let frame = self.manager.capture_output(0, &target.output, qh, id);
            target.phase = Phase::Waiting { due, frame };
        }
        next
    }

    fn copy(&mut self, id: u32, qh: &QueueHandle<Self>) {
        let Some(target) = self.targets.get_mut(&id) else { return };
        let Phase::Waiting { frame, .. } = &target.phase else { return };
        let offer = FORMATS.iter().find_map(|(format, source)| Some((*format, *source, *target.offers.get(format)?)));
        let Some((format, source, size)) = offer else {
            return target.retry();
        };
        if target.memory.as_ref().is_none_or(|memory| (memory.format, memory.size) != (format, size)) {
            target.memory = Memory::new(&self.shm, qh, format, source, size);
        }
        let Some(memory) = &target.memory else { return target.retry() };
        if target.at_once || frame.version() < 2 {
            frame.copy(&memory.buffer);
        } else {
            frame.copy_with_damage(&memory.buffer);
        }
    }

    fn ready(&mut self, id: u32) {
        let Some(target) = self.targets.get_mut(&id) else { return };
        let Phase::Waiting { due, frame } = &target.phase else { return };
        frame.destroy();
        let now = Instant::now();
        target.phase = Phase::Due(next_due(*due, now, self.interval));
        // Whatever keeps this picture back, the next must not wait for another change.
        target.at_once = true;
        let (Some(memory), Some(output)) = (&target.memory, self.scene.output(id)) else { return };
        let Some(after) = self.scene.excluded() else { return };
        let (width, height, stride) = memory.size;
        let blank: Vec<_> = (target.before.iter().chain(&after))
            .map(|area| PixelRect::covering(*area, output.bounds, output.scale()))
            .collect();
        let picture = Picture {
            data: memory.map.bytes(),
            width,
            height,
            stride,
            source: memory.source,
            transform: output.transform,
            y_invert: target.y_invert,
        };
        let Some(upright) = self.pool.copy(id, &picture, &blank) else { return };
        target.seq += 1;
        target.at_once = false;
        self.sink.push(Frame {
            display: id,
            seq: target.seq,
            captured_at: now,
            width: upright.width,
            height: upright.height,
            stride: upright.stride,
            format: memory.source.output(),
            data: upright.data,
            cursor: self.scene.cursor(),
        });
    }
}

impl Target {
    /// The output is asleep or changing. It will come back, or be removed.
    fn retry(&mut self) {
        if let Phase::Waiting { frame, .. } = &self.phase {
            frame.destroy();
        }
        self.phase = Phase::Due(Instant::now() + Duration::from_millis(200));
        self.at_once = true;
        self.memory = None;
    }
}

/// Memory shared with the compositor.
struct Memory {
    format: Format,
    source: Source,
    size: (u32, u32, u32),
    buffer: WlBuffer,
    map: Map,
}

impl Memory {
    fn new(
        shm: &WlShm,
        qh: &QueueHandle<State>,
        format: Format,
        source: Source,
        size: (u32, u32, u32),
    ) -> Option<Self> {
        let (width, height, stride) = size;
        let len = stride as usize * height as usize;
        let fd = rustix::fs::memfd_create("freesky-frame", MemfdFlags::CLOEXEC).ok()?;
        rustix::fs::ftruncate(&fd, len as u64).ok()?;
        let map = Map::new(&fd, len)?;
        let pool = shm.create_pool(fd.as_fd(), len as i32, qh, ());
        let buffer = pool.create_buffer(0, width as i32, height as i32, stride as i32, format, qh, ());
        pool.destroy();
        Some(Self { format, source, size, buffer, map })
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}

struct Map {
    start: *mut std::ffi::c_void,
    len: usize,
}

// SAFETY: the mapping belongs to this value alone and may be read from any thread.
unsafe impl Send for Map {}

impl Map {
    fn new(fd: &OwnedFd, len: usize) -> Option<Self> {
        if len == 0 {
            return None;
        }
        // SAFETY: a new shared mapping of a file we own, at an address the kernel picks.
        let start = unsafe {
            rustix::mm::mmap(std::ptr::null_mut(), len, ProtFlags::READ | ProtFlags::WRITE, MapFlags::SHARED, fd, 0)
        };
        Some(Self { start: start.ok()?, len })
    }

    /// Only meaningful between `ready` and the next copy: the compositor does not
    /// write to the buffer then.
    fn bytes(&self) -> &[u8] {
        // SAFETY: mapped for `len` bytes until drop.
        unsafe { std::slice::from_raw_parts(self.start.cast(), self.len) }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: exactly the range that was mapped, and nothing borrows it any more.
        let _ = unsafe { rustix::mm::munmap(self.start, self.len) };
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        state: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global { name, interface, version } if interface == WlOutput::interface().name => {
                state.add(registry, qh, name, version);
            }
            wl_registry::Event::GlobalRemove { name } => {
                state.targets.remove(&name);
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, u32> for State {
    fn event(
        state: &mut Self,
        frame: &ZwlrScreencopyFrameV1,
        event: zwlr_screencopy_frame_v1::Event,
        &id: &u32,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        use zwlr_screencopy_frame_v1::Event;
        let Some(target) = state.targets.get_mut(&id) else { return };
        match event {
            Event::Buffer { format: WEnum::Value(format), width, height, stride } => {
                target.offers.insert(format, (width, height, stride));
                // Version 3 lists every format first and then says it is done.
                if frame.version() < 3 {
                    state.copy(id, qh);
                }
            }
            Event::BufferDone => state.copy(id, qh),
            Event::Flags { flags: WEnum::Value(flags) } => target.y_invert = flags.contains(Flags::YInvert),
            Event::Ready { .. } => state.ready(id),
            Event::Failed => target.retry(),
            _ => {}
        }
    }
}

delegate_noop!(State: ignore WlOutput);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore WlShmPool);
delegate_noop!(State: ignore WlBuffer);
delegate_noop!(State: ignore ZwlrScreencopyManagerV1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rate_is_met_on_average_on_any_refresh() {
        let (interval, refresh) = (Duration::from_nanos(1_000_000_000 / 30), Duration::from_nanos(1_000_000_000 / 60));
        let start = Instant::now();
        let (mut due, mut pictures) = (start, 0);
        for n in 0..600 {
            let now = start + refresh * n + Duration::from_millis(3);
            if due <= now {
                pictures += 1;
                due = next_due(due, now, interval);
            }
        }
        assert!((299..=301).contains(&pictures), "{pictures} pictures in ten seconds");
        let later = start + Duration::from_secs(60);
        assert_eq!(next_due(due, later, interval), later, "a quiet minute is not made up for");
    }
}
