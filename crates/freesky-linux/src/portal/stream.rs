//! Reading the screen casts a portal session offers, over PipeWire.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    os::fd::OwnedFd,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use freesky_api::{DisplayId, Frame, Point, Rect};
use pipewire as pw;
use pw::{
    properties::properties,
    spa::{
        self,
        buffer::{
            ChunkFlags, DataType,
            meta::{MetaCursor, MetaHeader, MetaVideoCrop, MetaVideoTransform},
        },
        param::{
            ParamType,
            format::{FormatProperties, MediaSubtype, MediaType},
            video::{VideoFormat, VideoInfoRaw},
        },
        pod::{self, ChoiceValue, Pod, Property, Value},
        sys,
        utils::{Choice, ChoiceEnum, ChoiceFlags, Fraction, Id, Rectangle, SpaTypes},
    },
    stream::{Stream, StreamFlags, StreamRc, StreamState},
};

use crate::{
    error::{Context, Result},
    frames::{FrameSink, Picture, PixelRect, Pool, Source},
    layout::capture_rate,
    scene::Scene,
    takeover::Takeover,
};

/// One monitor of the screen cast.
#[derive(Debug, Clone, PartialEq)]
pub struct Cast {
    pub node: u32,
    pub display: DisplayId,
    pub bounds: Rect,
    pub refresh: f64,
}

/// Runs until dropped, or until the compositor takes the streams away.
pub struct Reader {
    stop: pw::channel::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

struct Shared {
    scene: Box<dyn Scene>,
    sink: FrameSink,
    pool: RefCell<Pool>,
    takeover: Arc<Takeover>,
}

struct Reading {
    cast: Cast,
    shared: Rc<Shared>,
    format: VideoInfoRaw,
    seq: u64,
    cursor: Option<Point>,
    /// The number of the last buffer, pictures or not.
    last: Option<u64>,
    owed: Rc<RefCell<Owed>>,
}

/// Whether a picture is missing. Compositors send one only when something changes, so
/// one that got lost, or that we kept back, would leave an old picture standing.
#[derive(Default)]
struct Owed {
    since: Option<Instant>,
    tries: u32,
}

impl Owed {
    fn missing(&mut self, now: Instant) {
        self.since.get_or_insert(now);
    }

    fn settled(&mut self) {
        *self = Self::default();
    }

