//! One Wayland connection for everything but capture: displays, activity notices,
//! activation tokens, and FreeSky's virtual devices on wlroots.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Instant,
};

use freesky_api::{Point, Rect};
use tokio::sync::oneshot;
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop,
    globals::{GlobalList, GlobalListContents, registry_queue_init},
    protocol::{
        wl_callback::{self, WlCallback},
        wl_output::{self, WlOutput},
        wl_registry::{self, WlRegistry},
        wl_seat::{self, WlSeat},
    },
};
use wayland_protocols::{
    ext::idle_notify::v1::client::{
        ext_idle_notification_v1::{self, ExtIdleNotificationV1},
        ext_idle_notifier_v1::ExtIdleNotifierV1,
    },
    xdg::{
        activation::v1::client::{
            xdg_activation_token_v1::{self, XdgActivationTokenV1},
            xdg_activation_v1::XdgActivationV1,
        },
        xdg_output::zv1::client::{
            zxdg_output_manager_v1::ZxdgOutputManagerV1,
            zxdg_output_v1::{self, ZxdgOutputV1},
        },
    },
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1, zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

use crate::{
    error::{Context, Result, lost, unsupported},
    layout::{self, Output},
    takeover::Takeover,
};

/// Read by callers, written by the thread that receives events.
struct Shared {
    outputs: Mutex<BTreeMap<u32, Output>>,
    takeover: Arc<Takeover>,
    /// Injections the compositor has not confirmed yet. Activity it reports in the
    /// meantime is ours, because it answers one connection strictly in order.
    unconfirmed: AtomicUsize,
    has_input_devices: AtomicBool,
    closing: AtomicBool,
    dead: AtomicBool,
}

pub struct Wayland {
    conn: Connection,
    qh: QueueHandle<State>,
    globals: GlobalList,
    shared: Arc<Shared>,
    seat: WlSeat,
    /// Whether the compositor tells us when anybody uses an input device.
    pub notices_activity: bool,
}

impl Wayland {
    /// `watch_activity` matters only where nothing better is available.
    pub fn connect(takeover: Arc<Takeover>, watch_activity: bool) -> Result<Self> {
        Self::connect_as(takeover, watch_activity, None)
    }

    /// `seat`: whose pointer and keyboard to use, if the compositor has more than one.
    pub fn connect_as(takeover: Arc<Takeover>, watch_activity: bool, seat: Option<&str>) -> Result<Self> {
        let conn = Connection::connect_to_env().map_err(|_| {
            unsupported("no Wayland session was found. FreeSky needs GNOME, KDE Plasma, Sway or Hyprland on Wayland")
        })?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn).context("could not talk to the compositor")?;
        let qh = queue.handle();
        let shared = Arc::new(Shared {
            outputs: Mutex::default(),
            takeover,
            unconfirmed: AtomicUsize::new(0),
            has_input_devices: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            dead: AtomicBool::new(false),
        });
        let no_seat = || unsupported("this compositor has no input seat");
        let mut state = State {
            shared: shared.clone(),
            xdg_outputs: globals.bind(&qh, 1..=3, ()).ok(),
            outputs: HashMap::new(),
            seats: Vec::new(),
        };
        let registry = globals.registry();
        let seat: WlSeat = match seat {
            None => globals.bind(&qh, 1..=7, ()).map_err(|_| no_seat())?,
            Some(name) => {
                for global in globals.contents().clone_list() {
                    if global.interface == WlSeat::interface().name {
                        let _: WlSeat = registry.bind(global.name, global.version.min(7), &qh, ());
                    }
                }
                queue.roundtrip(&mut state).context("could not talk to the compositor")?;
                queue.roundtrip(&mut state).context("could not talk to the compositor")?;
                let named = state.seats.iter().find(|(_, known)| known == name);
                named.map(|(seat, _)| seat.clone()).ok_or_else(no_seat)?
            }
        };
        for global in globals.contents().clone_list() {
            if global.interface == WlOutput::interface().name {
                state.add_output(registry, &qh, global.name, global.version);
            }
        }
        let notifier: Option<ExtIdleNotifierV1> = watch_activity.then(|| globals.bind(&qh, 1..=2, ()).ok()).flatten();
        if let Some(notifier) = &notifier {
            // With the shortest timeout there is, every single event is reported. Zero
            // would do on Sway and Plasma, but Hyprland then says nothing. Version 2
            // keeps working while a video holds the screen on.
            if notifier.version() >= 2 {
                notifier.get_input_idle_notification(1, &seat, &qh, ());
            } else {
                notifier.get_idle_notification(1, &seat, &qh, ());
            }
        }
        // The first round delivers the objects, the second what they had to say.
        for _ in 0..3 {
            queue.roundtrip(&mut state).context("could not talk to the compositor")?;
        }
        if state.xdg_outputs.is_none() {
            return Err(unsupported("this compositor does not say where its displays are (no xdg-output)"));
        }
        std::thread::Builder::new()
            .name("freesky-wayland".into())
            .spawn(move || receive(queue, state))
            .context("could not start a thread")?;
        Ok(Self { conn, qh, globals, shared, seat, notices_activity: notifier.is_some() })
    }

    pub fn offers(&self, interface: &str) -> bool {
        self.globals.contents().with_list(|list| list.iter().any(|global| global.interface == interface))
    }

    pub fn outputs(&self) -> Vec<Output> {
        self.shared.outputs.lock().unwrap().values().cloned().collect()
    }

    /// The nearest position that is on a display.
    pub fn on_screen(&self, at: Point) -> Option<Point> {
        layout::clamp(at, self.areas())
    }

    pub fn extent(&self) -> Option<Rect> {
        layout::extent(self.areas())
    }

    fn areas(&self) -> Vec<Rect> {
        self.shared.outputs.lock().unwrap().values().map(|output| output.bounds).collect()
    }

    /// Whether applications know of a pointer and a keyboard.
    pub fn has_input_devices(&self) -> bool {
        self.shared.has_input_devices.load(Ordering::SeqCst)
    }

    /// FreeSky's own pointer and keyboard, where the compositor allows them.
    pub fn virtual_devices(&self) -> Result<(ZwlrVirtualPointerV1, ZwpVirtualKeyboardV1)> {
        let missing = |what: &str| unsupported(format!("this compositor does not let applications control the {what}"));
        let pointers: ZwlrVirtualPointerManagerV1 =
            self.globals.bind(&self.qh, 1..=2, ()).map_err(|_| missing("pointer"))?;
        let keyboards: ZwpVirtualKeyboardManagerV1 =
            self.globals.bind(&self.qh, 1..=1, ()).map_err(|_| missing("keyboard"))?;
        Ok((
            pointers.create_virtual_pointer(Some(&self.seat), &self.qh, ()),
            keyboards.create_virtual_keyboard(&self.seat, &self.qh, ()),
        ))
    }

    /// Sends requests that inject input, and waits until the compositor has handled them.
    pub async fn inject(&self, requests: impl FnOnce()) -> Result<()> {
        self.shared.unconfirmed.fetch_add(1, Ordering::SeqCst);
        requests();
        self.confirmed(true).await
    }

    /// Everything the compositor notices from now on is ours, until it has answered a
    /// question asked after the end. For input that goes another way than this
    /// connection, to a compositor that handles both in turn.
    pub fn injecting(self: &Arc<Self>) -> Injecting {
        self.shared.unconfirmed.fetch_add(1, Ordering::SeqCst);
        Injecting(self.clone())
    }

    async fn confirmed(&self, injection: bool) -> Result<()> {
        let (sender, receiver) = oneshot::channel();
        self.conn.display().sync(&self.qh, Sync { injection, done: Mutex::new(Some(sender)) });
        let gone = || lost("the compositor closed the connection");
        self.conn.flush().map_err(|_| gone())?;
        if self.shared.dead.load(Ordering::SeqCst) {
            return Err(gone());
        }
        receiver.await.map_err(|_| gone())
    }

    /// Lets an application we start take the focus, if the compositor agrees.
    pub async fn activation_token(&self, app_id: &str) -> Option<String> {
        let activation: XdgActivationV1 = self.globals.bind(&self.qh, 1..=1, ()).ok()?;
        let (sender, receiver) = oneshot::channel();
        let token = activation.get_activation_token(&self.qh, Mutex::new(Some(sender)));
        token.set_app_id(app_id.to_owned());
        token.commit();
        self.conn.flush().ok()?;
        tokio::time::timeout(std::time::Duration::from_millis(200), receiver).await.ok()?.ok()
    }
}

