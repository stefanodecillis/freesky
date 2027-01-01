//! A desktop, a microphone and models that exist only in memory.
#![allow(dead_code)]

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::SeqCst},
    },
    time::Duration,
};

use async_trait::async_trait;
use freesky_api::{
    Command, Config, DisplayInfo, Event, Frame, PixelFormat, Point, Rect, SessionState,
    audio::AudioIo,
    config::{Account, ActionSpeed, ApiStyle, Decision, ModelRef, ModelSpeed, Provider},
    model::*,
    platform::*,
    speech::{OnDevice, OnDeviceSpeech},
    telemetry::{Measure, NoTelemetry, Overruled, Signal, Telemetry},
};
use freesky_core::{Core, CoreHandle, ModelFactory, Parts, Services, SignedIn};
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, watch};
use tokio_util::sync::CancellationToken;

pub struct Desktop {
    pub capabilities: Mutex<Capabilities>,
    pub displays: Mutex<Vec<DisplayInfo>>,
    /// Calls that have begun, and those that are complete.
    pub started: AtomicU32,
    pub inputs: Mutex<Vec<InputEvent>>,
    pub held: Mutex<Vec<String>>,
    pub releases: AtomicU32,
    pub opened: Mutex<Vec<String>>,
    pub human: broadcast::Sender<HumanActivity>,
    pub window: Mutex<Option<WindowInfo>>,
    /// How long the user takes to answer the desktop's question about the screen.
    pub dialog_ms: AtomicU64,
    pub element: Mutex<Option<Element>>,
    /// How many questions about a control the application is too busy to answer in time.
    pub busy_lookups: AtomicU64,
    pub focused: Mutex<Option<Element>>,
    /// Where the focus goes with each Tab.
    pub tab_order: Mutex<VecDeque<Element>>,
    /// The window under the pointer, wherever that is.
    pub under: Mutex<Option<WindowInfo>>,
    pub captures: Mutex<Vec<CaptureOptions>>,
    pub capturing: AtomicBool,
    pub pauses: AtomicU32,
    pub stops: AtomicU32,
    /// When `Some`, `start_capture` returns this error instead of starting.
    pub fail_capture: Mutex<Option<PlatformError>>,
    /// The same, but only inside an application.
    pub fail_there: Mutex<Option<PlatformError>>,
    /// When set, `start_capture` never answers (simulating a hung desktop/dialog).
    pub hang_capture: AtomicBool,
    /// When set, `start_capture` returns a channel without sending an initial frame.
    pub no_frames: AtomicBool,
    capture_started: Mutex<Option<tokio::time::Instant>>,
    pub capture_time: Mutex<Duration>,
    frames: Mutex<Option<mpsc::Sender<Frame>>>,
    seq: AtomicU64,
    /// While set, any input that starts is an offence.
    pub forbidden: AtomicBool,
    pub offences: AtomicU32,
    /// Whether input changes the picture.
    pub reacts: AtomicBool,
    /// Whether something else is written everywhere after each change, not only another shade.
    pub rewrites: AtomicBool,
    /// By how many points a page moves down with each click. 0: there is no page.
    pub scrolls: AtomicU64,
    /// How long each input takes, in microseconds.
    pub input_us: AtomicU64,
    /// The application the agent is in, and what it has done there. `inputs` holds only what reached the
    /// whole screen.
    pub place: Mutex<Option<String>>,
    /// Where it has gone, `None` for the whole screen.
    pub ways: Mutex<Vec<Option<String>>>,
    pub inputs_there: Mutex<Vec<InputEvent>>,
    pub forgotten: AtomicU32,
    /// Why it cannot go into an application.
    pub no_way: Mutex<Option<PlatformError>>,
    pub way_ms: AtomicU64,
    pub notes: Mutex<Option<String>>,
    /// It was asked to go elsewhere while it was still recording here.
    pub torn: AtomicBool,
    pub browser: Mutex<Option<String>>,
    /// Single tiles of 32 pixels that look different from the rest, 20 in a row, on each display.
    marks: Mutex<HashMap<(u32, usize), Mark>>,
}