    /// Whether to ask again. Patiently, since a display that is asleep sends nothing.
    fn ask(&mut self, now: Instant) -> bool {
        let patience = Duration::from_millis(200 << self.tries.min(5));
        let due = self.since.is_some_and(|since| now.duration_since(since) >= patience);
        if due {
            self.since = Some(now);
            self.tries += 1;
        }
        due
    }
}

impl Reader {
    pub fn start(
        fd: OwnedFd,
        casts: Vec<Cast>,
        scene: impl Scene,
        sink: FrameSink,
        takeover: Arc<Takeover>,
        max_fps: u32,
    ) -> Result<Self> {
        let (stop, stopped) = pw::channel::channel();
        let (ready, started) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new().name("freesky-capture".into()).spawn(move || {
            let shared = Shared { scene: Box::new(scene), sink, pool: RefCell::default(), takeover };
            if let Err(error) = run(fd, casts, Rc::new(shared), stopped, max_fps, &ready) {
                let _ = ready.send(Err(error.to_string()));
            }
        });
        let reader = Self { stop, thread: Some(thread.context("could not start a thread")?) };
        started.recv().context("the capture thread ended early")?.context("could not record the screen")?;
        Ok(reader)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(
    fd: OwnedFd,
    casts: Vec<Cast>,
    shared: Rc<Shared>,
    stopped: pw::channel::Receiver<()>,
    max_fps: u32,
    ready: &std::sync::mpsc::Sender<std::result::Result<(), String>>,
) -> std::result::Result<(), pw::Error> {
    pw::init();
    let main_loop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&main_loop, None)?;
    let core = context.connect_fd_rc(fd, None)?;
    let quit = {
        let main_loop = main_loop.clone();
        move || main_loop.quit()
    };
    let _stop = stopped.attach(main_loop.loop_(), {
        let quit = quit.clone();
        move |()| quit()
    });
    let _errors = core
        .add_listener_local()
        .error({
            let quit = quit.clone();
            move |id, _, _, _| {
                if id == pw::core::PW_ID_CORE {
                    quit();
                }
            }
        })
        .register();

    let mut streams = Vec::new();
    // Streams that have yet to run for the first time.
    let waiting = Rc::new(Cell::new(casts.len()));
    for cast in casts {
        let stream = StreamRc::new(
            core.clone(),
            "freesky-screen",
            properties! {
                *pw::keys::MEDIA_TYPE => "Video",
                *pw::keys::MEDIA_CATEGORY => "Capture",
                *pw::keys::MEDIA_ROLE => "Screen",
            },
        )?;
        let (node, fps) = (cast.node, capture_rate(cast.refresh, max_fps));
        let owed = Rc::new(RefCell::new(Owed::default()));
        let reading = Reading {
            cast,
            shared: shared.clone(),
            format: VideoInfoRaw::new(),
            seq: 0,
            cursor: None,
            last: None,
            owed: owed.clone(),
        };
        let listener = stream
            .add_local_listener_with_user_data(reading)
            .state_changed({
                let (quit, waiting, ready) = (quit.clone(), waiting.clone(), ready.clone());
                let mut first = Some(());
                move |_, reading, old, new| {
                    if new == StreamState::Streaming {
                        if first.take().is_some() {
                            waiting.set(waiting.get() - 1);
                            if waiting.get() == 0 {
                                let _ = ready.send(Ok(()));
                            }
                        }
                        reading.last = None;
                        reading.owed.borrow_mut().missing(Instant::now());
                    }
                    // The compositor ended the cast: the session is over for us.
                    if matches!(new, StreamState::Error(_))
                        || (new == StreamState::Unconnected && old != StreamState::Unconnected)
                    {
                        quit();
                    }
                }
            })
            .param_changed(|stream, reading, id, param| {
                if id == ParamType::Format.as_raw()
                    && let Some(param) = param
                    && reading.format.parse(param).is_ok()
                {
                    // Without an answer the stream stays silent, and the core notices that.
                    let _ = update_buffers(stream);
                }
            })
            .process(|stream, reading| reading.process(stream))
            .register()?;
        let format = format(fps);
        let mut params = [Pod::from_bytes(&format).expect("just serialised")];
        stream.connect(
            spa::utils::Direction::Input,
            Some(node),
            StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS,
            &mut params,
        )?;
        streams.push((stream, listener, owed));
    }

    // Restarting a stream makes the compositor send a whole picture again.
    let restart: Vec<_> = streams.iter().map(|(stream, _, owed)| (stream.clone(), owed.clone())).collect();
    let (started, ready) = (Instant::now(), ready.clone());
    let timer = main_loop.loop_().add_timer(move |_| {
        if waiting.get() > 0 && started.elapsed() > Duration::from_secs(5) {
            let _ = ready.send(Err("PipeWire did not connect it. Is WirePlumber running?".into()));
            return quit();
        }
        if shared.sink.is_closed() {
            return quit();
        }
        for (stream, owed) in &restart {
            let missing = owed.borrow().since.is_some();
            if missing && shared.scene.excluded().is_some() && owed.borrow_mut().ask(Instant::now()) {
                let _ = stream.set_active(false);
                let _ = stream.set_active(true);
            }
        }
    });
    let every = Some(Duration::from_millis(100));
    timer.update_timer(every, every).into_result()?;
    main_loop.run();
    Ok(())
}

impl Reading {
    fn process(&mut self, stream: &Stream) {
        // Only the newest picture matters, but every buffer has the pointer in it.
        let mut newest = None;
        let mut lost = false;
        while let Some(buffer) = stream.dequeue_buffer() {
            self.follow_cursor(&buffer);
            let has_picture = |buffer: &mut pw::buffer::Buffer| {
                buffer.datas_mut().first().is_some_and(|data| {
                    data.chunk().size() > 0 && !data.chunk().flags().contains(ChunkFlags::CORRUPTED)
                })
            };
            if let Some(number) = buffer.find_meta::<MetaHeader>().map(MetaHeader::seq) {
                lost |= self.last.replace(number).is_some_and(|last| number > last + 1);
            }
            let mut buffer = buffer;
            if has_picture(&mut buffer) {
                newest = Some(buffer);
                lost = false;
            }
        }
        if lost {
            self.owed.borrow_mut().missing(Instant::now());
        }
        if let Some(mut buffer) = newest {
            self.deliver(&mut buffer);
        }
    }

    fn follow_cursor(&mut self, buffer: &pw::buffer::Buffer) {
        let Some(cursor) = buffer.find_meta::<MetaCursor>().filter(|cursor| cursor.id() != 0) else { return };
        let size = self.format.size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let (at, bounds) = (cursor.position(), self.cast.bounds);
        let at = Point::new(
            bounds.x + f64::from(at.x) * bounds.w / f64::from(size.width),
            bounds.y + f64::from(at.y) * bounds.h / f64::from(size.height),
        );
        // Every stream reports the pointer, some also while it is on another display.
        if bounds.contains(at) {
            self.cursor = Some(at);
            self.shared.takeover.cursor_seen(at);
        } else {
            self.cursor = None;
        }
    }

