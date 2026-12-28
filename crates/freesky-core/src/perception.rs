//! Watches the screen, decides when it has settled, and prepares it for a model.
//!
//! The screen is recorded only while somebody holds a [`Watch`]. The agent takes one when the
//! model begins to ask for a step and lets go of it with the next picture in hand, so there is
//! no recording while the model thinks, the user is asked, or nothing is going on at all.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

use fast_image_resize::{
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer,
    images::{Image, ImageRef},
};
use freesky_api::{
    DisplayId, DisplayInfo, EncodedImage, Frame, PixelFormat, Point,
    model::CoordinateSpace,
    platform::{CaptureOptions, Platform, PlatformError},
};
use tokio::{
    sync::{Notify, mpsc, watch},
    task::spawn_blocking,
    time::{Instant, timeout, timeout_at},
};
use tokio_util::sync::CancellationToken;

use crate::{Events, safety};

const MAX_FPS: u32 = 30;
const TILE: usize = 32;
const QUIET: Duration = Duration::from_millis(150);
/// How long an application may take to show any reaction to an input. Until then a still
/// screen means that it has not reacted yet, not that nothing will happen.
const REACTION_LIMIT: Duration = Duration::from_millis(800);
/// A click often shows in steps: the button darkens, and only then does its list open. The
/// first step tells how fast this application is right now, and so how long to expect
/// between the steps. Measured on a busy machine: 200, 690 and 790 ms.
const STEPS: f64 = 2.5;
/// A single reaction can seem too quick, when it still belongs to the step before. So the
/// slowest of the last few counts, and before there are any, this.
const FIRST_GUESS: Duration = Duration::from_millis(200);
const REMEMBERED: usize = 4;
const LONGEST_QUIET: Duration = Duration::from_millis(800);
const SETTLE_LIMIT: Duration = Duration::from_secs(2);
/// A small area that keeps changing is a spinner or a caret, not the page.
const SMALL_AREA: usize = 12;
const RESTLESS_AFTER: u8 = 3;
const RESTLESS_MEMORY: Duration = Duration::from_millis(1500);
/// macOS answers every recording with a sign in the menu bar, and the sign is in the pictures. It moves
/// for up to 730 ms after the first one, and would pass for the reaction to an input.
const SIGN_APPEARS: Duration = Duration::from_secs(1);
/// The first picture may have to wait for the user to answer a system prompt.
const MOST_CHANGES: usize = 64;
const FIRST_FRAME_LIMIT: Duration = Duration::from_secs(60);
const OTHER_DISPLAYS_LIMIT: Duration = Duration::from_millis(300);
/// The first picture after a pause. By then the user has long agreed to the recording.
const CURRENT_FRAME_LIMIT: Duration = Duration::from_secs(3);
const EXCLUSION_POLL: Duration = Duration::from_millis(150);
const JPEG_QUALITY: u8 = 82;

/// One display as a model sees it, and the way back to desktop coordinates.
#[derive(Debug, Clone)]
pub(crate) struct Screen {
    pub display: DisplayInfo,
    pub image: EncodedImage,
    pub frame: Frame,
}

impl Screen {
    /// `None` if the position lies outside the picture.
    pub fn to_desktop(&self, x: f64, y: f64, space: CoordinateSpace) -> Option<Point> {
        let (w, h) = match space {
            CoordinateSpace::Pixels => (f64::from(self.image.width), f64::from(self.image.height)),
            CoordinateSpace::Normalized1000 => (1000.0, 1000.0),
        };
        // Models do answer with the far edge itself, which belongs to the next display.
        let place = |v: f64, size: f64, start: f64, length: f64| {
            (0.0..=size).contains(&v).then(|| start + (v / size * length).min(length - 1.0).max(0.0))
        };
        let b = self.display.bounds;
        Some(Point::new(place(x, w, b.x, b.w)?, place(y, h, b.y, b.h)?))
    }
}

#[derive(Debug)]
pub(crate) enum NoScreen {
    /// This excluded application is in front.
    Excluded(String),
    Failed(PlatformError),
}

/// How often each tile changed lately.
#[derive(Default)]
struct Motion(BTreeMap<usize, (u8, Instant)>);

impl Motion {
    /// While nobody looked no time has passed for it. A caret blinks on where it was.
    fn skip(&mut self, pause: Duration) {
        self.0.values_mut().for_each(|(_, at)| *at += pause);
    }

