//! Telling the user's hands from ours.
//!
//! Three kinds of evidence, depending on the desktop:
//! - input devices, when `/dev/input` is readable. FreeSky injects through the
//!   compositor and never creates a kernel device, so whatever arrives there is human;
//! - the pointer being somewhere we did not put it;
//! - the compositor saying "someone is active" while we were doing nothing.

use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};

use freesky_api::{Point, platform::HumanActivity};
use tokio::sync::broadcast;

use crate::keys::KEY_ESC;

/// How far a reported pointer may be from where we put it. Scaling rounds positions.
const TOLERANCE: f64 = 2.5;
/// Positions arrive late, so older targets of ours stay acceptable this long.
const MEMORY: Duration = Duration::from_secs(3);
/// One stray signal is not a person: some programs simulate activity to keep the
/// screen on. Two within this time are.
const CONFIRM: Duration = Duration::from_millis(500);
/// Portals accept an event before the compositor has acted on it.
const SETTLE: Duration = Duration::from_millis(250);
/// Enough to keep "the user is still busy" current without flooding the core.
const REPEAT: Duration = Duration::from_millis(100);

/// Compares reported pointer positions with the ones we asked for.
#[derive(Default)]
pub struct CursorJudge {
    ours: VecDeque<(Point, Instant)>,
    last: Option<Point>,
}

impl CursorJudge {
    /// Call before the move is sent, so that a fast report cannot overtake it.
    pub fn moved(&mut self, to: Point, now: Instant) {
        // The newest is kept whatever its age: it is where the pointer should be.
        while self.ours.len() > 1 && now.duration_since(self.ours[0].1) > MEMORY {
            self.ours.pop_front();
        }
        self.ours.push_back((to, now));
    }

    /// Whether this report means that somebody else moved the pointer.
    pub fn seen(&mut self, at: Point, now: Instant) -> bool {
        let before = self.last.replace(at);
        let newest = self.ours.len().saturating_sub(1);
        let ours = self.ours.iter().enumerate().any(|(index, (to, when))| {
            to.distance(at) <= TOLERANCE && (index == newest || now.duration_since(*when) <= MEMORY)
        });
        // The first report only says where the pointer already was.
        before.is_some_and(|before| before.distance(at) > 0.5) && !ours
    }

    /// The displays changed, so the pointer may have been put somewhere else.
    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

/// Decides from bare "someone is active" signals.
#[derive(Default)]
pub struct IdleJudge {
    ours_until: Option<Instant>,
    /// We did something, and no sign of it has been seen yet.
    owed: bool,
    first: Option<Instant>,
}

impl IdleJudge {
    pub fn injected(&mut self, now: Instant) {
        self.ours_until = Some(now + SETTLE);
        self.owed = true;
    }

    pub fn active(&mut self, now: Instant) -> bool {
        // However late it comes on a busy machine, the first sign is still ours, and so
        // is what comes right after it.
        if std::mem::take(&mut self.owed) {
            self.ours_until = self.ours_until.max(Some(now + SETTLE));
        }
        if self.ours_until.is_some_and(|until| now <= until) {
            self.first = None;
            return false;
        }
        match self.first {
            Some(first) if first < now && now.duration_since(first) <= CONFIRM => {
                self.first = Some(now);
                true
            }
            _ => {
                self.first = Some(now);
                false
            }
        }
    }
}

/// Decides from raw device events.
#[derive(Default)]
pub struct DeviceJudge {
    travelled: f64,
    moving_since: Option<Instant>,
    escape: Option<Instant>,
}

impl DeviceJudge {
    /// A mouse on a desk that shakes reports a count or two. That is not a person.
    pub fn motion(&mut self, delta: f64, now: Instant) -> Option<HumanActivity> {
        if self.moving_since.is_none_or(|since| now.duration_since(since) > Duration::from_millis(250)) {
            (self.moving_since, self.travelled) = (Some(now), 0.0);
        }
        self.travelled += delta.abs();
        (self.travelled >= 6.0).then_some(HumanActivity::Pointer)
    }