impl Desktop {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            capabilities: Mutex::new(Capabilities {
                desktop: "Mock".into(),
                detects_takeover: true,
                global_escape: true,
                hides_own_windows: true,
                excludes_apps: true,
                overlays: true,
                own_keyboard: false,
                inside_apps: false,
                notices_clicks: true,
            }),
            displays: Mutex::new(vec![display(1, 0.0)]),
            started: AtomicU32::new(0),
            inputs: Mutex::default(),
            held: Mutex::default(),
            releases: AtomicU32::new(0),
            opened: Mutex::default(),
            human: broadcast::channel(64).0,
            window: Mutex::new(Some(window("org.example.Editor"))),
            dialog_ms: AtomicU64::new(0),
            element: Mutex::default(),
            focused: Mutex::default(),
            tab_order: Mutex::default(),
            under: Mutex::default(),
            busy_lookups: AtomicU64::new(0),
            captures: Mutex::default(),
            capturing: AtomicBool::new(false),
            pauses: AtomicU32::new(0),
            stops: AtomicU32::new(0),
            fail_capture: Mutex::default(),
            fail_there: Mutex::default(),
            hang_capture: AtomicBool::new(false),
            no_frames: AtomicBool::new(false),
            capture_started: Mutex::default(),
            capture_time: Mutex::default(),
            frames: Mutex::default(),
            seq: AtomicU64::new(1),
            forbidden: AtomicBool::new(false),
            offences: AtomicU32::new(0),
            reacts: AtomicBool::new(true),
            rewrites: AtomicBool::new(false),
            scrolls: AtomicU64::new(0),
            input_us: AtomicU64::new(0),
            place: Mutex::default(),
            ways: Mutex::default(),
            inputs_there: Mutex::default(),
            forgotten: AtomicU32::new(0),
            no_way: Mutex::default(),
            way_ms: AtomicU64::new(0),
            notes: Mutex::default(),
            torn: AtomicBool::new(false),
            browser: Mutex::default(),
            marks: Mutex::default(),
        })
    }

    /// Sends the current screen contents to the active capture stream without mutating them.
    pub fn deliver(&self) {
        let shade = self.seq.load(SeqCst);
        let written = self.rewrites.load(SeqCst);
        let page = Some(self.scrolls.load(SeqCst)).filter(|by| *by > 0).map(|by| by * self.clicks().len() as u64);
        for display in self.displays_here() {
            if let Some(frames) = &*self.frames.lock().unwrap() {
                let mut frame = frame(display.id, shade, written, page);
                let marks = self.marks.lock().unwrap();
                if !marks.is_empty() {
                    let mut data = frame.data.to_vec();
                    for ((_, tile), mark) in marks.iter().filter(|((on, _), _)| *on == display.id) {
                        let start = (tile / 20 * 640 + tile % 20) * 32 * 4;
                        for row in 0..32 {
                            let pixels = &mut data[start + row * 640 * 4..][..32 * 4];
                            pixels.fill(if let Mark::Written(shade) = mark { *shade } else { 250 });
                            if matches!(mark, Mark::Written(_)) {
                                pixels[row..][..40].fill(20);
                            }
                        }
                    }
                    frame.data = data.into();
                }
                let _ = frames.try_send(frame);
            }
        }
    }

    /// Changes the screen contents, and delivers a new frame if capture is running.
    pub fn paint(&self) {
        self.seq.fetch_add(1, SeqCst);
        self.deliver();
    }

    /// Something shows in these tiles alone, and something else each time.
    pub fn mark(&self, tiles: impl IntoIterator<Item = usize>) {
        self.mark_on(self.displays_here()[0].id, tiles);
    }

    pub fn mark_on(&self, display: u32, tiles: impl IntoIterator<Item = usize>) {
        for tile in tiles {
            let mut marks = self.marks.lock().unwrap();
            let before = if let Some(Mark::Written(shade)) = marks.get(&(display, tile)) { *shade } else { 80 };
            marks.insert((display, tile), Mark::Written(if before < 200 { before + 20 } else { 80 }));
        }
        self.deliver();
    }

    /// Nothing is left in these tiles.
    pub fn empty(&self, tiles: impl IntoIterator<Item = usize>) {
        let display = self.displays_here()[0].id;
        self.marks.lock().unwrap().extend(tiles.into_iter().map(|tile| ((display, tile), Mark::Empty)));
        self.deliver();
    }

    /// Closes the active frame stream without calling `stop_capture` (simulates a lost stream).
    pub fn drop_frames(&self) {
        *self.frames.lock().unwrap() = None;
    }

    pub fn recorded(&self) -> Duration {
        let mut total = *self.capture_time.lock().unwrap();
        if let Some(since) = *self.capture_started.lock().unwrap() {
            total += since.elapsed();
        }
        total
    }

    fn finish_capture(&self) {
        if let Some(since) = self.capture_started.lock().unwrap().take() {
            *self.capture_time.lock().unwrap() += since.elapsed();
        }
        self.capturing.store(false, SeqCst);
        *self.frames.lock().unwrap() = None;
    }

    pub fn place(&self) -> Option<String> {
        self.place.lock().unwrap().clone()
    }

    fn displays_here(&self) -> Vec<DisplayInfo> {
        match self.place() {
            None => self.displays.lock().unwrap().clone(),
            Some(_) => vec![display(9, 0.0)],
        }
    }

    fn go(&self, to: Option<String>) {
        self.torn.fetch_or(self.capturing.load(SeqCst) || !self.held.lock().unwrap().is_empty(), SeqCst);
        *self.place.lock().unwrap() = to.clone();
        self.ways.lock().unwrap().push(to);
    }

    pub fn inputs(&self) -> Vec<InputEvent> {
        self.inputs.lock().unwrap().clone()
    }

    pub fn typed(&self) -> String {
        let text = |event| match event {
            InputEvent::Text { grapheme } => Some(grapheme),
            _ => None,
        };
        self.inputs().into_iter().filter_map(text).collect()
    }

    pub fn clicks(&self) -> Vec<Point> {
        let press = |event| match event {
            InputEvent::Button { down: true, at, .. } => Some(at),
            _ => None,
        };
        self.inputs().into_iter().filter_map(press).collect()
    }

    pub fn under_pointer(&self, role: &str, name: &str) {
        *self.element.lock().unwrap() = Some(element(role, name));
    }

    pub fn focus(&self, role: &str, name: &str) {
        *self.focused.lock().unwrap() = Some(element(role, name));
    }
}