    fn is_meaningful(&mut self, changed: &[usize], now: Instant) -> bool {
        self.0.retain(|_, (_, at)| now - *at < RESTLESS_MEMORY);
        let mut fresh = changed.len() > SMALL_AREA;
        for tile in changed {
            let (count, at) = self.0.entry(*tile).or_insert((0, now));
            (*count, *at) = (count.saturating_add(1), now);
            fresh |= *count <= RESTLESS_AFTER;
        }
        fresh
    }
}

enum Status {
    Running,
    Excluded(String),
    Failed(PlatformError),
}

struct State {
    /// Only from the present recording: what is older says nothing about now.
    seen: BTreeMap<DisplayId, Frame>,
    /// When the first of these pictures came.
    begun: BTreeMap<DisplayId, Instant>,
    motion: BTreeMap<DisplayId, Motion>,
    /// When the last recording ended.
    paused: Option<Instant>,
    /// When something meaningful changed, the latest last.
    changes: VecDeque<Instant>,
    /// How long the last inputs took to show.
    pace: VecDeque<Duration>,
    status: Status,
}

impl State {
    fn new() -> Self {
        Self {
            seen: BTreeMap::new(),
            begun: BTreeMap::new(),
            motion: BTreeMap::new(),
            paused: None,
            changes: VecDeque::new(),
            pace: VecDeque::from([FIRST_GUESS]),
            status: Status::Running,
        }
    }

    /// `changed` are the tiles that differ from the picture before, `None` if it cannot be compared.
    fn add(&mut self, frame: Frame, mut changed: Option<Vec<usize>>, now: Instant) {
        if let Some(paused) = self.paused.take() {
            self.motion.values_mut().for_each(|motion| motion.skip(now - paused));
        }
        if !self.seen.contains_key(&frame.display) {
            self.begun.insert(frame.display, now);
        }
        if self.begun.get(&frame.display).is_some_and(|begun| now - *begun < SIGN_APPEARS)
            && let Some(tiles) = &mut changed
        {
            tiles.retain(|tile| !is_in_menu_bar(&frame, *tile));
        }
        let motion = self.motion.entry(frame.display).or_default();
        if changed.is_none_or(|tiles| motion.is_meaningful(&tiles, now)) {
            if self.changes.len() == MOST_CHANGES {
                self.changes.pop_front();
            }
            self.changes.push_back(now);
        }
        self.seen.insert(frame.display, frame);
    }
}

struct Inner {
    platform: Arc<dyn Platform>,
    state: Mutex<State>,
    news: Notify,
    events: Events,
    excluded: Mutex<Vec<String>>,
    /// How many pictures in a row were taken without knowing which application was in front.
    unknown_in_front: AtomicU32,
    restart: Notify,
    watchers: watch::Sender<Watchers>,
    /// From when somebody begins to watch until the desktop has stopped recording, for this one or for the one
    /// before it.
    recording: watch::Sender<bool>,
}

#[derive(Clone, Copy, Default)]
struct Watchers {
    count: usize,
    /// Goes up whenever somebody watches again after nobody did.
    period: u64,
}

/// The screen is recorded for as long as one of these exists.
pub(crate) struct Watch(Arc<Inner>);

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.watchers.send_modify(|watchers| watchers.count -= 1);
    }
}

/// Ready to record until [`Perception::stop`], or until this is dropped.
pub(crate) struct Perception {
    inner: Arc<Inner>,
    running: CancellationToken,
}

impl Drop for Perception {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Perception {
    /// `turn` makes a new capture wait until the previous one has fully stopped.
    pub fn start(
        platform: Arc<dyn Platform>,
        excluded: Vec<String>,
        events: Events,
        turn: Arc<tokio::sync::Mutex<()>>,
    ) -> Self {
        let inner = Arc::new(Inner {
            platform,
            state: Mutex::new(State::new()),
            news: Notify::new(),
            events,
            excluded: Mutex::new(excluded),
            unknown_in_front: AtomicU32::new(0),
            restart: Notify::new(),
            watchers: watch::Sender::default(),
            // As far as anybody knows: the one before may not have stopped yet.
            recording: watch::Sender::new(true),
        });
        let cancel = CancellationToken::new();
        let task = inner.clone();
        let stop = cancel.clone();
        tokio::spawn(async move {
            let _turn = turn.lock().await;
            task.recording.send_replace(false);
            tokio::select! {
                biased;
                () = stop.cancelled() => {}
                () = task.run() => {}
            }
            task.platform.stop_capture().await;
            task.events.capturing(Some(false), None);
            task.recording.send_replace(false);
        });
        Self { inner, running: cancel }
    }