    pub fn key_down(&mut self, code: u32, now: Instant) -> HumanActivity {
        if code != KEY_ESC {
            self.escape = None;
            return HumanActivity::Keyboard;
        }
        match self.escape.replace(now) {
            Some(before) if now.duration_since(before) <= Duration::from_secs(1) => {
                self.escape = None;
                HumanActivity::EmergencyStop
            }
            _ => HumanActivity::Keyboard,
        }
    }
}

struct Judges {
    cursor: CursorJudge,
    idle: IdleJudge,
    told: Option<(HumanActivity, Instant)>,
}

/// Shared by everything that injects input and everything that watches.
pub struct Takeover {
    judges: Mutex<Judges>,
    sender: broadcast::Sender<HumanActivity>,
}

impl Default for Takeover {
    fn default() -> Self {
        let judges = Judges { cursor: CursorJudge::default(), idle: IdleJudge::default(), told: None };
        Self { judges: Mutex::new(judges), sender: broadcast::channel(64).0 }
    }
}

impl Takeover {
    pub fn subscribe(&self) -> broadcast::Receiver<HumanActivity> {
        self.sender.subscribe()
    }

    /// We are about to move the pointer to `to`.
    pub fn moving(&self, to: Point) {
        self.judges.lock().unwrap().cursor.moved(to, Instant::now());
    }

    /// We have just injected something, or are about to.
    pub fn injected(&self) {
        self.judges.lock().unwrap().idle.injected(Instant::now());
    }

    pub fn cursor_seen(&self, at: Point) {
        let human = self.judges.lock().unwrap().cursor.seen(at, Instant::now());
        if human {
            self.report(HumanActivity::Pointer);
        }
    }

    /// The compositor saw input at `when`. It does not say of which kind.
    pub fn activity_seen(&self, when: Instant) {
        let human = self.judges.lock().unwrap().idle.active(when);
        if human {
            self.report(HumanActivity::Pointer);
        }
    }

    pub fn displays_changed(&self) {
        self.judges.lock().unwrap().cursor.forget();
    }