#[derive(Clone, Copy)]
enum Mark {
    Written(u8),
    Empty,
}

pub fn display(id: u32, x: f64) -> DisplayInfo {
    DisplayInfo { id, name: format!("D{id}"), bounds: Rect::new(x, 0.0, 640.0, 384.0), scale: 1.0, primary: id == 1 }
}

pub fn window(app_id: &str) -> WindowInfo {
    WindowInfo { app_id: app_id.into(), app_name: app_id.into(), title: "Window".into(), bounds: None }
}

pub fn element(role: &str, name: &str) -> Element {
    Element { role: role.into(), name: name.into(), bounds: None, focused: false, enabled: true }
}

fn frame(display: u32, seq: u64, written: bool, page: Option<u64>) -> Frame {
    let shade = (seq * 37 % 251) as u8;
    let mut data = vec![shade; 640 * 384 * 4];
    if written {
        for (i, pixel) in data.chunks_mut(4).enumerate() {
            let (letter, line) = ((i % 640 / 10) as u64, (i / 640 / 4) as u64);
            let ink = (letter * 7 + seq * 13 + line * (letter + seq)) % 5 < 2;
            pixel.fill(if ink { 20 } else { 240 });
        }
    }
    if let Some(down) = page {
        for (i, pixel) in data.chunks_mut(4).enumerate() {
            let (letter, line) = ((i % 640 / 10) as u64, (10_000 + (i / 640) as u64 - down) / 4);
            let mixed = (line * 64 + letter).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let ink = (mixed ^ (mixed >> 31)).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 62 == 0;
            pixel.fill(if ink { 20 } else { 240 });
        }
    }
    Frame {
        display,
        seq,
        captured_at: std::time::Instant::now(),
        width: 640,
        height: 384,
        stride: 640 * 4,
        format: PixelFormat::Bgra8,
        data: data.into(),
        cursor: None,
    }
}