    fn deliver(&mut self, buffer: &mut pw::buffer::Buffer) {
        let captured_at = Instant::now();
        let source = match self.format.format() {
            VideoFormat::BGRx | VideoFormat::BGRA => Source::Bgra8,
            VideoFormat::RGBx | VideoFormat::RGBA => Source::Rgba8,
            _ => return,
        };
        let size = self.format.size();
        let crop = buffer
            .find_meta::<MetaVideoCrop>()
            .map(|crop| crop.meta_region())
            .filter(|region| region.is_valid())
            .map(|region| (region.position(), region.size()));
        let transform = buffer.find_meta::<MetaVideoTransform>().map_or(0, |meta| meta.as_raw().transform);
        let Some(excluded) = self.shared.scene.excluded() else {
            self.owed.borrow_mut().missing(captured_at);
            return;
        };
        let Some(data) = buffer.datas_mut().first_mut() else { return };
        let (offset, stride) = (data.chunk().offset() as usize, data.chunk().stride().unsigned_abs());
        let Some(bytes) = data.data().and_then(|bytes| bytes.get(offset..)) else { return };
        let (skip, width, height) = match crop {
            Some((at, crop)) if crop.width <= size.width && crop.height <= size.height && at.x >= 0 && at.y >= 0 => {
                (at.y as usize * stride as usize + at.x as usize * source.bytes(), crop.width, crop.height)
            }
            _ => (0, size.width, size.height),
        };
        let Some(bytes) = bytes.get(skip..) else { return };
        let picture = Picture { data: bytes, width, height, stride, source, transform, y_invert: false };
        let bounds = self.cast.bounds;
        let shown = if transform % 2 == 1 { height } else { width };
        let scale = f64::from(shown) / bounds.w;
        let blank: Vec<_> = excluded.iter().map(|area| PixelRect::covering(*area, bounds, scale)).collect();
        let Some(upright) = self.shared.pool.borrow_mut().copy(self.cast.display, &picture, &blank) else { return };
        self.owed.borrow_mut().settled();
        self.seq += 1;
        self.shared.sink.push(Frame {
            display: self.cast.display,
            seq: self.seq,
            captured_at,
            width: upright.width,
            height: upright.height,
            stride: upright.stride,
            format: source.output(),
            data: upright.data,
            cursor: self.cursor,
        });
    }
}

/// The names of the nodes a portal session shares.
pub fn node_names(fd: OwnedFd) -> HashMap<u32, String> {
    let names = Rc::new(RefCell::new(HashMap::new()));
    // Nothing found is an answer too: the caller decides what to do without names.
    let _ = collect_names(fd, &names);
    names.take()
}

fn collect_names(fd: OwnedFd, names: &Rc<RefCell<HashMap<u32, String>>>) -> std::result::Result<(), pw::Error> {
    pw::init();
    let main_loop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&main_loop, None)?;
    let core = context.connect_fd_rc(fd, None)?;
    let registry = core.get_registry_rc()?;
    let nodes = Rc::new(RefCell::new(Vec::new()));
    let _found = registry
        .add_listener_local()
        .global({
            let (registry, nodes, names) = (registry.downgrade(), nodes.clone(), names.clone());
            move |object| {
                let Some(registry) = registry.upgrade() else { return };
                if object.type_ != pw::types::ObjectType::Node {
                    return;
                }
                let (id, names) = (object.id, names.clone());
                let Ok(node) = registry.bind::<pw::node::Node, _>(object) else { return };
                let listener = node
                    .add_listener_local()
                    .info(move |info| {
                        if let Some(name) = info.props().and_then(|props| props.get(*pw::keys::MEDIA_NAME)) {
                            names.borrow_mut().insert(id, name.to_owned());
                        }
                    })
                    .register();
                nodes.borrow_mut().push((node, listener));
            }
        })
        .register();
    // One round trip lists the nodes, the second their properties.
    let rounds = Cell::new(0);
    let _done = core
        .add_listener_local()
        .done({
            let (main_loop, core) = (main_loop.clone(), core.downgrade());
            move |_, _| {
                rounds.set(rounds.get() + 1);
                match core.upgrade() {
                    Some(core) if rounds.get() < 3 => drop(core.sync(rounds.get())),
                    _ => main_loop.quit(),
                }
            }
        })
        .register();
    core.sync(0)?;
    let timer = main_loop.loop_().add_timer({
        let main_loop = main_loop.clone();
        move |_| main_loop.quit()
    });
    timer.update_timer(Some(Duration::from_secs(2)), None).into_result()?;
    main_loop.run();
    Ok(())
}

fn serialise(object: pod::Object) -> Vec<u8> {
    let buffer = std::io::Cursor::new(Vec::new());
    let written = pod::serialize::PodSerializer::serialize(buffer, &Value::Object(object));
    written.expect("writing to memory cannot fail").0.into_inner()
}

fn format(max_fps: u32) -> Vec<u8> {
    let any = Rectangle { width: 1, height: 1 };
    let largest = Rectangle { width: 16384, height: 16384 };
    let fps = |num| Fraction { num, denom: 1 };
    serialise(pod::object!(
        SpaTypes::ObjectParamFormat,
        ParamType::EnumFormat,
        pod::property!(FormatProperties::MediaType, Id, MediaType::Video),
        pod::property!(FormatProperties::MediaSubtype, Id, MediaSubtype::Raw),
        // No modifiers are offered, so the compositor hands over plain memory.
        pod::property!(
            FormatProperties::VideoFormat,
            Choice,
            Enum,
            Id,
            VideoFormat::BGRx,
            VideoFormat::BGRx,
            VideoFormat::BGRA,
            VideoFormat::RGBx,
            VideoFormat::RGBA,
        ),
        pod::property!(
            FormatProperties::VideoSize,
            Choice,
            Range,
            Rectangle,
            Rectangle { width: 1920, height: 1080 },
            any,
            largest
        ),
        // A frame rate of zero means "when something changes".
        pod::property!(FormatProperties::VideoFramerate, Choice, Range, Fraction, fps(0), fps(0), fps(1000)),
        pod::property!(
            FormatProperties::VideoMaxFramerate,
            Choice,
            Range,
            Fraction,
            fps(max_fps),
            fps(1),
            fps(max_fps)
        ),
    ))
}

fn update_buffers(stream: &Stream) -> std::result::Result<(), pw::Error> {
    let choice = |choice| Value::Choice(ChoiceValue::Int(Choice(ChoiceFlags::empty(), choice)));
    let memory = (1 << DataType::MemFd.as_raw()) | (1 << DataType::MemPtr.as_raw());
    let buffers = serialise(pod::Object {
        type_: SpaTypes::ObjectParamBuffers.as_raw(),
        id: ParamType::Buffers.as_raw(),
        properties: vec![
            Property::new(sys::SPA_PARAM_BUFFERS_buffers, choice(ChoiceEnum::Range { default: 4, min: 2, max: 8 })),
            Property::new(
                sys::SPA_PARAM_BUFFERS_dataType,
                choice(ChoiceEnum::Flags { default: memory, flags: vec![memory] }),
            ),
        ],
    });
    let meta = |kind: u32, size: Value| {
        serialise(pod::Object {
            type_: SpaTypes::ObjectParamMeta.as_raw(),
            id: ParamType::Meta.as_raw(),
            properties: vec![
                Property::new(sys::SPA_PARAM_META_type, Value::Id(Id(kind))),
                Property::new(sys::SPA_PARAM_META_size, size),
            ],
        })
    };
    // Space for the pointer's picture comes with its position, wanted or not.
    let cursor =
        |side: usize| (size_of::<sys::spa_meta_cursor>() + size_of::<sys::spa_meta_bitmap>() + side * side * 4) as i32;
    let cursor_size = choice(ChoiceEnum::Range { default: cursor(64), min: cursor(1), max: cursor(1024) });
    let cursor = meta(sys::SPA_META_Cursor, cursor_size);
    let crop = meta(sys::SPA_META_VideoCrop, Value::Int(size_of::<sys::spa_meta_region>() as i32));
    let turn = meta(sys::SPA_META_VideoTransform, Value::Int(size_of::<sys::spa_meta_videotransform>() as i32));
    let header = meta(sys::SPA_META_Header, Value::Int(size_of::<sys::spa_meta_header>() as i32));
    let all = [buffers, header, cursor, crop, turn];
    let mut params: Vec<&Pod> = all.iter().filter_map(|bytes| Pod::from_bytes(bytes)).collect();
    stream.update_params(&mut params)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_picture_is_asked_for_ever_more_patiently() {
        let (mut owed, start) = (Owed::default(), Instant::now());
        assert!(!owed.ask(start + Duration::from_secs(9)), "nothing is missing");
        owed.missing(start);
        let asked: Vec<u32> = (0..600).filter(|n| owed.ask(start + Duration::from_millis(100) * *n)).collect();
        assert_eq!(asked[..4], [2, 6, 14, 30]);
        assert!(asked.len() < 16, "not all the time: {}", asked.len());
        owed.settled();
        assert!(!owed.ask(start + Duration::from_secs(99)));
    }
}