    pub fn stop(&self) {
        self.running.cancel();
    }

    pub fn watch(&self) -> Watch {
        let mut is_first = false;
        self.inner.watchers.send_modify(|watchers| {
            is_first = watchers.count == 0;
            watchers.count += 1;
            watchers.period += u64::from(is_first);
        });
        if is_first {
            // What went wrong before is no answer to whoever looks now.
            self.inner.update(|state| state.status = Status::Running);
        }
        Watch(self.inner.clone())
    }

    /// Waits until nothing is recorded any more. Whoever asks has stopped watching before.
    pub async fn rest(&self) {
        // The sender lives in `self`, so this cannot fail.
        let _ = self.inner.recording.subscribe().wait_for(|recording| !recording).await;
    }

    /// Waits for a picture of now from each of these displays. An input may only follow it: its
    /// effect is told by the difference. `false` if there is none.
    pub async fn is_current(&self, screens: &[Screen]) -> bool {
        let deadline = Instant::now() + CURRENT_FRAME_LIMIT;
        loop {
            let news = self.inner.news.notified();
            {
                let state = self.inner.state.lock().unwrap();
                if screens.iter().all(|screen| state.seen.contains_key(&screen.display.id)) {
                    return true;
                }
                // Nothing will come, and what the agent may do there is decided elsewhere.
                if !matches!(state.status, Status::Running) {
                    return matches!(state.status, Status::Excluded(_));
                }
            }
            if timeout_at(deadline, news).await.is_err() {
                return false;
            }
        }
    }

    /// Pictures taken under the old list are dropped, and capture starts again.
    pub fn exclude(&self, apps: Vec<String>) {
        *self.inner.excluded.lock().unwrap() = apps;
        self.inner.update(|state| state.seen.clear());
        if self.inner.watchers.borrow().count > 0 {
            self.inner.restart.notify_one();
        }
    }

    /// Waits until nothing meaningful has changed for a moment. After an input, that moment
    /// begins with the application's first reaction to it, and lasts longer if that was slow.
    pub async fn settle(&self, since: Instant, after_input: bool) {
        loop {
            let news = self.inner.news.notified();
            let (reaction, last, slowest) = {
                let state = self.inner.state.lock().unwrap();
                let reaction = state.changes.iter().find(|at| **at > since).map(|first| *first - since);
                let last = state.changes.back().copied().filter(|at| *at > since).unwrap_or(since);
                (reaction, last, state.pace.iter().copied().max().unwrap_or(FIRST_GUESS))
            };
            let until = match reaction {
                None if after_input => since + REACTION_LIMIT,
                Some(reaction) if after_input => {
                    last + reaction.max(slowest).mul_f64(STEPS).clamp(QUIET, LONGEST_QUIET)
                }
                _ => last + QUIET,
            };
            let until = until.min(since + SETTLE_LIMIT);
            if Instant::now() >= until {
                if let Some(reaction) = reaction.filter(|_| after_input) {
                    let pace = &mut self.inner.state.lock().unwrap().pace;
                    pace.push_back(reaction);
                    if pace.len() > REMEMBERED {
                        pace.pop_front();
                    }
                }
                return;
            }
            let _ = timeout(until - Instant::now(), news).await;
        }
    }

    /// The newest picture of every display, no larger than `max_edge`.
    pub async fn screens(&self, max_edge: u32) -> Result<Vec<Screen>, NoScreen> {
        let displays = self.inner.platform.displays().await.map_err(NoScreen::Failed)?;
        let frames = self.frames(&displays).await?;
        if let Some(app) = self.inner.excluded_in_front().await {
            return Err(NoScreen::Excluded(app));
        }
        self.inner.warn_if_blind();
        let screens = displays.into_iter().filter_map(|display| {
            let frame = frames.get(&display.id)?.clone();
            let picture = frame.clone();
            let encoding = spawn_blocking(move || encode(&picture, max_edge));
            Some(async move {
                let image = encoding.await.ok().flatten().ok_or_else(|| {
                    NoScreen::Failed(PlatformError::Failed { message: "A captured picture was unusable.".into() })
                })?;
                Ok(Screen { display, image, frame })
            })
        });
        futures_util::future::try_join_all(screens).await
    }

    /// Whether this place still looks as it does in the picture the model has seen. Without a
    /// picture of now, see [`Perception::is_current`], there is nothing to say.
    pub fn is_unchanged(&self, seen: &Screen, at: Point) -> bool {
        let state = self.inner.state.lock().unwrap();
        let now = state.seen.get(&seen.display.id).cloned();
        drop(state);
        now.is_none_or(|now| same_place(&seen.frame, &now, &seen.display, at))
    }

