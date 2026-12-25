//! The switch between the agent and the desktop.
//!
//! One atomic word holds a generation, a mode, and the number of platform calls
//! that are being entered right now. Work carries the [`Ticket`] of the generation
//! it was planned under, and every transition makes older tickets worthless.

use std::{
    cell::Cell,
    future::poll_fn,
    sync::atomic::{AtomicU64, Ordering::SeqCst},
    task::Poll,
    time::{Duration, Instant},
};

use futures_util::future::BoxFuture;

const ENTERING: u64 = 0xFFFF;
const MODE: u64 = 0b11 << 16;
const CLOSED: u64 = 0;
const OPEN: u64 = 1 << 16;
/// Closed by the agent run itself, for instance while the network is gone.
const SUSPENDED: u64 = 2 << 16;
/// A confirmation is waiting for the user.
const ASKING: u64 = 3 << 16;
/// Closed by the user. Nothing opens the gate until the session has taken note.
const HELD: u64 = 1 << 18;
const GENERATION: u32 = 19;

/// How long a stop waits for a call that was admitted just before it to begin.
const ENTRY_LIMIT: Duration = Duration::from_millis(100);

/// Permission to act, valid until the next transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ticket(u64);

/// Names one closure, so that only its owner can undo it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Closure(u64);

#[derive(Debug, Default)]
pub(crate) struct Gate {
    state: AtomicU64,
}

thread_local! {
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

fn generation(state: u64) -> u64 {
    state >> GENERATION
}

fn next(state: u64, flags: u64) -> u64 {
    ((generation(state) + 1) << GENERATION) | flags | (state & ENTERING)
}

impl Gate {
    /// Closes for the user, whatever the mode was. Once this returns, no platform
    /// call starts until the session has acknowledged the closure.
    pub fn stop(&self) -> Closure {
        self.close_as(|s| Some(next(s, HELD))).expect("a stop always applies")
    }

    /// Like [`Gate::stop`], but only if the agent has the desktop: while a
    /// confirmation is open the user is reaching for the button.
    pub fn take_over(&self) -> Option<Closure> {
        self.close_as(|s| (s & HELD == 0 && matches!(s & MODE, OPEN | SUSPENDED)).then(|| next(s, HELD)))
    }

    /// The session has seen this closure. Does nothing if a newer one exists.
    pub fn acknowledge(&self, closure: Closure) {
        self.change(|s| (generation(s) == closure.0 && s & HELD != 0).then_some(s & !HELD));
    }

    /// Invalidates whatever run owns the gate.
    pub fn close(&self) {
        self.close_as(|s| (s & HELD == 0).then(|| next(s, CLOSED)));
    }

    /// Starts a new generation, unless the user closed the gate in the meantime.
    pub fn open(&self) -> Option<Ticket> {
        self.change(|s| (s & HELD == 0).then(|| next(s, OPEN))).map(Ticket)
    }

    pub fn suspend(&self, ticket: Ticket) -> Option<Closure> {
        self.close_as(|s| self.valid(s, ticket).then(|| next(s, SUSPENDED)))
    }

    pub fn ask(&self, ticket: Ticket) -> Option<Closure> {
        self.close_as(|s| self.valid(s, ticket).then(|| next(s, ASKING)))
    }

    /// Undoes `suspend` or `ask`, unless anything happened since.
    pub fn reopen(&self, closure: Closure) -> Option<Ticket> {
        self.change(|s| (generation(s) == closure.0 && s & HELD == 0).then(|| next(s, OPEN))).map(Ticket)
    }

    pub fn admits(&self, ticket: Ticket) -> bool {
        self.valid(self.state.load(SeqCst), ticket)
    }

    /// Runs one platform call if the ticket is still good. `None` means it never began.
    ///
    /// The call is created and first polled between two marks in the atomic word.
    /// Without them a stop could return after our check but before the call, which
    /// is exactly the late action we promise not to make.
    pub async fn pass<'a, T>(&self, ticket: Ticket, call: impl FnOnce() -> BoxFuture<'a, T>) -> Option<T> {
        let mut call = Some(call);
        let mut running: Option<BoxFuture<'a, T>> = None;
        poll_fn(move |cx| {
            if let Some(running) = &mut running {
                return running.as_mut().poll(cx).map(Some);
            }
            let Some(_entry) = self.enter(ticket) else { return Poll::Ready(None) };
            let call = call.take().expect("polled again after it finished");
            running.insert(call()).as_mut().poll(cx).map(Some)
        })
        .await
    }

    fn valid(&self, state: u64, ticket: Ticket) -> bool {
        generation(state) == ticket.0 && state & (MODE | HELD) == OPEN
    }

    fn change(&self, f: impl Fn(u64) -> Option<u64>) -> Option<u64> {
        let mut old = self.state.load(SeqCst);
        loop {
            let new = f(old)?;
            match self.state.compare_exchange_weak(old, new, SeqCst, SeqCst) {
                Ok(_) => return Some(generation(new)),
                Err(now) => old = now,
            }
        }
    }

    fn close_as(&self, f: impl Fn(u64) -> Option<u64>) -> Option<Closure> {
        let generation = self.change(f)?;
        self.wait_for_entry();
        Some(Closure(generation))
    }

    /// The gate is already closed here. This only lets a call that was admitted
    /// before that become visible as started. The limit covers a platform whose
    /// call waits for the very thread that is stopping us.
    fn wait_for_entry(&self) {
        if INSIDE.get() {
            return;
        }
        let mut limit = None;
        while self.state.load(SeqCst) & ENTERING != 0 {
            if Instant::now() >= *limit.get_or_insert_with(|| Instant::now() + ENTRY_LIMIT) {
                break;
            }
            std::thread::yield_now();
        }
    }

    fn enter(&self, ticket: Ticket) -> Option<Entry<'_>> {
        self.change(|s| self.valid(s, ticket).then_some(s + 1))?;
        INSIDE.set(true);
        Some(Entry(self))
    }
}