pub struct Injecting(Arc<Wayland>);

impl Drop for Injecting {
    fn drop(&mut self) {
        let Wayland { conn, qh, .. } = &*self.0;
        // The answer to this ends it. Nobody has to wait for that.
        conn.display().sync(qh, Sync { injection: true, done: Mutex::new(None) });
        let _ = conn.flush();
    }
}

impl Drop for Wayland {
    fn drop(&mut self) {
        self.shared.closing.store(true, Ordering::SeqCst);
        // Any event wakes the receiving thread, which then sees that it is over.
        self.conn.display().sync(&self.qh, Sync { injection: false, done: Mutex::new(None) });
        let _ = self.conn.flush();
    }
}

fn receive(mut queue: EventQueue<State>, mut state: State) {
    while !state.shared.closing.load(Ordering::SeqCst) {
        if queue.blocking_dispatch(&mut state).is_err() {
            state.shared.dead.store(true, Ordering::SeqCst);
            break;
        }
    }
}

struct Sync {
    injection: bool,
    done: Mutex<Option<oneshot::Sender<()>>>,
}

pub struct State {
    shared: Arc<Shared>,
    xdg_outputs: Option<ZxdgOutputManagerV1>,
    outputs: HashMap<u32, (WlOutput, Option<ZxdgOutputV1>, Output)>,
    seats: Vec<(WlSeat, String)>,
}