    pub async fn until_not_excluded(&self) {
        loop {
            let news = self.inner.news.notified();
            if !matches!(self.inner.state.lock().unwrap().status, Status::Excluded(_))
                && self.inner.excluded_in_front().await.is_none()
            {
                return;
            }
            let _ = timeout(EXCLUSION_POLL, news).await;
        }
    }

    async fn frames(&self, displays: &[DisplayInfo]) -> Result<BTreeMap<DisplayId, Frame>, NoScreen> {
        let mut deadline = Instant::now() + FIRST_FRAME_LIMIT;
        let mut waiting_for_all = false;
        loop {
            let news = self.inner.news.notified();
            {
                let state = self.inner.state.lock().unwrap();
                match &state.status {
                    Status::Excluded(app) => return Err(NoScreen::Excluded(app.clone())),
                    Status::Failed(error) => return Err(NoScreen::Failed(error.clone())),
                    Status::Running => {}
                }
                let frames: BTreeMap<_, _> =
                    displays.iter().filter_map(|d| state.seen.get(&d.id).map(|frame| (d.id, frame.clone()))).collect();
                if !frames.is_empty() && (frames.len() == displays.len() || Instant::now() >= deadline) {
                    return Ok(frames);
                }
                if !frames.is_empty() && !waiting_for_all {
                    waiting_for_all = true;
                    deadline = Instant::now() + OTHER_DISPLAYS_LIMIT;
                }
            }
            if timeout_at(deadline, news).await.is_err() && !waiting_for_all {
                return Err(NoScreen::Failed(PlatformError::Failed {
                    message: "The desktop sent no picture of the screen.".into(),
                }));
            }
        }
    }
}

impl Inner {
    fn update(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.state.lock().unwrap());
        self.news.notify_waiters();
    }

    /// Records whenever somebody watches, until this is dropped.
    async fn run(&self) {
        let mut watchers = self.watchers.subscribe();
        loop {
            // The sender lives in `self`, so no wait can fail.
            // Noted in the same moment, so that `rest` cannot slip in between.
            let begins = |now: &Watchers| {
                let begins = now.count > 0;
                self.recording.send_if_modified(|recording| begins && !std::mem::replace(recording, true));
                begins
            };
            let period = watchers.wait_for(begins).await.map_or(0, |now| now.period);
            self.update(|state| state.status = Status::Running);
            let error = tokio::select! {
                biased;
                _ = watchers.wait_for(|now| now.count == 0) => None,
                error = self.record() => Some(error),
            };
            let failed = error.is_some();
            // First of all: whoever watches again while this is still ending has to wait for new ones.
            self.update(|state| {
                state.seen.clear();
                state.paused.get_or_insert_with(Instant::now);
                if let Some(error) = error {
                    state.status = Status::Failed(error);
                }
            });
            self.platform.pause_capture().await;
            self.events.capturing(Some(false), None);
            self.recording.send_replace(false);
            if failed {
                // Whoever watches next may have more luck.
                let _ = watchers.wait_for(|now| now.period != period).await;
            }
        }
    }

    /// Runs until capture fails. The desktop either blanks excluded applications for
    /// us, or capture ends for as long as one of them is in front.
    async fn record(&self) -> PlatformError {
        loop {
            if let Some(app) = self.excluded_in_front().await {
                self.platform.pause_capture().await;
                self.events.capturing(Some(false), None);
                self.update(|state| {
                    state.seen.clear();
                    state.status = Status::Excluded(app);
                });
                while self.excluded_in_front().await.is_some() {
                    tokio::time::sleep(EXCLUSION_POLL).await;
                }
                self.update(|state| state.status = Status::Running);
            }
            let options = CaptureOptions { max_fps: MAX_FPS, excluded_apps: self.excluded.lock().unwrap().clone() };
            let frames = match self.platform.start_capture(options).await {
                Ok(frames) => frames,
                Err(error) => return error,
            };
            self.events.capturing(Some(true), None);
            if !self.receive(frames).await {
                return PlatformError::SessionLost { reason: "the screen is no longer being captured".into() };
            }
        }
    }

