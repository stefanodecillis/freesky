//! Watches the screen, decides when it has settled, and prepares it for a model.
//!
//! The screen is recorded only while somebody holds a [`Watch`]. The agent takes one when the
//! model begins to ask for a step and lets go of it with the next picture in hand, so there is
//! no recording while the model thinks, the user is asked, or nothing is going on at all. During a
//! wait there is, because the screen can end it ([`Perception::ready`]), unless it cannot.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    ops::Range,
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
    DisplayId, DisplayInfo, EncodedImage, Frame, PixelFormat, Point, Rect,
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
/// How long the screen has to stand still before a wait ends early. Many pages draw themselves once, stand still for a
/// second or more, and only then change nearly everywhere. Too early is dear, because the model has to look once more.
pub(crate) const QUIET_WHEN_READY: Duration = Duration::from_millis(1500);
/// A small change holds a wait only if it goes on for this long, without a longer pause than that: a loading sign, a
/// text that is being written. A caret, a clock and a button that changes do not. A caret beside a clock does: with
/// shorter pauses it would not, but then some pages are taken for done too early, which is worse than a longer wait.
const GOES_ON: Duration = Duration::from_millis(400);
/// As much of the screen has to be new before something has come, one part in so many. A browser with the address of a
/// page that is still blank shows less, and so does a message that comes up for a moment.
const SOMETHING: usize = 10;
/// What moves above the bar while the agent works is no window of ours to the core. In points.
const ABOVE_OUR_BAR: f64 = 80.0;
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

/// What a wait has seen so far, of each display by itself: a film on one says nothing about the other.
struct Waiting {
    /// The tiles with our own windows in them.
    ours: BTreeMap<DisplayId, BTreeSet<usize>>,
    displays: BTreeMap<DisplayId, Calm>,
}

/// How still a display is.
struct Calm {
    /// When something was last on the move, or when nobody knew.
    stirred: Instant,
    /// Since when small changes have followed each other, and the last of them.
    going_on: Option<(Instant, Instant)>,
    /// Something has changed since it was last compared with what the model saw.
    changed: bool,
}

impl Calm {
    fn since(now: Instant) -> Self {
        Self { stirred: now, going_on: None, changed: true }
    }