    pub fn report(&self, activity: HumanActivity) {
        let now = Instant::now();
        let mut judges = self.judges.lock().unwrap();
        let repeated = activity != HumanActivity::EmergencyStop
            && judges.told.is_some_and(|(told, when)| told == activity && now.duration_since(when) < REPEAT);
        if !repeated {
            judges.told = Some((activity, now));
            // Nobody listening is fine.
            let _ = self.sender.send(activity);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn our_own_moves_are_never_reported_however_late_they_arrive() {
        let (mut judge, start) = (CursorJudge::default(), Instant::now());
        assert!(!judge.seen(Point::new(500.0, 500.0), start), "where the pointer was before we started");
        let path: Vec<_> = (0..40).map(|n| Point::new(f64::from(n) * 30.0, 100.4)).collect();
        for (n, &to) in (0..).zip(&path) {
            judge.moved(to, start + MS * 10 * n);
        }
        // Reported 400 ms late, rounded, with some positions skipped.
        for (n, to) in (0..).zip(&path).step_by(3) {
            assert!(!judge.seen(Point::new(to.x + 0.7, 100.0), start + MS * (400 + 10 * n)), "{to:?}");
        }
        let last = *path.last().unwrap();
        assert!(!judge.seen(last, start + MS * 60_000), "still ours a minute later");
    }

    #[test]
    fn a_pointer_that_leaves_our_target_is_a_person() {
        let (mut judge, start) = (CursorJudge::default(), Instant::now());
        judge.moved(Point::new(100.0, 100.0), start);
        assert!(!judge.seen(Point::new(100.0, 100.0), start + MS));
        assert!(!judge.seen(Point::new(101.0, 100.0), start + MS * 2), "a nudge within the rounding error");
        assert!(judge.seen(Point::new(110.0, 100.0), start + MS * 3));
        assert!(!judge.seen(Point::new(110.0, 100.0), start + MS * 4), "standing still is not activity");
        // Our old targets do not excuse a person who comes back later.
        judge.moved(Point::new(300.0, 300.0), start + MS * 5);
        assert!(!judge.seen(Point::new(300.0, 300.0), start + MS * 6));
        assert!(judge.seen(Point::new(100.0, 100.0), start + MS * 5000));
    }

    #[test]
    fn a_pointer_we_never_moved_can_only_be_moved_by_a_person() {
        let (mut judge, start) = (CursorJudge::default(), Instant::now());
        assert!(!judge.seen(Point::new(5.0, 5.0), start));
        assert!(judge.seen(Point::new(9.0, 5.0), start + MS));
        judge.forget();
        assert!(!judge.seen(Point::new(700.0, 5.0), start + MS * 2), "a new display layout starts over");
    }

    #[test]
    fn activity_counts_only_when_it_is_not_ours_and_not_alone() {
        let (mut judge, start) = (IdleJudge::default(), Instant::now());
        judge.injected(start);
        assert!(!judge.active(start + MS * 5) && !judge.active(start + MS * 200), "ours");
        assert!(!judge.active(start + MS * 1000), "a single signal");
        assert!(!judge.active(start + MS * 2000), "another, too far away");
        assert!(judge.active(start + MS * 2100));
        judge.injected(start + MS * 2200);
        assert!(!judge.active(start + MS * 2210));
        assert!(!judge.active(start + MS * 2500), "the count starts again after ours");
    }

    #[test]
    fn our_own_activity_is_ours_however_late_it_shows() {
        let (mut judge, start) = (IdleJudge::default(), Instant::now());
        judge.injected(start);
        for ms in [900, 950, 1000, 1100] {
            assert!(!judge.active(start + MS * ms), "{ms}");
        }
        assert!(!judge.active(start + MS * 1500));
        assert!(judge.active(start + MS * 1600), "and after that it is a person again");
    }

    #[test]
    fn a_shaking_desk_is_not_a_person() {
        let (mut judge, start) = (DeviceJudge::default(), Instant::now());
        for n in 0..20 {
            assert_eq!(judge.motion(1.0, start + MS * 400 * n), None);
        }
        let now = start + MS * 10_000;
        assert_eq!(judge.motion(3.0, now), None);
        assert_eq!(judge.motion(-3.0, now + MS), Some(HumanActivity::Pointer));
    }

    #[test]
    fn escape_twice_within_a_second_is_an_emergency() {
        let (mut judge, start) = (DeviceJudge::default(), Instant::now());
        assert_eq!(judge.key_down(KEY_ESC, start), HumanActivity::Keyboard);
        assert_eq!(judge.key_down(KEY_ESC, start + MS * 1200), HumanActivity::Keyboard, "too slow");
        assert_eq!(judge.key_down(KEY_ESC, start + MS * 1500), HumanActivity::EmergencyStop);
        assert_eq!(judge.key_down(KEY_ESC, start + MS * 1600), HumanActivity::Keyboard, "a third press starts over");
        judge.key_down(30, start + MS * 1700);
        assert_eq!(judge.key_down(KEY_ESC, start + MS * 1800), HumanActivity::Keyboard, "not in a row");
    }

    #[tokio::test]
    async fn repeated_activity_is_throttled_but_an_emergency_never_is() {
        let takeover = Takeover::default();
        let mut receiver = takeover.subscribe();
        for _ in 0..50 {
            takeover.report(HumanActivity::Pointer);
        }
        takeover.report(HumanActivity::EmergencyStop);
        takeover.report(HumanActivity::EmergencyStop);
        assert_eq!(receiver.try_recv().unwrap(), HumanActivity::Pointer);
        assert_eq!(receiver.try_recv().unwrap(), HumanActivity::EmergencyStop);
        assert_eq!(receiver.try_recv().unwrap(), HumanActivity::EmergencyStop);
        assert!(receiver.try_recv().is_err());
    }
}
