//! Turns one validated action into single input events and sends each through the gate.

use std::{
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};

use freesky_api::{
    Action, DisplayInfo, Event, MouseButton, Point, Rect,
    config::ActionSpeed,
    platform::{InputEvent, KEY_NAMES, Platform, PlatformError},
    protocol::ActionOutcome,
};
use tokio::time::{Instant, sleep, sleep_until, timeout};
use unicode_segmentation::UnicodeSegmentation;

use crate::{
    Events,
    gate::{Gate, Ticket},
};

const MAX_TEXT: usize = 10_000;
const MAX_SCROLL: f64 = 50.0;
const MAX_WAIT_MS: u32 = 30_000;
/// A desktop that takes longer than this to accept one event is not responding.
const INPUT_LIMIT: Duration = Duration::from_secs(2);
const OPEN_LIMIT: Duration = Duration::from_secs(15);
const STEP: Duration = Duration::from_millis(8);
/// How often a wait looks whether it has been stopped.
const SLICE: Duration = Duration::from_millis(20);

pub(crate) struct Executor {
    platform: Arc<dyn Platform>,
    gate: Arc<Gate>,
    events: Events,
    own_windows: RwLock<Vec<Rect>>,
    /// Held for one whole action, so that a release can never land inside the next one.
    hands: tokio::sync::Mutex<Hands>,
    /// What was typed since the last Enter, so a command split over several calls is judged whole.
    /// It belongs to the application it was typed into.
    line: Mutex<(Option<String>, String)>,
}

#[derive(Default)]
struct Hands {
    pointer: Option<Point>,
}

enum Halt {
    GateClosed,
    Refused(String),
    Failed(PlatformError),
}

/// Rejects what no desktop could sensibly do. The text goes back to the model.
pub(crate) fn validate(action: &Action, displays: &[DisplayInfo]) -> Result<(), String> {
    let on_screen = |p: Point| {
        if p.x.is_finite() && p.y.is_finite() && displays.iter().any(|d| d.bounds.contains(p)) {
            Ok(())
        } else {
            Err("That position is not on any display.".to_string())
        }
    };
    match action {
        Action::Move { to } => on_screen(*to),
        Action::Click { at, count, modifiers, .. } => {
            on_screen(*at)?;
            if !(1..=3).contains(count) {
                return Err("The click count must be 1, 2 or 3.".into());
            }
            modifiers.iter().try_for_each(|key| known_key(key))
        }
        Action::Drag { from, to } | Action::Arrow { from, to, .. } => on_screen(*from).and(on_screen(*to)),
        Action::Scroll { at, dx, dy } => {
            on_screen(*at)?;
            if !(dx.is_finite() && dy.is_finite()) || dx.abs().max(dy.abs()) > MAX_SCROLL || (*dx == 0.0 && *dy == 0.0)
            {
                return Err(format!("The scroll amount must be between 1 and {MAX_SCROLL} notches."));
            }
            Ok(())
        }
        Action::Type { text } => {
            if text.is_empty() {
                return Err("There is no text to type.".into());
            }
            if text.graphemes(true).nth(MAX_TEXT).is_some() {
                return Err(format!("The text is longer than {MAX_TEXT} characters. Type it in parts."));
            }
            if text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')) {
                return Err("The text contains control characters. Use press_keys for keys.".into());
            }
            Ok(())
        }
        Action::Keypress { keys } => {
            if keys.is_empty() || keys.len() > 6 {
                return Err("Press between 1 and 6 keys together.".into());
            }
            keys.iter().try_for_each(|key| known_key(key))
        }
        Action::Wait { ms } if *ms > MAX_WAIT_MS => Err(format!("Wait at most {MAX_WAIT_MS} ms at a time.")),
        Action::OpenApp { name } if name.trim().is_empty() || name.len() > 200 || name.contains(char::is_control) => {
            Err("That is not an application name.".into())
        }
        Action::Highlight { bounds, .. } => {
            if !(bounds.w.is_finite() && bounds.h.is_finite() && bounds.w > 0.0 && bounds.h > 0.0) {
                return Err("The highlight has no size.".into());
            }
            on_screen(bounds.center())
        }
        Action::Annotate { at, .. } => on_screen(*at),
        Action::Wait { .. } | Action::OpenApp { .. } | Action::ClearOverlays => Ok(()),
    }
}