#[async_trait]
impl Platform for Desktop {
    fn capabilities(&self) -> Capabilities {
        self.capabilities.lock().unwrap().clone()
    }
    async fn permission(&self, _: Permission) -> PermissionStatus {
        PermissionStatus::Granted
    }
    async fn request_permission(&self, _: Permission) -> Result<PermissionStatus, PlatformError> {
        Ok(PermissionStatus::Granted)
    }
    async fn displays(&self) -> Result<Vec<DisplayInfo>, PlatformError> {
        Ok(self.displays_here())
    }
    async fn start_capture(&self, options: CaptureOptions) -> Result<mpsc::Receiver<Frame>, PlatformError> {
        if self.hang_capture.load(SeqCst) {
            std::future::pending::<()>().await;
        }
        tokio::time::sleep(Duration::from_millis(self.dialog_ms.load(SeqCst))).await;
        if let Some(error) = self.fail_capture.lock().unwrap().clone() {
            return Err(error);
        }
        if let Some(error) = self.fail_there.lock().unwrap().clone().filter(|_| self.place().is_some()) {
            return Err(error);
        }
        let (sender, receiver) = mpsc::channel(8);
        self.captures.lock().unwrap().push(options);
        *self.frames.lock().unwrap() = Some(sender);
        self.capturing.store(true, SeqCst);
        self.capture_started.lock().unwrap().get_or_insert_with(tokio::time::Instant::now);
        if !self.no_frames.load(SeqCst) {
            self.deliver();
        }
        Ok(receiver)
    }
    async fn pause_capture(&self) {
        self.pauses.fetch_add(1, SeqCst);
        self.finish_capture();
    }
    async fn stop_capture(&self) {
        self.stops.fetch_add(1, SeqCst);
        self.finish_capture();
    }
    async fn input(&self, event: InputEvent) -> Result<(), PlatformError> {
        self.started.fetch_add(1, SeqCst);
        if self.forbidden.load(SeqCst) {
            self.offences.fetch_add(1, SeqCst);
        }
        let us = self.input_us.load(SeqCst);
        if us > 0 {
            tokio::time::sleep(Duration::from_micros(us)).await;
        }
        {
            let mut held = self.held.lock().unwrap();
            let (what, down) = match &event {
                InputEvent::Button { button, down, .. } => (format!("{button:?}"), *down),
                InputEvent::Key { key, down } => (key.clone(), *down),
                _ => (String::new(), false),
            };
            held.retain(|other| *other != what);
            if down {
                held.push(what);
            }
        }
        if event == (InputEvent::Key { key: "tab".into(), down: true })
            && let Some(next) = self.tab_order.lock().unwrap().pop_front()
        {
            *self.focused.lock().unwrap() = Some(next);
        }
        match self.place() {
            None => self.inputs.lock().unwrap().push(event),
            Some(_) => self.inputs_there.lock().unwrap().push(event),
        }
        if self.reacts.load(SeqCst) {
            self.paint();
        }
        Ok(())
    }
    async fn release_all(&self) {
        self.held.lock().unwrap().clear();
        self.releases.fetch_add(1, SeqCst);
    }
    fn human_activity(&self) -> broadcast::Receiver<HumanActivity> {
        self.human.subscribe()
    }
    async fn window_at(&self, _: Point) -> Option<WindowInfo> {
        self.under.lock().unwrap().clone()
    }
    async fn active_window(&self) -> Option<WindowInfo> {
        self.window.lock().unwrap().clone()
    }
    async fn element_at(&self, _: Point) -> Option<Element> {
        if self.busy_lookups.load(SeqCst) > 0 {
            self.busy_lookups.fetch_sub(1, SeqCst);
            return None;
        }
        self.element.lock().unwrap().clone()
    }
    async fn focused_element(&self) -> Option<Element> {
        self.focused.lock().unwrap().clone()
    }
    async fn elements(&self, _: usize) -> Vec<Element> {
        vec![]
    }
    async fn open_app(&self, name: &str) -> Result<(), PlatformError> {
        self.opened.lock().unwrap().push(name.into());
        Ok(())
    }
    async fn work_inside(&self, app: &str) -> Result<WindowInfo, PlatformError> {
        tokio::time::sleep(Duration::from_millis(self.way_ms.load(SeqCst))).await;
        if let Some(error) = self.no_way.lock().unwrap().clone() {
            return Err(error);
        }
        self.go(Some(app.into()));
        Ok(WindowInfo { app_id: format!("org.{app}"), app_name: app.into(), ..WindowInfo::default() })
    }
    async fn leave_app(&self) {
        if self.place().is_some() {
            self.go(None);
        }
    }
    async fn app_notes(&self) -> Option<String> {
        self.notes.lock().unwrap().clone()
    }
    async fn forget_apps(&self) {
        self.forgotten.fetch_add(1, SeqCst);
    }
    async fn default_browser(&self) -> Option<String> {
        self.browser.lock().unwrap().clone()
    }
}

#[derive(Default)]
pub struct Audio {
    pub microphone: Mutex<Option<mpsc::Sender<Vec<i16>>>>,
    /// It is on, but nothing comes.
    pub dead: AtomicBool,
    pub played: Mutex<Vec<i16>>,
    pub stopped: AtomicU32,
}

#[async_trait]
impl AudioIo for Audio {
    async fn start_input(&self, _: u32) -> Result<mpsc::Receiver<Vec<i16>>, PlatformError> {
        let (sender, receiver) = mpsc::channel(1000);
        let hiss = sender.downgrade();
        *self.microphone.lock().unwrap() = Some(sender);
        if !self.dead.load(SeqCst) {
            // Even a quiet room delivers samples all the time.
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    let Some(sender) = hiss.upgrade() else { return };
                    let _ = sender.try_send(vec![0; 16]);
                }
            });
        }
        Ok(receiver)
    }
    async fn stop_input(&self) {
        *self.microphone.lock().unwrap() = None;
    }
    async fn play(&self, _: u32, samples: Vec<i16>) -> Result<(), PlatformError> {
        self.played.lock().unwrap().extend(samples);
        Ok(())
    }
    async fn stop_playback(&self) -> u32 {
        self.stopped.fetch_add(1, SeqCst);
        420
    }
}

#[derive(Default)]
pub struct Secrets(pub Mutex<HashMap<String, String>>, pub AtomicBool);

#[async_trait]
impl SecretStore for Secrets {
    async fn get(&self, name: &str) -> Result<Option<String>, PlatformError> {
        Ok(self.0.lock().unwrap().get(name).cloned())
    }
    async fn set(&self, name: &str, value: &str) -> Result<(), PlatformError> {
        if self.1.load(SeqCst) {
            return Err(PlatformError::Failed { message: "it is locked".into() });
        }
        self.0.lock().unwrap().insert(name.into(), value.into());
        Ok(())
    }
    async fn delete(&self, name: &str) -> Result<(), PlatformError> {
        self.0.lock().unwrap().remove(name);
        Ok(())
    }
}

