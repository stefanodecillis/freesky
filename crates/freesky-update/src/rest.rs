//! When FreeSky may restart by itself: only while nobody would notice.

use std::time::Duration;

use freesky_api::SessionState;

/// For so long nobody has used it. Whoever has just closed the bar may open it again.
pub const QUIET: Duration = Duration::from_secs(5 * 60);

/// What somebody could be doing with FreeSky.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Use {
    pub session: SessionState,
    /// The agent has asked something, and has no answer yet.
    pub asks: bool,
    pub bar_open: bool,
    /// Words stand in the bar that have not been sent. A restart would lose them.
    pub drafts: bool,
    /// The settings or the first setup.
    pub window_open: bool,
    /// The screen or the microphone.
    pub records: bool,
    /// Somebody is signing in, perhaps in their browser.
    pub connects: bool,
    /// What listening on this computer needs is on its way.
    pub downloads: bool,
    /// Something was copied from FreeSky, and nothing else since. It could no longer be pasted.
    pub copied: bool,
}

impl Use {
    pub fn is_none(&self) -> bool {
        let Self { session, asks, bar_open, drafts, window_open, records, connects, downloads, copied } = *self;
        let used = [asks, bar_open, drafts, window_open, records, connects, downloads, copied];
        session == SessionState::Idle && !used.contains(&true)
    }
}

/// `unused_for`: since [`Use::is_none`] was last untrue, or since the start.
pub fn may_restart(now: &Use, unused_for: Duration, quiet: Duration) -> bool {
    now.is_none() && unused_for >= quiet
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOBODY: Use = Use {
        session: SessionState::Idle,
        asks: false,
        bar_open: false,
        drafts: false,
        window_open: false,
        records: false,
        connects: false,
        downloads: false,
        copied: false,
    };

    #[test]
    fn it_restarts_only_after_nobody_has_used_it_for_a_while() {
        assert!(may_restart(&NOBODY, QUIET, QUIET));
        assert!(!may_restart(&NOBODY, QUIET - Duration::from_secs(1), QUIET), "they may come back");
    }

    #[test]
    fn whatever_somebody_does_with_it_keeps_it_as_it_is() {
        let states = [
            SessionState::Listening,
            SessionState::Executing,
            SessionState::HumanControl,
            SessionState::AwaitingConfirmation,
        ];
        let used = states.map(|session| Use { session, ..NOBODY }).into_iter().chain([
            Use { asks: true, ..NOBODY },
            Use { bar_open: true, ..NOBODY },
            Use { drafts: true, ..NOBODY },
            Use { window_open: true, ..NOBODY },
            Use { records: true, ..NOBODY },
            Use { connects: true, ..NOBODY },
            Use { downloads: true, ..NOBODY },
            Use { copied: true, ..NOBODY },
        ]);
        for used in used {
            assert!(!may_restart(&used, Duration::MAX, QUIET), "{used:?}");
        }
    }
}