fn known_key(key: &str) -> Result<(), String> {
    let mut chars = key.chars();
    let single = matches!((chars.next(), chars.next()), (Some(c), None) if !c.is_control() && !c.is_whitespace());
    if single || KEY_NAMES.contains(&key) {
        return Ok(());
    }
    Err(format!("There is no key called {key:?}. Use one character or one of: {}.", KEY_NAMES.join(", ")))
}

impl Executor {
    pub fn new(platform: Arc<dyn Platform>, gate: Arc<Gate>, events: Events) -> Self {
        Self {
            platform,
            gate,
            events,
            own_windows: RwLock::default(),
            hands: tokio::sync::Mutex::default(),
            line: Mutex::default(),
        }
    }

    pub fn set_own_windows(&self, rects: Vec<Rect>) {
        *self.own_windows.write().unwrap() = rects;
    }

    pub fn in_own_window(&self, at: Point) -> bool {
        self.own_windows.read().unwrap().iter().any(|r| r.contains(at))
    }

    /// Whether this is the outline of one of our windows, not merely something behind it.
    pub fn is_own_window(&self, bounds: Rect) -> bool {
        let near = |a: f64, b: f64| (a - b).abs() <= 4.0;
        let same = |r: &Rect| near(r.x, bounds.x) && near(r.y, bounds.y) && near(r.w, bounds.w) && near(r.h, bounds.h);
        self.own_windows.read().unwrap().iter().any(same)
    }

    /// Starts afresh if another application has the keyboard now.
    pub fn typed_line(&self, app_id: Option<&str>) -> String {
        let mut line = self.line.lock().unwrap();
        if line.0.as_deref() != app_id {
            *line = (app_id.map(String::from), String::new());
        }
        line.1.clone()
    }

    pub fn forget_typed(&self) {
        *self.line.lock().unwrap() = Default::default();
    }

    /// Lets go of everything, after any event still being delivered.
    pub fn release(self: &Arc<Self>) {
        let this = self.clone();
        tokio::spawn(async move {
            let _hands = this.hands.lock().await;
            this.platform.release_all().await;
        });
    }

    /// Runs in its own task: a caller that goes away must not leave a button held down.
    pub async fn perform(
        self: &Arc<Self>,
        ticket: Ticket,
        action: Action,
        speed: ActionSpeed,
        pointer: Option<Point>,
    ) -> ActionOutcome {
        let this = self.clone();
        let work = tokio::spawn(async move {
            let mut hands = this.hands.lock().await;
            hands.pointer = pointer.or(hands.pointer);
            this.remember_typed(&action);
            let result = this.act(&mut hands, ticket, &action, speed).await;
            if result.is_err() && action.is_input() {
                this.platform.release_all().await;
            }
            result
        });
        match work.await {
            Ok(Ok(())) => ActionOutcome::Done,
            Ok(Err(Halt::GateClosed)) => ActionOutcome::Cancelled,
            Ok(Err(Halt::Refused(message))) => ActionOutcome::Refused { message },
            Ok(Err(Halt::Failed(error))) => ActionOutcome::Failed { message: error.to_string() },
            Err(_) => {
                self.release();
                ActionOutcome::Failed { message: "The desktop connection crashed.".into() }
            }
        }
    }