/// One piece of a scripted reply.
#[derive(Clone, Debug)]
pub enum Say {
    /// Input tokens.
    Used(u64),
    Text(&'static str),
    Call(&'static str, Value),
    State(Value),
    Pause(u64),
    Fail(ModelError),
    /// Never says anything again.
    Hang,
}

pub fn click(x: i32, y: i32) -> Say {
    Say::Call("click", json!({"x": x, "y": y}))
}

pub fn keys(keys: &[&str]) -> Say {
    Say::Call("press_keys", json!({ "keys": keys }))
}

pub fn type_text(text: &str) -> Say {
    Say::Call("type_text", json!({"text": text}))
}

pub fn finish() -> Say {
    Say::Call("finish", json!({"summary": "All done."}))
}

#[derive(Default)]
pub struct Models {
    /// One entry per request. When it runs out, the model finishes.
    pub script: Mutex<VecDeque<Vec<Say>>>,
    pub requests: Mutex<Vec<ModelRequest>>,
    /// The questions whether the user has asked for a step, and the answer to all of them.
    pub checks: Mutex<Vec<ModelRequest>>,
    pub verdict: Mutex<&'static str>,
    /// The questions whether something belongs into the memory, and the answers, one by one.
    pub proposals: Mutex<Vec<ModelRequest>>,
    pub rulings: Mutex<VecDeque<&'static str>>,
    pub keys: Mutex<Vec<Option<String>>>,
    pub cancelled: Arc<AtomicU32>,
    pub transcripts: Mutex<VecDeque<&'static str>>,
    pub transcribing_ms: AtomicU64,
    /// How often a provider was asked for a transcriber.
    pub transcribers: AtomicU32,
    pub live: Mutex<Option<LiveEnds>>,
    pub setups: Mutex<Vec<LiveSetup>>,
    /// How many of the next attempts to open a conversation fail.
    pub unreachable: AtomicU32,
    /// The server takes the connection and then says nothing.
    pub deaf: AtomicBool,
    /// The limit of the voice model is used up for so many seconds, which it says after one.
    pub used_up_secs: AtomicU64,
    calls: AtomicU64,
    /// What every provider offers, or why it does not.
    pub offers: Mutex<Option<Result<Vec<ModelInfo>, ModelError>>>,
    /// The keys with which the list was asked for.
    pub listed_with: Mutex<Vec<Option<String>>>,
    /// The browser never comes back.
    pub signs_in_never: AtomicBool,
    /// What was known of the account at each sign-in.
    pub sign_ins: Mutex<Vec<(String, Option<String>)>>,
    pub signed_out: Mutex<Vec<String>>,
    /// How often a sign-in was renewed.
    pub renewals: AtomicU32,
}

pub fn offer(id: &str, purposes: &[Purpose]) -> ModelInfo {
    ModelInfo {
        id: id.into(),
        name: id.to_uppercase(),
        family: "Mock".into(),
        purposes: purposes.into(),
        recommended: vec![],
    }
}

/// The provider's side of a live conversation.
pub struct LiveEnds {
    pub input: mpsc::Receiver<LiveInput>,
    pub events: mpsc::Sender<Result<LiveEvent, ModelError>>,
}

struct Handle(Arc<Models>);

struct CountOnDrop(Arc<AtomicU32>, bool);
impl Drop for CountOnDrop {
    fn drop(&mut self) {
        if !self.1 {
            self.0.fetch_add(1, SeqCst);
        }
    }
}

#[async_trait]
impl VisionModel for Handle {
    fn coordinate_space(&self) -> CoordinateSpace {
        CoordinateSpace::Pixels
    }
    fn max_image_edge(&self) -> u32 {
        1000
    }
    async fn stream(&self, request: ModelRequest, _: CancellationToken) -> Result<ModelStream, ModelError> {
        let script = if request.system.contains("GO or ASK") {
            self.0.checks.lock().unwrap().push(request);
            vec![Say::Pause(1000), Say::Text(*self.0.verdict.lock().unwrap())]
        } else if request.system.contains("or DROP.") {
            self.0.proposals.lock().unwrap().push(request);
            vec![Say::Pause(1000), Say::Text(self.0.rulings.lock().unwrap().pop_front().unwrap_or("DROP"))]
        } else {
            self.0.requests.lock().unwrap().push(request);
            self.0.script.lock().unwrap().pop_front().unwrap_or_else(|| vec![finish()])
        };
        let models = self.0.clone();
        let guard = CountOnDrop(models.cancelled.clone(), false);
        let state = (VecDeque::from(script), models, guard);
        let stream = futures_util::stream::unfold(Some(state), |state| async move {
            let (mut script, models, mut guard) = state?;
            loop {
                let event = match script.pop_front() {
                    Some(Say::Text(text)) => Ok(ModelEvent::TextDelta(text.into())),
                    Some(Say::Call(name, arguments)) => {
                        let id = models.calls.fetch_add(1, SeqCst).to_string();
                        Ok(ModelEvent::ToolCall(ToolCall { id, name: name.into(), arguments }))
                    }
                    Some(Say::State(state)) => Ok(ModelEvent::ProviderState(state)),
                    Some(Say::Used(input_tokens)) => Ok(ModelEvent::Usage(Usage { input_tokens, ..Usage::default() })),
                    Some(Say::Pause(ms)) => {
                        tokio::time::sleep(Duration::from_millis(ms)).await;
                        continue;
                    }
                    Some(Say::Hang) => std::future::pending().await,
                    Some(Say::Fail(error)) => {
                        guard.1 = true;
                        return Some((Err(error), None));
                    }
                    None => {
                        guard.1 = true;
                        return Some((Ok(ModelEvent::Done), None));
                    }
                };
                return Some((event, Some((script, models, guard))));
            }
        });
        Ok(stream.boxed())
    }
}

#[async_trait]
impl Transcriber for Handle {
    async fn transcribe(&self, _: u32, _: Vec<i16>, _: CancellationToken) -> Result<String, ModelError> {
        tokio::time::sleep(Duration::from_millis(self.0.transcribing_ms.load(SeqCst))).await;
        Ok(self.0.transcripts.lock().unwrap().pop_front().unwrap_or_default().into())
    }
}

#[async_trait]
impl LiveModel for Handle {
    fn input_rate(&self) -> u32 {
        16_000
    }
    fn output_rate(&self) -> u32 {
        24_000
    }
    fn max_image_fps(&self) -> f32 {
        1.0
    }
    async fn connect(&self, setup: LiveSetup, _: CancellationToken) -> Result<LiveSession, ModelError> {
        self.0.setups.lock().unwrap().push(setup);
        if self.0.deaf.load(SeqCst) {
            std::future::pending::<()>().await;
        }
        let wait = self.0.used_up_secs.load(SeqCst);
        if wait > 0 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            return Err(ModelError::RateLimited { retry_after: Some(Duration::from_secs(wait)) });
        }
        let failing = self.0.unreachable.load(SeqCst);
        if failing > 0 {
            self.0.unreachable.store(failing - 1, SeqCst);
            return Err(ModelError::Network("unreachable".into()));
        }
        let (input, provider_input) = mpsc::channel(1000);
        let (provider_events, events) = mpsc::channel(1000);
        *self.0.live.lock().unwrap() = Some(LiveEnds { input: provider_input, events: provider_events });
        Ok(LiveSession { input, events })
    }
}

struct Factory(Arc<Models>);

/// A sign-in is "account", then "account 1" and so on, and its key is "key of account 1".
#[async_trait]
impl Services for Factory {
    fn service(&self, id: &str) -> Option<Provider> {
        let (style, base_url) = (ApiStyle::Openai, format!("https://{id}.example/v1"));
        let account = (id == "chatgpt").then_some(Account::Chatgpt);
        let known = ["openai", "chatgpt", "local"].contains(&id);
        known.then(|| Provider { id: id.into(), style, base_url, key_env: None, keyless: id == "local", account })
    }
    fn name(&self, id: &str) -> String {
        format!("The {id}")
    }
    async fn find_server(&self, address: &str, key: Option<&str>) -> Result<Provider, ModelError> {
        if address == "nowhere" {
            return Err(ModelError::Network("no route".into()));
        }
        if key != Some("right") {
            return Err(ModelError::Unauthorized);
        }
        let (id, base_url) = ("proxy".into(), format!("https://{address}/v1"));
        Ok(Provider { id, style: ApiStyle::Auto, base_url, key_env: None, keyless: false, account: None })
    }
    async fn models(&self, _: &Provider, key: Option<&str>) -> Result<Vec<ModelInfo>, ModelError> {
        self.0.listed_with.lock().unwrap().push(key.map(String::from));
        self.0.offers.lock().unwrap().clone().unwrap_or_else(|| Ok(vec![offer("eyes", &[Purpose::Tasks])]))
    }
    fn best(&self, models: &[ModelInfo], purpose: Purpose) -> Option<String> {
        models.iter().find(|model| model.purposes.contains(&purpose)).map(|model| model.id.clone())
    }
    fn new_host(&self) -> Result<String, ModelError> {
        Ok("this computer".into())
    }
    async fn sign_in(
        &self,
        service: &str,
        host: &str,
        registration: Option<&str>,
        open: Box<dyn FnOnce(String) + Send>,
    ) -> Result<SignedIn, ModelError> {
        self.0.sign_ins.lock().unwrap().push((host.into(), registration.map(String::from)));
        open(format!("https://{service}.example/sign-in"));
        if self.0.signs_in_never.load(SeqCst) {
            std::future::pending::<()>().await;
        }
        if registration == Some("of somebody else") {
            return Err(ModelError::BadRequest("that was another account".into()));
        }
        Ok(SignedIn { secret: "account".into(), registration: Some("registered".into()) })
    }
    async fn usable_key(&self, secret: &str) -> Result<(String, Option<String>), ModelError> {
        if secret == "ended" {
            return Err(ModelError::Unauthorized);
        }
        let new = format!("account {}", self.0.renewals.fetch_add(1, SeqCst) + 1);
        Ok((format!("key of {new}"), Some(new)))
    }
    async fn sign_out(&self, secret: &str) -> Result<(), ModelError> {
        self.0.signed_out.lock().unwrap().push(secret.into());
        Ok(())
    }
}

impl ModelFactory for Factory {
    fn vision(
        &self,
        _: &Provider,
        _: &ModelRef,
        key: Option<&str>,
        _: ModelSpeed,
    ) -> Result<Arc<dyn VisionModel>, ModelError> {
        self.0.keys.lock().unwrap().push(key.map(String::from));
        Ok(Arc::new(Handle(self.0.clone())))
    }
    fn live(&self, _: &Provider, _: &ModelRef, _: Option<&str>) -> Result<Arc<dyn LiveModel>, ModelError> {
        Ok(Arc::new(Handle(self.0.clone())))
    }
    fn transcriber(&self, _: &Provider, _: &ModelRef, _: Option<&str>) -> Result<Arc<dyn Transcriber>, ModelError> {
        self.0.transcribers.fetch_add(1, SeqCst);
        Ok(Arc::new(Handle(self.0.clone())))
    }
}

/// Listening on this computer. Nothing is downloaded: the test says how far it is.
pub struct Here {
    state: watch::Sender<OnDevice>,
    pub orders: Mutex<Vec<&'static str>>,
    /// What was downloaded turns out to be damaged.
    pub damaged: AtomicBool,
    models: Arc<Models>,
}

pub const BYTES: u64 = 279_000_000;
pub const ABSENT: OnDevice = OnDevice::Absent { bytes: BYTES };
pub const READY: OnDevice = OnDevice::Ready { bytes: BYTES };

impl Here {
    pub fn is(&self, state: OnDevice) {
        self.state.send_replace(state);
    }