    /// `changed` as in [`State::add`].
    fn note(&mut self, changed: Option<usize>, now: Instant) {
        if changed == Some(0) {
            return;
        }
        let since = self.going_on.filter(|(_, last)| now - *last < GOES_ON).map_or(now, |(since, _)| since);
        (self.going_on, self.changed) = (Some((since, now)), true);
        if changed.is_none_or(|tiles| tiles > SMALL_AREA) || now - since >= GOES_ON {
            self.stirred = now;
        }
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
    /// While there is a wait that the screen can end.
    waiting: Option<Waiting>,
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
            waiting: None,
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
            // Nobody knows what went on before.
            self.waiting.iter_mut().for_each(|waiting| _ = waiting.displays.insert(frame.display, Calm::since(now)));
        }
        if self.begun.get(&frame.display).is_some_and(|begun| now - *begun < SIGN_APPEARS)
            && let Some(tiles) = &mut changed
        {
            tiles.retain(|tile| !is_in_menu_bar(&frame, *tile));
        }
        if let Some(waiting) = &mut self.waiting {
            let ours = waiting.ours.get(&frame.display);
            let is_ours = |tile: &&usize| ours.is_some_and(|ours| ours.contains(tile));
            let others = changed.as_ref().map(|tiles| tiles.iter().filter(|tile| !is_ours(tile)).count());
            waiting.displays.entry(frame.display).or_insert(Calm::since(now)).note(others, now);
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

    /// Waits until something has come on a display that is not in these pictures, and nothing has moved there for a while:
    /// no page that is being drawn, no sign that turns. Then what was waited for is most likely there. That the screen
    /// stands still says nothing by itself, because it did so before, too. `ours`: where our own windows are, if the
    /// pictures show them.
    pub async fn ready(&self, seen: &[Screen], ours: impl Fn() -> Vec<Rect>) {
        struct Over<'a>(&'a Inner);
        impl Drop for Over<'_> {
            fn drop(&mut self) {
                self.0.state.lock().unwrap().waiting = None;
            }
        }
        let places = || {
            let windows = ours();
            seen.iter().map(|screen| (screen.display.id, tiles_below(screen, &windows))).collect::<BTreeMap<_, _>>()
        };
        {
            let mut state = self.inner.state.lock().unwrap();
            let displays = state.seen.keys().map(|display| (*display, Calm::since(Instant::now()))).collect();
            state.waiting = Some(Waiting { ours: places(), displays });
        }
        let _over = Over(&self.inner);
        loop {
            let news = self.inner.news.notified();
            // They can move meanwhile.
            let ours = places();
            let now = Instant::now();
            let (mut still, mut next) = (Vec::new(), None::<Instant>);
            {
                let mut state = self.inner.state.lock().unwrap();
                let state = &mut *state;
                let waiting = state.waiting.as_mut().expect("one wait at a time");
                waiting.ours.clone_from(&ours);
                for screen in seen {
                    let id = screen.display.id;
                    let (Some(picture), Some(calm)) = (state.seen.get(&id), waiting.displays.get_mut(&id)) else {
                        continue;
                    };
                    let until = calm.stirred + QUIET_WHEN_READY;
                    if now < until {
                        next = Some(next.map_or(until, |next| next.min(until)));
                    } else if std::mem::take(&mut calm.changed) {
                        still.push((screen.frame.clone(), picture.clone()));
                    }
                }
            }
            let something_came = move || still.iter().any(|(a, b)| has_come(a, b, &ours[&a.display]));
            if spawn_blocking(something_came).await.unwrap_or(false) {
                return;
            }
            match next {
                Some(next) => drop(timeout_at(next, news).await),
                None => news.await,
            }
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

    /// Where that is by now which the model has seen at this place. Without a picture of now, see
    /// [`Perception::is_current`], there is nothing to say.
    pub fn whereabouts(&self, seen: &Screen, at: Point) -> Whereabouts {
        let state = self.inner.state.lock().unwrap();
        let now = state.seen.get(&seen.display.id).cloned();
        drop(state);
        now.map_or(Whereabouts::Same, |now| whereabouts(&seen.frame, &now, &seen.display, at))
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

/// Whether enough of it is new, not counting our own windows and the menu bar. An empty area is nothing: many pages
/// are blank before they are there.
fn has_come(before: &Frame, now: &Frame, ours: &BTreeSet<usize>) -> bool {
    changed_tiles(before, now).is_none_or(|tiles| {
        let counts = |tile: &&usize| !ours.contains(tile) && !is_in_menu_bar(now, **tile) && !is_empty(now, **tile);
        let all = (now.width as usize).div_ceil(TILE) * (now.height as usize).div_ceil(TILE);
        tiles.iter().filter(counts).count() * SOMETHING > all
    })
}

/// Whether a tile has only one colour.
fn is_empty(frame: &Frame, tile: usize) -> bool {
    let columns = (frame.width as usize).div_ceil(TILE);
    let (left, top) = (tile % columns * TILE, tile / columns * TILE);
    let (right, bottom) = ((left + TILE).min(frame.width as usize), (top + TILE).min(frame.height as usize));
    let row = |y: usize| frame.data[y * frame.stride as usize..][left * 4..right * 4].as_chunks::<4>().0;
    let first = &row(top)[0][..3];
    (top..bottom).step_by(2).all(|y| row(y).iter().all(|pixel| &pixel[..3] == first))
}

/// The tiles of a picture that these windows of ours touch, with what moves above them.
fn tiles_below(screen: &Screen, windows: &[Rect]) -> BTreeSet<usize> {
    let (area, frame) = (screen.display.bounds, &screen.frame);
    let (columns, rows) = ((frame.width as usize).div_ceil(TILE), (frame.height as usize).div_ceil(TILE));
    let range = |from: f64, to: f64, start: f64, length: f64, pixels: u32, tiles: usize| {
        let tile = |at: f64| (at - start) / length * f64::from(pixels) / TILE as f64;
        (tile(from).max(0.0) as usize)..(tile(to).ceil().max(0.0) as usize).min(tiles)
    };
    let tiles = windows.iter().flat_map(|w| {
        let across = range(w.x, w.x + w.w, area.x, area.w, frame.width, columns);
        let down = range(w.y - ABOVE_OUR_BAR, w.y + w.h, area.y, area.h, frame.height, rows);
        down.flat_map(move |y| across.clone().map(move |x| y * columns + x))
    });
    tiles.collect()
}

/// Whether a person would say that something happened between the two.
pub(crate) fn differs(before: &[Screen], after: &[Screen]) -> bool {
    before.len() != after.len()
        || before.iter().zip(after).any(|(a, b)| changed_tiles(&a.frame, &b.frame).is_none_or(|tiles| tiles.len() > 2))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Whereabouts {
    Same,
    /// It is a little further, for example because a line came in above it.
    Moved(Point),
    Gone,
}

/// Where that is by now which was at this place in the older picture. Asked before a click: a list
/// may have been sorted anew, or a window may have come up. Compares shapes, not colours, so a row
/// that is now selected or a button that became active is still the same.
pub(crate) fn whereabouts(before: &Frame, now: &Frame, display: &DisplayInfo, at: Point) -> Whereabouts {
    /// A line of text around the point, in points of the desktop.
    const HALF: (f64, f64) = (60.0, 11.0);
    /// How far it is looked for. Pages move up and down, hardly ever sideways.
    const REACH: (f64, f64) = (6.0, 60.0);
    /// What is alike enough at the same place, and what has to be found at another one.
    const ALIKE: f64 = 0.8;
    const FOUND: f64 = 0.9;
    /// So much better than anywhere else, or it might be another row with nearly the same name.
    const CLEARLY: f64 = 0.1;
    if (before.width, before.height, before.format) != (now.width, now.height, now.format) {
        return Whereabouts::Gone;
    }
    if Arc::ptr_eq(&before.data, &now.data) {
        return Whereabouts::Same;
    }
    let area = display.bounds;
    let scale = (f64::from(before.width) / area.w, f64::from(before.height) / area.h);
    let range = |at: f64, half: f64, start: f64, scale: f64, pixels: u32| {
        let edge = |v: f64| ((v - start) * scale).round().clamp(0.0, f64::from(pixels)) as usize;
        edge(at - half)..edge(at + half)
    };
    let columns = range(at.x, HALF.0, area.x, scale.0, before.width);
    let rows = range(at.y, HALF.1, area.y, scale.1, before.height);
    let around_x = range(at.x, HALF.0 + REACH.0, area.x, scale.0, before.width);
    let around_y = range(at.y, HALF.1 + REACH.1, area.y, scale.1, before.height);
    let home = (columns.start - around_x.start, rows.start - around_y.start);
    let old = Part::of(before, columns, rows);
    let new = Part::of(now, around_x, around_y);

    let here = old.compare(&new, home, 1);
    // A caret or the pointer is no other thing.
    if here.visible <= 0.03 {
        return Whereabouts::Same;
    }
    match (here.old_shapes, here.new_shapes) {
        // Only the colour of an empty area.
        (false, false) => return Whereabouts::Same,
        // Something came up where nothing was, and nothing cannot be looked for.
        (false, true) => return Whereabouts::Gone,
        _ => {}
    }

    // Every pixel is a place where it may be, but on a fine display not every one has to be compared.
    let step = (scale.1.round() as usize).max(1);
    let (last_x, last_y) = (new.width - old.width, new.height() - old.height());
    let found: Vec<_> = (0..=last_y)
        .flat_map(|y| (0..=last_x).map(move |x| (x, y)))
        .map(|place| (old.compare(&new, place, step).likeness, place))
        .collect();
    let best_of = |a: (f64, (usize, usize)), b: (f64, (usize, usize))| if b.0 > a.0 { b } else { a };
    let (best, place) = found.iter().copied().fold((0.0, home), best_of);
    if here.likeness >= ALIKE && best < here.likeness + CLEARLY {
        return Whereabouts::Same;
    }
    // Next to where it lies it is nearly as good a match.
    let is_beside = |other: (usize, usize)| {
        other.0.abs_diff(place.0) as f64 <= HALF.1 * scale.0
            && other.1.abs_diff(place.1) as f64 <= HALF.1 / 2.0 * scale.1
    };
    let next = found.iter().filter(|(_, other)| !is_beside(*other)).fold(0.0, |most, (like, _)| f64::max(most, *like));
    if best < FOUND || best < next + CLEARLY {
        return Whereabouts::Gone;
    }
    // With pixels left out, the ones beside it may have won. Now all of them count.
    let near = |at: usize, last: usize| at.saturating_sub(step)..=(at + step).min(last);
    let (_, exact) = near(place.1, last_y)
        .flat_map(|y| near(place.0, last_x).map(move |x| (x, y)))
        .map(|place| (old.compare(&new, place, 1).likeness, place))
        .fold((0.0, place), best_of);
    let moved = |to: usize, from: usize, scale: f64| (to as f64 - from as f64) / scale;
    Whereabouts::Moved(Point::new(at.x + moved(exact.0, home.0, scale.0), at.y + moved(exact.1, home.1, scale.1)))
}

/// How light the pixels of a part of a picture are.
struct Part {
    light: Vec<f32>,
    width: usize,
}

struct Comparison {
    /// The share of the pixels that a person would see differ.
    visible: f64,
    old_shapes: bool,
    new_shapes: bool,
    /// 1 for the same shapes, also if light and dark have changed places. 0 without any.
    likeness: f64,
}

impl Part {
    fn of(frame: &Frame, columns: Range<usize>, rows: Range<usize>) -> Self {
        let width = columns.len();
        let row = |y: usize| &frame.data[y * frame.stride as usize..][columns.start * 4..columns.end * 4];
        // Red and blue weigh the same here, whatever their order.
        let light = |p: &[u8; 4]| (f32::from(p[0]) + 2.0 * f32::from(p[1]) + f32::from(p[2])) / 4.0;
        Self { light: rows.flat_map(|y| row(y).as_chunks::<4>().0).map(light).collect(), width }
    }

    fn height(&self) -> usize {
        self.light.len().checked_div(self.width).unwrap_or(0)
    }

    /// Compares it with as large a part of `new` that begins at this place, by every `step`th pixel.
    fn compare(&self, new: &Self, (x, y): (usize, usize), step: usize) -> Comparison {
        /// Out of 255. Less is a shadow or a rounding.
        const VISIBLE: f32 = 32.0;
        let (mut count, mut visible) = (0.0, 0.0);
        let (mut a_sum, mut b_sum, mut aa, mut bb, mut ab) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
        for (n, old) in self.light.chunks(self.width.max(1)).enumerate().step_by(step) {
            let other = &new.light[(y + n) * new.width + x..][..self.width];
            // Added up row by row, which loses nothing worth mentioning in this size.
            let mut row = [0.0_f32; 6];
            for (a, b) in old.iter().step_by(step).zip(other.iter().step_by(step)) {
                row[0] += a;
                row[1] += b;
                row[2] += a * a;
                row[3] += b * b;
                row[4] += a * b;
                row[5] += if (a - b).abs() > VISIBLE { 1.0 } else { 0.0 };
            }
            count += self.width.div_ceil(step) as f64;
            (a_sum, b_sum) = (a_sum + f64::from(row[0]), b_sum + f64::from(row[1]));
            (aa, bb, ab) = (aa + f64::from(row[2]), bb + f64::from(row[3]), ab + f64::from(row[4]));
            visible += f64::from(row[5]);
        }
        let count = f64::max(count, 1.0);
        let spread = |sum: f64, squares: f64| (squares / count - (sum / count).powi(2)).max(0.0).sqrt();
        let (a, b) = (spread(a_sum, aa), spread(b_sum, bb));
        let (old_shapes, new_shapes) = (a > 4.0, b > 4.0);
        let together = ab / count - a_sum / count * b_sum / count;
        let likeness = if old_shapes && new_shapes { (together / (a * b)).abs() } else { 0.0 };
        Comparison { visible: visible / count, old_shapes, new_shapes, likeness }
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
        let same = |a: &Frame, b: &Frame| whereabouts(a, b, &display, at) == Whereabouts::Same;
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
        let corner = whereabouts(&file, &row(2, 250, 30), &display, Point::new(-200.0, 0.0));
        assert_eq!(corner, Whereabouts::Same, "a corner of the screen");
    }

    #[test]
    fn what_has_moved_a_little_is_found_again() {
        for scale in [1, 2] {
            let bounds = Rect::new(100.0, -50.0, 300.0, 200.0);
            let display = DisplayInfo { id: 1, name: String::new(), bounds, scale: scale.into(), primary: true };
            // A list of files, 24 points each, with strokes of 2 points that differ from name to name.
            // The click is between two pixels, where leaving some out may find the wrong one.
            let list = |names: [u32; 8], dx: i64, dy: i64, selected: usize| {
                frame(300 * scale, 200 * scale, 0, move |x, y| {
                    let (x, y) = (i64::from(x / scale) - dx, i64::from(y / scale) - dy);
                    let (row, name) = match usize::try_from(y.div_euclid(24)) {
                        Ok(row) if row < 8 => (row, names[row]),
                        _ => return [250; 3],
                    };
                    let (column, line) = ((x / 2) as u32, (y.rem_euclid(24) / 2) as u32);
                    let ink = (20..200).contains(&x) && (3..9).contains(&line) && {
                        let mixed = (column / 3 * 7919 + name * 104_729 + line * 31).wrapping_mul(2_654_435_761);
                        mixed >> 29 < 3
                    };
                    [if ink == (row == selected) { 250 } else { 40 }; 3]
                })
            };
            let names = [1, 2, 3, 4, 5, 6, 7, 8];
            let (seen, at) = (list(names, 0, 0, 9), Point::new(200.5, 34.5));
            let now = |now: &Frame| whereabouts(&seen, now, &display, at);
            assert_eq!(now(&list(names, 0, 0, 9)), Whereabouts::Same);
            assert_eq!(now(&list(names, 0, 0, 3)), Whereabouts::Same, "it is selected");
            for (dx, dy, selected) in [(0, 1, 9), (-3, 5, 3), (0, -40, 9), (2, 0, 9), (0, -3, 3), (0, 24, 9)] {
                let moved = Whereabouts::Moved(Point::new(at.x + dx as f64, at.y + dy as f64));
                assert_eq!(now(&list(names, dx, dy, selected)), moved, "by {dx}, {dy}");
                // The rest is the same on every display, and slow in a build for tests.
                if scale > 1 && dy > 1 {
                    break;
                }
            }
            if scale > 1 {
                continue;
            }
            let moved = |dy: f64| Whereabouts::Moved(Point::new(at.x, at.y + dy));
            assert_eq!(now(&list([1, 2, 4, 3, 5, 6, 7, 8], 0, 0, 9)), moved(-24.0), "sorted anew");
            assert_eq!(now(&list([1, 2, 3, 5, 6, 7, 8, 9], 0, 0, 9)), Whereabouts::Gone, "it was deleted");
            assert_eq!(now(&list([4, 1, 2, 3, 5, 4, 6, 7], 0, 0, 9)), moved(48.0), "the other one is too far away");
            assert_eq!(now(&list([1, 2, 4, 5, 4, 6, 7, 8], 0, 0, 9)), Whereabouts::Gone, "either of two");
            assert_eq!(now(&frame(300 * scale, 200 * scale, 0, |_, _| [250; 3])), Whereabouts::Gone);
        }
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
    fn something_has_come_if_a_good_part_of_the_screen_is_new() {
        // 40 by 25 tiles. The old page is written all over.
        let written = |x: u32, y: u32, word: u32| [if (x / 7 * word + y / 5).is_multiple_of(3) { 20 } else { 240 }; 3];
        let old = frame(1280, 800, 0, |x, y| written(x, y, 1));
        let new = |area: Rect, blank: bool| {
            frame(1280, 800, 0, move |x, y| match (area.contains(Point::new(x.into(), y.into())), blank) {
                (true, _) => written(x, y, 2),
                (false, true) => [255; 3],
                (false, false) => written(x, y, 1),
            })
        };
        let none = BTreeSet::new();
        let came = |area, blank| has_come(&old, &new(area, blank), &none);
        let address = Rect::new(64.0, 40.0, 600.0, 24.0);
        assert!(!came(address, false) && !came(address, true), "the page is still to come");
        assert!(!came(Rect::new(0.0, 0.0, 1280.0, 32.0), false), "the menu bar");
        let dialog = Rect::new(400.0, 300.0, 500.0, 300.0);
        assert!(came(dialog, false) && came(Rect::new(0.0, 64.0, 1280.0, 736.0), true));

        // Where our bar is, with what moves above it, nothing counts.
        let bounds = Rect::new(0.0, 0.0, 640.0, 400.0);
        let display = DisplayInfo { id: 1, name: String::new(), bounds, scale: 2.0, primary: true };
        let image = EncodedImage { mime: "image/jpeg", width: 1, height: 1, data: Arc::from([]) };
        let screen = Screen { display, image, frame: old.clone() };
        let ours = tiles_below(&screen, &[Rect::new(200.0, 180.0, 250.0, 120.0)]);
        assert!(!has_come(&old, &new(dialog, false), &ours), "{ours:?}");
        assert!(ours.contains(&(7 * 40 + 13)) && !ours.contains(&(5 * 40 + 13)) && !ours.contains(&(19 * 40 + 13)));
        assert!(tiles_below(&screen, &[Rect::new(-900.0, -50.0, 100.0, 40.0)]).is_empty(), "on another display");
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

    /// What moves above the bar holds no wait, and stays known, or it would pass for news after it.
    #[test]
    fn a_wait_forgets_nothing_about_our_own_windows() {
        let (mut state, begun) = (State::new(), Instant::now());
        let picture = || frame(320, 1000, 0, |_, _| [0; 3]);
        let mut ms = 5000;
        let mut animate = |state: &mut State| {
            for _ in 0..60 {
                ms += 33;
                state.add(picture(), Some(vec![42, 43]), begun + Duration::from_millis(ms));
            }
            state.changes.len()
        };
        let before = animate(&mut state);
        let ours = BTreeMap::from([(1, BTreeSet::from([42, 43]))]);
        state.waiting = Some(Waiting { ours, displays: BTreeMap::from([(1, Calm::since(begun))]) });
        assert_eq!(animate(&mut state), before);
        assert_eq!(state.waiting.take().unwrap().displays[&1].stirred, begun);
        assert_eq!(animate(&mut state), before);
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
        let bounds = Rect::new(0.0, 0.0, 2560.0, 1440.0);
        let display = DisplayInfo { id: 1, name: String::new(), bounds, scale: 2.0, primary: true };
        let other = frame(5120, 2880, 0, |x, y| paint(x + 77, y * 3));
        time("look for what is gone", &|| {
            assert_eq!(whereabouts(&a, &other, &display, Point::new(900.0, 700.0)), Whereabouts::Gone);
        });
    }
}