    async fn act(&self, hands: &mut Hands, ticket: Ticket, action: &Action, speed: ActionSpeed) -> Result<(), Halt> {
        match action {
            Action::Move { to } => self.glide(hands, ticket, *to, speed).await,
            Action::Click { at, button, count, modifiers } => {
                self.glide(hands, ticket, *at, speed).await?;
                for key in modifiers {
                    self.key(ticket, key, true).await?;
                }
                for click_count in 1..=*count {
                    self.button(ticket, *button, true, *at, click_count).await?;
                    self.pause(ticket, hold(speed)).await?;
                    self.button(ticket, *button, false, *at, click_count).await?;
                    if click_count < *count {
                        self.pause(ticket, hold(speed)).await?;
                    }
                }
                for key in modifiers.iter().rev() {
                    self.key(ticket, key, false).await?;
                }
                Ok(())
            }
            Action::Drag { from, to } => {
                self.glide(hands, ticket, *from, speed).await?;
                self.button(ticket, MouseButton::Left, true, *from, 1).await?;
                self.pause(ticket, hold(speed)).await?;
                // Applications recognise a drag by its motion, so even the fast one has some.
                let time = glide_time(*from, *to, speed).max(STEP * 6);
                self.path(hands, ticket, *from, *to, time).await?;
                self.pause(ticket, hold(speed)).await?;
                self.button(ticket, MouseButton::Left, false, *to, 1).await
            }
            Action::Scroll { at, dx, dy } => {
                self.glide(hands, ticket, *at, speed).await?;
                // Whole notches, one at a time: a stop takes effect in the middle of a long scroll.
                let notches = dx.abs().max(dy.abs()).ceil().max(1.0);
                for _ in 0..notches as u32 {
                    self.not_in_own_window(*at)?;
                    self.send(ticket, InputEvent::Scroll { dx: dx / notches, dy: dy / notches }).await?;
                    self.pause(ticket, hold(speed) / 2).await?;
                }
                Ok(())
            }
            Action::Type { text } => {
                for grapheme in text.graphemes(true) {
                    match grapheme {
                        "\n" | "\r\n" | "\r" => self.tap(ticket, "enter").await?,
                        "\t" => self.tap(ticket, "tab").await?,
                        _ => self.send(ticket, InputEvent::Text { grapheme: grapheme.into() }).await?,
                    }
                    self.pause(ticket, typing_pause(speed)).await?;
                }
                Ok(())
            }
            Action::Keypress { keys } => {
                for key in keys {
                    self.key(ticket, key, true).await?;
                }
                self.pause(ticket, hold(speed)).await?;
                for key in keys.iter().rev() {
                    self.key(ticket, key, false).await?;
                }
                Ok(())
            }
            Action::OpenApp { name } => self.through_gate(ticket, OPEN_LIMIT, || self.platform.open_app(name)).await,
            Action::Wait { ms } => self.pause(ticket, Duration::from_millis((*ms).into())).await,
            Action::Highlight { .. } | Action::Arrow { .. } | Action::Annotate { .. } | Action::ClearOverlays => Ok(()),
        }
    }

    async fn glide(&self, hands: &mut Hands, ticket: Ticket, to: Point, speed: ActionSpeed) -> Result<(), Halt> {
        let from = hands.pointer.unwrap_or(to);
        self.path(hands, ticket, from, to, glide_time(from, to, speed)).await
    }

    async fn path(
        &self,
        hands: &mut Hands,
        ticket: Ticket,
        from: Point,
        to: Point,
        time: Duration,
    ) -> Result<(), Halt> {
        let begun = Instant::now();
        let steps = (time.as_millis() / STEP.as_millis()).max(1) as u32;
        for step in 1..=steps {
            let at = if step == steps { to } else { eased(from, to, f64::from(step) / f64::from(steps)) };
            self.send(ticket, InputEvent::PointerMove { to: at }).await?;
            hands.pointer = Some(at);
            self.events.emit(Event::AgentCursor { at });
            if step < steps {
                sleep_until(begun + STEP * step).await;
            }
        }
        Ok(())
    }

    async fn button(
        &self,
        ticket: Ticket,
        button: MouseButton,
        down: bool,
        at: Point,
        click_count: u8,
    ) -> Result<(), Halt> {
        if down {
            self.not_in_own_window(at)?;
        }
        self.send(ticket, InputEvent::Button { button, down, at, click_count }).await
    }