    fn order(&self, order: &'static str) {
        self.orders.lock().unwrap().push(order);
    }

    pub fn orders(&self) -> Vec<&'static str> {
        std::mem::take(&mut self.orders.lock().unwrap())
    }
}

#[async_trait]
impl OnDeviceSpeech for Here {
    fn state(&self) -> watch::Receiver<OnDevice> {
        self.state.subscribe()
    }
    fn install(&self) {
        self.order("install");
    }
    fn cancel(&self) {
        self.order("cancel");
    }
    fn remove(&self) {
        self.order("remove");
    }
    async fn transcriber(&self) -> Result<Arc<dyn Transcriber>, ModelError> {
        self.order("listen");
        if self.damaged.load(SeqCst) {
            self.is(ABSENT);
            return Err(ModelError::Server("the download is damaged".into()));
        }
        Ok(Arc::new(Handle(self.models.clone())))
    }
}

/// Writes down what is measured.
#[derive(Default)]
pub struct Notebook {
    pub measures: Mutex<Vec<Measure>>,
    pub configs: Mutex<Vec<Config>>,
    pub closed: AtomicBool,
    /// What the environment is said to decide.
    pub overruled: Mutex<Overruled>,
    pub tokens: Mutex<Vec<Option<String>>>,
}

#[async_trait]
impl Telemetry for Notebook {
    fn configure(&self, config: &Config) {
        self.configs.lock().unwrap().push(config.clone());
    }
    fn record(&self, measure: Measure) {
        self.measures.lock().unwrap().push(measure);
    }
    fn overruled(&self) -> Overruled {
        self.overruled.lock().unwrap().clone()
    }
    fn authorize(&self, token: Option<&str>) -> Result<(), String> {
        if token == Some("nonsense") {
            return Err("This is no token.".into());
        }
        self.tokens.lock().unwrap().push(token.map(String::from));
        Ok(())
    }
    async fn test(&self, _: Signal, endpoint: &str) -> Result<(), String> {
        if endpoint == "http://here" { Ok(()) } else { Err("Nobody is there.".into()) }
    }
    async fn close(&self) {
        self.closed.store(true, SeqCst);
    }
}