    /// `true` when capture has to start over: an excluded application came to the
    /// front, or the list of them changed.
    async fn receive(&self, mut frames: mpsc::Receiver<Frame>) -> bool {
        let mut poll = tokio::time::interval(EXCLUSION_POLL);
        loop {
            let first = tokio::select! {
                biased;
                () = self.restart.notified() => return true,
                _ = poll.tick(), if self.must_watch_apps() => {
                    if self.excluded_in_front().await.is_some() {
                        return true;
                    }
                    continue;
                }
                frame = frames.recv() => match frame {
                    Some(frame) => frame,
                    None => return false,
                },
            };
            let mut newest = BTreeMap::from([(first.display, first)]);
            while let Ok(frame) = frames.try_recv() {
                newest.insert(frame.display, frame);
            }
            // Asked after the frame was taken, so a picture of the application cannot slip through.
            if self.excluded_in_front().await.is_some() {
                return true;
            }
            for frame in newest.into_values().filter(is_sound) {
                self.look(frame).await;
            }
        }
    }

    async fn look(&self, frame: Frame) {
        let before = self.state.lock().unwrap().seen.get(&frame.display).cloned();
        let after = frame.clone();
        let changed = match before {
            Some(before) => spawn_blocking(move || changed_tiles(&before, &after)).await.unwrap_or_default(),
            // The first picture is what later ones are compared with, not a change.
            None => Some(vec![]),
        };
        let now = Instant::now();
        self.update(|state| state.add(frame, changed, now));
    }

    fn must_watch_apps(&self) -> bool {
        !self.excluded.lock().unwrap().is_empty() && !self.platform.capabilities().excludes_apps
    }

    /// Going on is a choice the user has to be able to make, so say it, but only once and
    /// not for a moment in which nothing was open.
    fn warn_if_blind(&self) {
        if self.must_watch_apps() && self.unknown_in_front.fetch_add(1, Ordering::Relaxed) == 2 {
            let message = "FreeSky cannot tell which application is in front, so the model may see excluded ones.";
            let hint = "Keep private windows closed or minimised while a session is open.";
            self.events.problem((message.into(), Some(hint.into())));
        }
    }

    async fn excluded_in_front(&self) -> Option<String> {
        if !self.must_watch_apps() {
            return None;
        }
        let window = self.platform.active_window().await?;
        self.unknown_in_front.store(0, Ordering::Relaxed);
        safety::is_excluded(&window, &self.excluded.lock().unwrap()).then(|| safety::app(&window).to_string())
    }
}

fn is_sound(frame: &Frame) -> bool {
    let row = frame.width as usize * 4;
    frame.width > 0
        && frame.height > 0
        && frame.width <= u16::MAX.into()
        && frame.height <= u16::MAX.into()
        && frame.stride as usize >= row
        && frame.data.len() >= frame.stride as usize * (frame.height as usize - 1) + row
}

/// Whether a person would say that something happened between the two.
pub(crate) fn differs(before: &[Screen], after: &[Screen]) -> bool {
    before.len() != after.len()
        || before.iter().zip(after).any(|(a, b)| changed_tiles(&a.frame, &b.frame).is_none_or(|tiles| tiles.len() > 2))
}

/// Whether what was at this place in the older picture is still there. Asked before a click: a
/// list may have been sorted anew, or a window may have come up. Compares shapes, not colours,
/// so a row that is now selected or a button that became active is still the same.
pub(crate) fn same_place(before: &Frame, now: &Frame, display: &DisplayInfo, at: Point) -> bool {
    /// A line of text around the point, in points of the desktop.
    const HALF: (f64, f64) = (60.0, 11.0);
    /// Out of 255. Less is a shadow or a rounding.
    const VISIBLE: f64 = 32.0;
    if (before.width, before.height, before.format) != (now.width, now.height, now.format) {
        return false;
    }
    if Arc::ptr_eq(&before.data, &now.data) {
        return true;
    }
    let area = display.bounds;
    let range = |at: f64, half: f64, start: f64, length: f64, pixels: u32| {
        let scale = f64::from(pixels) / length;
        let edge = |v: f64| ((v - start) * scale).round().clamp(0.0, f64::from(pixels)) as usize;
        edge(at - half)..edge(at + half)
    };
    let columns = range(at.x, HALF.0, area.x, area.w, before.width);
    let rows = range(at.y, HALF.1, area.y, area.h, before.height);
    let light = |frame: &Frame, x: usize, y: usize| {
        let pixel = &frame.data[y * frame.stride as usize + x * 4..][..3];
        // Red and blue weigh the same here, whatever their order.
        (f64::from(pixel[0]) + 2.0 * f64::from(pixel[1]) + f64::from(pixel[2])) / 4.0
    };
    let (mut count, mut visible) = (0.0, 0.0);
    let (mut a_sum, mut b_sum, mut aa, mut bb, mut ab) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for y in rows {
        for x in columns.clone() {
            let (a, b) = (light(before, x, y), light(now, x, y));
            count += 1.0;
            visible += f64::from((a - b).abs() > VISIBLE);
            (a_sum, b_sum) = (a_sum + a, b_sum + b);
            (aa, bb, ab) = (aa + a * a, bb + b * b, ab + a * b);
        }
    }
    // A caret or the pointer is no other thing.
    if visible <= count * 0.03 {
        return true;
    }
    let spread = |sum: f64, squares: f64| (squares / count - (sum / count).powi(2)).max(0.0).sqrt();
    let (a, b) = (spread(a_sum, aa), spread(b_sum, bb));
    match (a > 4.0, b > 4.0) {
        // Only the colour of an empty area.
        (false, false) => true,
        (true, true) => ((ab / count - a_sum / count * b_sum / count) / (a * b)).abs() >= 0.8,
        _ => false,
    }
}