    async fn key(&self, ticket: Ticket, key: &str, down: bool) -> Result<(), Halt> {
        self.send(ticket, InputEvent::Key { key: key.into(), down }).await
    }

    async fn tap(&self, ticket: Ticket, key: &str) -> Result<(), Halt> {
        self.key(ticket, key, true).await?;
        self.key(ticket, key, false).await
    }

    /// The windows may have moved since the action was checked.
    fn not_in_own_window(&self, at: Point) -> Result<(), Halt> {
        if self.in_own_window(at) { Err(Halt::Refused(OWN_WINDOW.into())) } else { Ok(()) }
    }

    async fn send(&self, ticket: Ticket, event: InputEvent) -> Result<(), Halt> {
        self.through_gate(ticket, INPUT_LIMIT, || self.platform.input(event)).await
    }

    async fn through_gate<'a>(
        &self,
        ticket: Ticket,
        limit: Duration,
        call: impl FnOnce() -> futures_util::future::BoxFuture<'a, Result<(), PlatformError>>,
    ) -> Result<(), Halt> {
        match timeout(limit, self.gate.pass(ticket, call)).await {
            Ok(Some(Ok(()))) => Ok(()),
            Ok(Some(Err(error))) => Err(Halt::Failed(error)),
            Ok(None) => Err(Halt::GateClosed),
            Err(_) => {
                Err(Halt::Failed(PlatformError::Failed { message: "The desktop did not respond in time.".into() }))
            }
        }
    }

    async fn pause(&self, ticket: Ticket, time: Duration) -> Result<(), Halt> {
        // A platform that answers at once would otherwise keep this thread to itself.
        tokio::task::yield_now().await;
        let end = Instant::now() + time;
        while Instant::now() < end {
            if !self.gate.admits(ticket) {
                return Err(Halt::GateClosed);
            }
            sleep(SLICE.min(end - Instant::now())).await;
        }
        Ok(())
    }

    fn remember_typed(&self, action: &Action) {
        let line = &mut self.line.lock().unwrap().1;
        match action {
            Action::Type { text } => {
                line.push_str(text);
                if let Some(end) = line.rfind(['\n', '\r']) {
                    line.drain(..=end);
                }
            }
            Action::Keypress { keys } => match keys.as_slice() {
                [key] if key.chars().count() == 1 => line.push_str(key),
                [key] if key == "space" => line.push(' '),
                [key] if key == "backspace" => {
                    line.pop();
                }
                // Moving within the line does not change what it says.
                [key] if ["left", "right", "home", "end", "shift"].contains(&key.as_str()) => {}
                _ => line.clear(),
            },
            Action::OpenApp { .. } => line.clear(),
            _ => {}
        }
    }
}

pub(crate) const OWN_WINDOW: &str = "That is one of FreeSky's own windows. Only the user may use them.";

fn eased(from: Point, to: Point, t: f64) -> Point {
    let t = t * t * (3.0 - 2.0 * t);
    Point::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t)
}

fn glide_time(from: Point, to: Point, speed: ActionSpeed) -> Duration {
    let distance = from.distance(to);
    if distance < 1.0 {
        return Duration::ZERO;
    }
    let ms = match speed {
        ActionSpeed::Deliberate => (250.0 + distance * 0.4).min(800.0),
        ActionSpeed::Balanced => (60.0 + distance * 0.1).min(180.0),
        ActionSpeed::Fast => 0.0,
    };
    Duration::from_millis(ms as u64)
}

fn hold(speed: ActionSpeed) -> Duration {
    Duration::from_millis(match speed {
        ActionSpeed::Deliberate => 50,
        ActionSpeed::Balanced => 16,
        ActionSpeed::Fast => 1,
    })
}

fn typing_pause(speed: ActionSpeed) -> Duration {
    Duration::from_millis(match speed {
        ActionSpeed::Deliberate => 30,
        ActionSpeed::Balanced => 4,
        ActionSpeed::Fast => 0,
    })
}
