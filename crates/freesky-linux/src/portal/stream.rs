//! Reading the screen casts a portal session offers, over PipeWire.

use std::{
    cell::RefCell,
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
            meta::{MetaCursor, MetaVideoCrop, MetaVideoTransform},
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
    /// A picture was kept back, so another is needed once the reason is gone.
    withheld: Rc<RefCell<bool>>,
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
                let _ = ready.send(Err(error));
            }
        });
        let reader = Self { stop, thread: Some(thread.context("could not start a thread")?) };
        started.recv().context("the capture thread ended early")?.context("could not read the screen from PipeWire")?;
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
    ready: &std::sync::mpsc::Sender<std::result::Result<(), pw::Error>>,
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
        let withheld = Rc::new(RefCell::new(false));
        let reading = Reading {
            cast,
            shared: shared.clone(),
            format: VideoInfoRaw::new(),
            seq: 0,
            cursor: None,
            withheld: withheld.clone(),
        };
        let listener = stream
            .add_local_listener_with_user_data(reading)
            .state_changed({
                let quit = quit.clone();
                move |_, _, old, new| {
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
        streams.push((stream, listener, withheld));
    }
    let _ = ready.send(Ok(()));

    // Restarting a stream makes the compositor send a whole picture again.
    let restart: Vec<_> = streams.iter().map(|(stream, _, withheld)| (stream.clone(), withheld.clone())).collect();
    let timer = main_loop.loop_().add_timer(move |_| {
        if shared.sink.is_closed() {
            return quit();
        }
        for (stream, withheld) in &restart {
            if *withheld.borrow() && shared.scene.excluded().is_some() {
                *withheld.borrow_mut() = false;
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
        // Only the newest buffer matters, but every one has the pointer in it.
        let mut newest = None;
        while let Some(buffer) = stream.dequeue_buffer() {
            self.follow_cursor(&buffer);
            let has_picture = |buffer: &mut pw::buffer::Buffer| {
                buffer.datas_mut().first().is_some_and(|data| {
                    data.chunk().size() > 0 && !data.chunk().flags().contains(ChunkFlags::CORRUPTED)
                })
            };
            let mut buffer = buffer;
            if has_picture(&mut buffer) {
                newest = Some(buffer);
            }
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
            *self.withheld.borrow_mut() = true;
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
    let all = [buffers, cursor, crop, turn];
    let mut params: Vec<&Pod> = all.iter().filter_map(|bytes| Pod::from_bytes(bytes)).collect();
    stream.update_params(&mut params)
}