/// Indices of the tiles that differ, `None` if the frames cannot be compared.
/// Reads every second row: nothing worth noticing is a single pixel high.
fn changed_tiles(a: &Frame, b: &Frame) -> Option<Vec<usize>> {
    if (a.display, a.width, a.height, a.format) != (b.display, b.width, b.height, b.format) {
        return None;
    }
    if Arc::ptr_eq(&a.data, &b.data) {
        return Some(vec![]);
    }
    let (width, height) = (a.width as usize, a.height as usize);
    let columns = width.div_ceil(TILE);
    let mut changed = vec![false; columns * height.div_ceil(TILE)];
    for y in (0..height).step_by(2) {
        let row = |f: &Frame| y * f.stride as usize..y * f.stride as usize + width * 4;
        let (row_a, row_b) = (&a.data[row(a)], &b.data[row(b)]);
        if row_a == row_b {
            continue;
        }
        for (x, (tile_a, tile_b)) in row_a.chunks(TILE * 4).zip(row_b.chunks(TILE * 4)).enumerate() {
            let tile = &mut changed[y / TILE * columns + x];
            // The fourth byte is undefined.
            *tile = *tile
                || (tile_a != tile_b
                    && tile_a.as_chunks::<4>().0.iter().zip(tile_b.as_chunks::<4>().0).any(|(p, q)| p[..3] != q[..3]));
        }
    }
    Some(changed.iter().enumerate().filter_map(|(i, c)| c.then_some(i)).collect())
}

/// The bar is at most 37 points high, less than a 25th of any display that has it.
fn is_in_menu_bar(frame: &Frame, tile: usize) -> bool {
    tile / (frame.width as usize).div_ceil(TILE) * TILE < frame.height as usize / 25
}