struct Entry<'a>(&'a Gate);

impl Drop for Entry<'_> {
    fn drop(&mut self) {
        INSIDE.set(false);
        self.0.state.fetch_sub(1, SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transition_makes_older_tickets_worthless() {
        let gate = Gate::default();
        let first = gate.open().unwrap();
        assert!(gate.admits(first));
        let second = gate.open().unwrap();
        assert!(!gate.admits(first) && gate.admits(second));
        gate.close();
        assert!(!gate.admits(second));
    }

    #[test]
    fn nothing_reopens_over_a_stop_the_session_has_not_seen() {
        let gate = Gate::default();
        let ticket = gate.open().unwrap();
        let asking = gate.ask(ticket).unwrap();
        let first = gate.stop();
        assert!(gate.reopen(asking).is_none() && gate.open().is_none());
        let second = gate.stop();
        gate.acknowledge(first);
        assert!(gate.open().is_none(), "the second stop is still unseen");
        gate.close();
        gate.acknowledge(second);
        assert!(gate.open().is_some());
        assert!(gate.reopen(asking).is_none());
    }

    #[test]
    fn a_takeover_needs_something_to_take_over() {
        let gate = Gate::default();
        assert!(gate.take_over().is_none());
        let ticket = gate.open().unwrap();
        let asking = gate.ask(ticket).unwrap();
        assert!(gate.take_over().is_none(), "the user is reaching for the button");
        let ticket = gate.reopen(asking).unwrap();
        gate.suspend(ticket).unwrap();
        assert!(gate.take_over().is_some());
    }

    #[tokio::test]
    async fn a_stop_from_inside_a_call_does_not_wait_for_itself() {
        let gate = Gate::default();
        let ticket = gate.open().unwrap();
        let begun = Instant::now();
        gate.pass(ticket, || {
            gate.stop();
            Box::pin(async {})
        })
        .await;
        assert!(begun.elapsed() < ENTRY_LIMIT / 2);
        assert!(gate.pass(ticket, || Box::pin(async {})).await.is_none());
    }

    /// Two threads race for the smallest window there is: between our check and the
    /// first instruction of the platform's call.
    #[test]
    fn no_call_begins_after_a_stop_has_returned() {
        use std::sync::atomic::AtomicBool;
        const ROUNDS: u64 = 30_000;
        let (gate, stopped, round) = (Gate::default(), AtomicBool::new(false), AtomicU64::new(0));
        let (mut late, begun) = (0, AtomicU64::new(0));
        std::thread::scope(|scope| {
            let agent = scope.spawn(|| {
                let mut late = 0;
                for n in 1..=ROUNDS {
                    while round.load(SeqCst) != 2 * n - 1 {
                        std::hint::spin_loop();
                    }
                    let ticket = Ticket(generation(gate.state.load(SeqCst)));
                    loop {
                        let call = || -> BoxFuture<'_, ()> {
                            late += u64::from(stopped.load(SeqCst));
                            begun.fetch_add(1, SeqCst);
                            Box::pin(async {})
                        };
                        if futures_util::FutureExt::now_or_never(gate.pass(ticket, call)).flatten().is_none() {
                            break;
                        }
                    }
                    round.store(2 * n, SeqCst);
                }
                late
            });
            for n in 1..=ROUNDS {
                gate.open().unwrap();
                stopped.store(false, SeqCst);
                round.store(2 * n - 1, SeqCst);
                for _ in 0..n % 300 {
                    std::hint::spin_loop();
                }
                let closure = gate.stop();
                stopped.store(true, SeqCst);
                while round.load(SeqCst) != 2 * n {
                    std::hint::spin_loop();
                }
                gate.acknowledge(closure);
            }
            late = agent.join().unwrap();
        });
        assert!(begun.load(SeqCst) > ROUNDS / 2, "the race never took place");
        assert_eq!(late, 0);
    }
}