impl State {
    fn add_output(&mut self, registry: &WlRegistry, qh: &QueueHandle<Self>, id: u32, version: u32) {
        let output: WlOutput = registry.bind(id, version.min(4), qh, id);
        let xdg = self.xdg_outputs.as_ref().map(|manager| manager.get_xdg_output(&output, qh, id));
        let blank = Output {
            id,
            name: format!("display-{id}"),
            bounds: Rect::default(),
            mode: (0, 0),
            transform: 0,
            refresh: 0.0,
        };
        self.outputs.insert(id, (output, xdg, blank));
    }

    fn publish(&self) {
        let complete = self.outputs.iter().filter(|(_, (_, _, output))| output.bounds.w > 0.0 && output.mode.0 > 0);
        let complete: BTreeMap<_, _> = complete.map(|(id, (_, _, output))| (*id, output.clone())).collect();
        let mut current = self.shared.outputs.lock().unwrap();
        if *current != complete {
            *current = complete;
            drop(current);
            self.shared.takeover.displays_changed();
        }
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
                state.add_output(registry, qh, name, version);
            }
            wl_registry::Event::GlobalRemove { name } => {
                if let Some((output, xdg, _)) = state.outputs.remove(&name) {
                    xdg.iter().for_each(ZxdgOutputV1::destroy);
                    if output.version() >= 3 {
                        output.release();
                    }
                    state.publish();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for State {
    fn event(state: &mut Self, _: &WlOutput, event: wl_output::Event, id: &u32, _: &Connection, _: &QueueHandle<Self>) {
        let Some((.., output)) = state.outputs.get_mut(id) else { return };
        match event {
            wl_output::Event::Mode { flags: WEnum::Value(flags), width, height, refresh }
                if flags.contains(wl_output::Mode::Current) =>
            {
                output.mode = (width.max(0) as u32, height.max(0) as u32);
                output.refresh = f64::from(refresh) / 1000.0;
            }
            wl_output::Event::Geometry { transform, .. } => output.transform = transform.into(),
            wl_output::Event::Name { name } => output.name = name,
            wl_output::Event::Done => state.publish(),
            _ => {}
        }
    }
}

impl Dispatch<ZxdgOutputV1, u32> for State {
    fn event(
        state: &mut Self,
        _: &ZxdgOutputV1,
        event: zxdg_output_v1::Event,
        id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some((.., output)) = state.outputs.get_mut(id) else { return };
        match event {
            zxdg_output_v1::Event::LogicalPosition { x, y } => {
                (output.bounds.x, output.bounds.y) = (f64::from(x), f64::from(y));
            }
            zxdg_output_v1::Event::LogicalSize { width, height } => {
                (output.bounds.w, output.bounds.h) = (f64::from(width), f64::from(height));
            }
            zxdg_output_v1::Event::Name { name } => output.name = name,
            // Replaced by wl_output.done in version 3, still the only one before that.
            zxdg_output_v1::Event::Done => state.publish(),
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(state: &mut Self, seat: &WlSeat, event: wl_seat::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_seat::Event::Name { name } = event {
            return state.seats.push((seat.clone(), name));
        }
        let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = event else { return };
        let both = wl_seat::Capability::Pointer | wl_seat::Capability::Keyboard;
        state.shared.has_input_devices.store(has.contains(both), Ordering::SeqCst);
    }
}

/// The text of a keymap another program shares.
pub fn read_keymap(fd: std::os::fd::BorrowedFd, size: usize) -> Option<String> {
    let mut bytes = vec![0; size];
    let mut read = 0;
    // The descriptor is shared with other clients, so its position cannot be trusted.
    while read < size {
        match rustix::io::pread(fd, &mut bytes[read..], read as u64) {
            Ok(0) => break,
            Ok(count) => read += count,
            Err(rustix::io::Errno::INTR) => {}
            Err(_) => return None,
        }
    }
    bytes.truncate(bytes.iter().position(|byte| *byte == 0).unwrap_or(read));
    String::from_utf8(bytes).ok()
}

impl Dispatch<WlCallback, Sync> for State {
    fn event(
        state: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        sync: &Sync,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = event {
            if sync.injection {
                state.shared.unconfirmed.fetch_sub(1, Ordering::SeqCst);
            }
            if let Some(done) = sync.done.lock().unwrap().take() {
                let _ = done.send(());
            }
        }
    }
}

impl Dispatch<ExtIdleNotificationV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ExtIdleNotificationV1,
        event: ext_idle_notification_v1::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_idle_notification_v1::Event::Resumed = event
            && state.shared.unconfirmed.load(Ordering::SeqCst) == 0
        {
            state.shared.takeover.activity_seen(Instant::now());
        }
    }
}

impl Dispatch<XdgActivationTokenV1, Mutex<Option<oneshot::Sender<String>>>> for State {
    fn event(
        _: &mut Self,
        proxy: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        waiting: &Mutex<Option<oneshot::Sender<String>>>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            if let Some(waiting) = waiting.lock().unwrap().take() {
                let _ = waiting.send(token);
            }
            proxy.destroy();
        }
    }
}

delegate_noop!(State: ignore ZxdgOutputManagerV1);
delegate_noop!(State: ignore ExtIdleNotifierV1);
delegate_noop!(State: ignore XdgActivationV1);
delegate_noop!(State: ignore ZwlrVirtualPointerManagerV1);
delegate_noop!(State: ignore ZwlrVirtualPointerV1);
delegate_noop!(State: ignore ZwpVirtualKeyboardManagerV1);
delegate_noop!(State: ignore ZwpVirtualKeyboardV1);