fn encode(frame: &Frame, max_edge: u32) -> Option<EncodedImage> {
    let (width, height) = (frame.width, frame.height);
    let row = width as usize * 4;
    let tight: Vec<u8>;
    let pixels = if frame.stride as usize == row {
        &frame.data[..row * height as usize]
    } else {
        tight =
            frame.data.chunks(frame.stride as usize).take(height as usize).flat_map(|r| &r[..row]).copied().collect();
        &tight
    };
    let shrink = (f64::from(max_edge.max(1)) / f64::from(width.max(height))).min(1.0);
    let scaled = |v: u32| ((f64::from(v) * shrink).round() as u32).max(1);
    let (w, h) = (scaled(width), scaled(height));
    let color = match frame.format {
        PixelFormat::Bgra8 => jpeg_encoder::ColorType::Bgra,
        PixelFormat::Rgba8 => jpeg_encoder::ColorType::Rgba,
    };
    let mut data = Vec::new();
    let encoder = jpeg_encoder::Encoder::new(&mut data, JPEG_QUALITY);
    if (w, h) == (width, height) {
        encoder.encode(pixels, w as u16, h as u16, color).ok()?;
    } else {
        let source = ImageRef::new(width, height, pixels, PixelType::U8x4).ok()?;
        let mut small = Image::new(w, h, PixelType::U8x4);
        let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Hamming)).use_alpha(false);
        Resizer::new().resize(&source, &mut small, &options).ok()?;
        encoder.encode(small.buffer(), w as u16, h as u16, color).ok()?;
    }
    Some(EncodedImage { mime: "image/jpeg", width: w, height: h, data: data.into() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use freesky_api::Rect;

    fn frame(width: u32, height: u32, pad: u32, paint: impl Fn(u32, u32) -> [u8; 3]) -> Frame {
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..width {
                data.extend(paint(x, y));
                data.push((x % 251) as u8);
            }
            data.extend(std::iter::repeat_n(7, pad as usize));
        }
        Frame {
            display: 1,
            seq: 0,
            captured_at: std::time::Instant::now(),
            width,
            height,
            stride: width * 4 + pad,
            format: PixelFormat::Bgra8,
            data: data.into(),
            cursor: None,
        }
    }

    fn screen(bounds: Rect, scale: f64, width: u32, height: u32) -> Screen {
        Screen {
            display: DisplayInfo { id: 1, name: String::new(), bounds, scale, primary: true },
            image: EncodedImage { mime: "image/jpeg", width, height, data: Arc::from([]) },
            frame: frame(1, 1, 0, |_, _| [0; 3]),
        }
    }

    #[test]
    fn model_positions_map_to_the_right_display() {
        // A 2x display to the left of the origin, sent at half its physical size.
        let left = screen(Rect::new(-1440.0, 100.0, 1440.0, 900.0), 2.0, 1568, 980);
        let p = left.to_desktop(784.0, 490.0, CoordinateSpace::Pixels).unwrap();
        assert_eq!((p.x, p.y), (-720.0, 550.0));
        let p = left.to_desktop(500.0, 0.0, CoordinateSpace::Normalized1000).unwrap();
        assert_eq!((p.x, p.y), (-720.0, 100.0));
        let edge = left.to_desktop(1568.0, 980.0, CoordinateSpace::Pixels).unwrap();
        assert!(left.display.bounds.contains(edge), "{edge:?}");
        for (x, y) in [(1569.0, 1.0), (-1.0, 1.0), (f64::NAN, 1.0), (1.0, f64::INFINITY)] {
            assert!(left.to_desktop(x, y, CoordinateSpace::Pixels).is_none());
        }
    }

    #[test]
    fn only_visible_differences_count() {
        let before = frame(100, 70, 12, |_, _| [9; 3]);
        let mut same = frame(100, 70, 12, |_, _| [9; 3]);
        let noisy: Vec<u8> = same
            .data
            .iter()
            .enumerate()
            .map(|(i, b)| if i % 412 >= 400 || i % 412 % 4 == 3 { 0 } else { *b })
            .collect();
        same.data = noisy.into();
        assert_eq!(changed_tiles(&before, &same), Some(vec![]), "alpha and padding are not pictures");
        let moved = frame(100, 70, 0, |x, y| if x >= 96 && y >= 64 { [0; 3] } else { [9; 3] });
        assert_eq!(changed_tiles(&before, &moved), Some(vec![11]));
        assert_eq!(changed_tiles(&before, &frame(99, 70, 0, |_, _| [9; 3])), None);
    }

    #[test]
    fn pictures_are_shrunk_but_never_enlarged() {
        let picture = frame(400, 200, 16, |x, _| [x as u8; 3]);
        let small = encode(&picture, 100).unwrap();
        assert_eq!((small.width, small.height), (100, 50));
        assert_eq!(&small.data[..2], [0xFF, 0xD8]);
        let same = encode(&picture, 4000).unwrap();
        assert_eq!((same.width, same.height), (400, 200));
    }

    #[test]
    fn a_place_is_known_by_its_shapes_not_by_its_colours() {
        let display = DisplayInfo {
            id: 1,
            name: String::new(),
            bounds: Rect::new(-200.0, 0.0, 200.0, 60.0),
            scale: 2.0,
            primary: true,
        };
        // Something like writing: strokes that differ from word to word.
        let ink = |word: u32, x: u32, y: u32| {
            let (letter, row) = (x / 14, y / 5 % 5);
            (100..300).contains(&x) && (45..75).contains(&y) && (letter * 7 + word * 13 + row * (letter + word)) % 5 < 2
        };
        let row = |word: u32, paper: u8, pen: u8| {
            frame(400, 120, 0, move |x, y| [if ink(word, x, y) { pen } else { paper }; 3])
        };
        let at = Point::new(-100.0, 30.0);
        let same = |a: &Frame, b: &Frame| same_place(a, b, &display, at);
        let file = row(1, 250, 30);
        assert!(same(&file, &row(1, 250, 30)));
        assert!(same(&file, &row(1, 200, 20)), "the pointer is over it");
        assert!(same(&file, &row(1, 60, 255)), "it is selected");
        assert!(!same(&file, &row(2, 250, 30)), "another file has moved up");
        assert!(!same(&file, &row(3, 60, 255)));
        let empty = frame(400, 120, 0, |_, _| [250; 3]);
        assert!(!same(&file, &empty) && !same(&empty, &file), "it is gone, or something came up");
        assert!(same(&empty, &frame(400, 120, 0, |_, _| [90; 3])));
        let caret = frame(400, 120, 0, |x, y| [if x == 150 && (45..75).contains(&y) { 0 } else { 250 }; 3]);
        assert!(same(&empty, &caret));
        let elsewhere = frame(400, 120, 0, |x, y| {
            [if x < 60 {
                0
            } else if ink(1, x, y) {
                30
            } else {
                250
            }; 3]
        });
        assert!(same(&file, &elsewhere), "what happens beside it does not matter");
        assert!(!same(&file, &frame(300, 120, 0, |_, _| [250; 3])), "the display has changed");
        assert!(same_place(&file, &row(2, 250, 30), &display, Point::new(-200.0, 0.0)), "a corner of the screen");
    }

    #[test]
    fn a_spinner_stops_counting_but_the_page_around_it_does_not() {
        let (mut motion, begun) = (Motion::default(), Instant::now());
        let at = |frame: u32| begun + Duration::from_millis(33) * frame;
        let spinner = [40, 41, 60, 61];
        let counted = (0..60).filter(|n| motion.is_meaningful(&spinner, at(*n))).count();
        assert_eq!(counted, usize::from(RESTLESS_AFTER));
        assert!(motion.is_meaningful(&[40, 41, 60, 61, 200], at(61)), "something appeared elsewhere");
        let page: Vec<usize> = (0..300).collect();
        assert!((62..80).all(|n| motion.is_meaningful(&page, at(n))), "a large animation is worth waiting for");
        assert!(!motion.is_meaningful(&[], at(81)));

        // After a pause the caret is still a caret.
        let (mut motion, caret) = (Motion::default(), [40]);
        let counted = (0..6).filter(|n| motion.is_meaningful(&caret, at(n * 18))).count();
        assert_eq!(counted, usize::from(RESTLESS_AFTER));
        motion.skip(Duration::from_secs(60));
        assert!(!motion.is_meaningful(&caret, at(6 * 18) + Duration::from_secs(60)));
    }

    #[test]
    fn the_sign_of_a_recording_is_no_reaction() {
        let (mut state, begun) = (State::new(), Instant::now());
        // Ten columns. The bar of this display is 40 pixels high, so it reaches into the second row.
        let mut changes = |tiles: &[usize], ms: u64| {
            let picture = frame(320, 1000, 0, |_, _| [0; 3]);
            state.add(picture, Some(tiles.to_vec()), begun + Duration::from_millis(ms));
            state.changes.len()
        };
        assert_eq!(changes(&[], 5000), 0);
        assert_eq!(changes(&[8, 9, 19], 5100), 0, "only the sign");
        assert_eq!(changes(&[9, 25], 5200), 1, "something below the bar as well");
        assert_eq!(changes(&[7], 6100), 2, "by now the sign is there");
        // Every recording brings it again.
        state.seen.clear();
        let picture = || frame(320, 1000, 0, |_, _| [0; 3]);
        state.add(picture(), Some(vec![]), begun + Duration::from_secs(20));
        state.add(picture(), Some(vec![6]), begun + Duration::from_millis(20_500));
        assert_eq!(state.changes.len(), 2);
    }

    /// `cargo test --release -p freesky-core -- --ignored --nocapture cost`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn cost_of_looking_at_a_5k_display() {
        let paint = |x: u32, y: u32| [(x / 9 * 31) as u8, (y / 17 * 7) as u8, (x * y / 64) as u8];
        let (a, b) = (frame(5120, 2880, 0, paint), frame(5120, 2880, 0, paint));
        let time = |name: &str, f: &dyn Fn()| {
            let begun = std::time::Instant::now();
            (0..10).for_each(|_| f());
            println!("{name}: {:.1} ms", begun.elapsed().as_secs_f64() * 100.0);
        };
        time("compare", &|| assert_eq!(changed_tiles(&a, &b), Some(vec![])));
        time("encode at 1568", &|| assert!(encode(&a, 1568).is_some()));
        let laptop = frame(2880, 1800, 0, paint);
        time("encode a 2880x1800 display at 1568", &|| assert!(encode(&laptop, 1568).is_some()));
    }
}
