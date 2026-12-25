//! Keeping excluded applications out of pictures where the desktop does not say where
//! windows are. Nothing can be blanked there, so the whole picture is kept back.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

use tokio::runtime::Handle;

use crate::{
    accessibility::{self, Accessibility},
    apps::{self, App},
};

/// How often to look for programs that have started and windows that have opened.
const EVERY: Duration = Duration::from_millis(100);
/// A picture may be older than the check that lets it pass, so the excluded window has
/// to have been gone for a while.
const AFTERWARDS: Duration = Duration::from_millis(400);

pub struct Guard {
    accessibility: Accessibility,
    excluded: Vec<String>,
    apps: Arc<Vec<App>>,
    runtime: Handle,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Processes of excluded applications. `None` until they have been looked for.
    running: Option<HashSet<u32>>,
    seen: Option<Instant>,
}

impl Guard {
    /// Must be called inside a Tokio runtime. Ends by itself when nobody holds it.
    pub fn start(accessibility: Accessibility, excluded: Vec<String>, apps: Arc<Vec<App>>) -> Arc<Self> {
        let runtime = Handle::current();
        let guard = Arc::new(Self { accessibility, excluded, apps, runtime, state: Mutex::default() });
        tokio::spawn(watch(Arc::downgrade(&guard)));
        guard
    }

    /// Whether a picture taken a moment ago may be shown. Asks the applications if it
    /// has to, so not to be called from the runtime.
    pub fn allows(&self) -> bool {
        let running = self.state.lock().unwrap().running.clone();
        match running {
            None => false,
            Some(running) if running.is_empty() => true,
            Some(running) => self.runtime.block_on(self.check(&running)),
        }
    }

    async fn check(&self, running: &HashSet<u32>) -> bool {
        // It runs, so it has to be shown that it is not on the screen. Some programs
        // never describe their windows, and then what is in front must be something else.
        let clear = !self.accessibility.is_showing(running).await
            && match self.accessibility.active_window().await {
                Some(front) => {
                    front.pid.is_none_or(|pid| !running.contains(&pid)) && !self.is_excluded(&front.app_name)
                }
                None => false,
            };
        let mut state = self.state.lock().unwrap();
        if !clear {
            state.seen = Some(Instant::now());
        }
        clear && state.seen.is_none_or(|seen| seen.elapsed() > AFTERWARDS)
    }

    fn is_excluded(&self, name: &str) -> bool {
        self.excluded.iter().any(|id| apps::same_app(id, name, &self.apps))
    }
}

async fn watch(guard: Weak<Guard>) {
    // Looking a process up is slow and its answer does not change.
    let mut known: HashMap<u32, bool> = HashMap::new();
    while let Some(guard) = guard.upgrade() {
        let looked = tokio::task::spawn_blocking({
            let guard = guard.clone();
            move || {
                let pids: HashSet<u32> = processes().collect();
                known.retain(|pid, _| pids.contains(pid));
                for pid in pids {
                    known.entry(pid).or_insert_with(|| {
                        let ids = accessibility::app_ids_of_process(pid);
                        ids.iter().chain(&accessibility::program_of_process(pid)).any(|name| guard.is_excluded(name))
                    });
                }
                known
            }
        });
        let Ok(looked) = looked.await else { return };
        known = looked;
        let running: HashSet<u32> = known.iter().filter(|(_, excluded)| **excluded).map(|(pid, _)| *pid).collect();
        guard.state.lock().unwrap().running = Some(running.clone());
        if !running.is_empty() {
            guard.check(&running).await;
        }
        drop(guard);
        tokio::time::sleep(EVERY).await;
    }
}

fn processes() -> impl Iterator<Item = u32> {
    let entries = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    entries.filter_map(|entry| entry.file_name().to_str()?.parse().ok())
}