pub struct Rig {
    pub core: CoreHandle,
    pub events: mpsc::UnboundedReceiver<Event>,
    pub desktop: Arc<Desktop>,
    pub audio: Arc<Audio>,
    pub secrets: Arc<Secrets>,
    pub models: Arc<Models>,
    pub here: Arc<Here>,
    pub dir: tempfile::TempDir,
    pub seen: Vec<Event>,
}

pub fn config() -> Config {
    let mut config = Config::default();
    config.providers.push(Provider {
        id: "mock".into(),
        style: ApiStyle::Openai,
        base_url: "http://localhost/v1".into(),
        key_env: None,
        keyless: true,
        account: None,
    });
    config.agent = ModelRef { provider: "mock".into(), model: "eyes".into(), coordinates: None };
    config.control.action_speed = ActionSpeed::Fast;
    // Most tests are about the question itself.
    config.safety.communicate = Decision::Confirm;
    config.safety.delete = Decision::Confirm;
    config.safety.purchase = Decision::Confirm;
    config
}

impl Rig {
    pub fn new(script: impl IntoIterator<Item = Vec<Say>>) -> Self {
        Self::with(config(), script)
    }

    pub fn with(config: Config, script: impl IntoIterator<Item = Vec<Say>>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.toml"), toml::to_string(&config).unwrap()).unwrap();
        Self::in_dir(dir, script)
    }

    pub fn in_dir(dir: tempfile::TempDir, script: impl IntoIterator<Item = Vec<Say>>) -> Self {
        Self::measured(dir, script, Arc::new(NoTelemetry))
    }

    pub fn measured(
        dir: tempfile::TempDir,
        script: impl IntoIterator<Item = Vec<Say>>,
        telemetry: Arc<dyn Telemetry>,
    ) -> Self {
        Self::start(dir, script, telemetry, OnDevice::Unsupported)
    }

    /// `here`: how far listening on this computer is.
    pub fn listening_here(config: Config, here: OnDevice, script: impl IntoIterator<Item = Vec<Say>>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("config.toml"), toml::to_string(&config).unwrap()).unwrap();
        Self::start(dir, script, Arc::new(NoTelemetry), here)
    }

    fn start(
        dir: tempfile::TempDir,
        script: impl IntoIterator<Item = Vec<Say>>,
        telemetry: Arc<dyn Telemetry>,
        here: OnDevice,
    ) -> Self {
        let (desktop, audio, secrets) = (Desktop::new(), Arc::new(Audio::default()), Arc::new(Secrets::default()));
        let models = Arc::new(Models { script: Mutex::new(script.into_iter().collect()), ..Models::default() });
        let here = Arc::new(Here {
            state: watch::channel(here).0,
            orders: Mutex::default(),
            damaged: AtomicBool::new(false),
            models: models.clone(),
        });
        let (core, events) = Core::start(Parts {
            platform: desktop.clone(),
            audio: audio.clone(),
            secrets: secrets.clone(),
            models: Arc::new(Factory(models.clone())),
            services: Arc::new(Factory(models.clone())),
            speech: here.clone(),
            config_dir: dir.path().into(),
            telemetry,
        });
        Self { core, events, desktop, audio, secrets, models, here, dir, seen: vec![] }
    }

    pub fn instruct(&self, text: &str) {
        self.core.send(Command::Instruct { text: text.into() });
    }

    pub fn begin(&self, text: &str) {
        self.core.send(Command::Activate);
        self.instruct(text);
    }

    /// Reads events until one matches, and returns what was made of it.
    pub async fn until<T>(&mut self, what: &str, mut f: impl FnMut(&Event) -> Option<T>) -> T {
        let limit = tokio::time::sleep(Duration::from_secs(120));
        tokio::pin!(limit);
        loop {
            tokio::select! {
                biased;
                event = self.events.recv() => {
                    let event = event.expect("the core ended");
                    let found = f(&event);
                    self.seen.push(event);
                    if let Some(found) = found {
                        return found;
                    }
                }
                () = &mut limit => panic!("waited in vain for {what}; last events: {:#?}", &self.seen[self.seen.len().saturating_sub(8)..]),
            }
        }
    }

    pub async fn state(&mut self, wanted: SessionState) {
        self.until(&format!("{wanted:?}"), |e| matches!(e, Event::State { state } if *state == wanted).then_some(()))
            .await;
    }

    pub async fn finished(&mut self) -> String {
        self.until("the end of the task", |e| match e {
            Event::TaskFinished { summary, .. } => Some(summary.clone()),
            _ => None,
        })
        .await
    }

    pub async fn confirmation(&mut self) -> (u64, String) {
        self.until("a confirmation", |e| match e {
            Event::ConfirmationNeeded { id, message, .. } => Some((*id, message.clone())),
            _ => None,
        })
        .await
    }

    pub async fn problem(&mut self) -> String {
        self.until("a problem", |e| match e {
            Event::Problem { message, .. } => Some(message.clone()),
            _ => None,
        })
        .await
    }

    pub async fn eventually(&self, what: &str, f: impl Fn(&Self) -> bool) {
        for _ in 0..4000 {
            if f(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("never happened: {what}");
    }

    /// Everything the model was told in its latest request, without the pictures.
    pub fn told(&self) -> String {
        format!("{:?}", self.models.requests.lock().unwrap().last().expect("no request yet").turns)
    }

    pub fn requests(&self) -> usize {
        self.models.requests.lock().unwrap().len()
    }
}

/// Every call has exactly one result, right after it.
pub fn assert_well_formed(request: &ModelRequest) {
    assert!(matches!(request.turns.first(), Some(Turn::User(_))));
    for (n, turn) in request.turns.iter().enumerate() {
        if let Turn::Assistant { calls, .. } = turn
            && !calls.is_empty()
        {
            let Some(Turn::ToolResults { results, .. }) = request.turns.get(n + 1) else {
                panic!("calls without results: {:?}", request.turns);
            };
            assert!(calls.iter().map(|c| &c.id).eq(results.iter().map(|r| &r.call_id)));
        }
    }
    let user = |t: &Turn| matches!(t, Turn::User(_) | Turn::ToolResults { .. });
    assert!(request.turns.windows(2).all(|pair| !(user(&pair[0]) && user(&pair[1]))));
}
