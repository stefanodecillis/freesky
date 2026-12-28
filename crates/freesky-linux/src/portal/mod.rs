//! GNOME and KDE Plasma: one portal session that both sees the screen and controls it.
//!
//! Input goes over libei and not through the portal's Notify methods, because on GNOME 48
//! those cannot reach all of a scaled display: the portal refuses positions outside the
//! logical size, and Mutter then divides what is left by the scale.

mod clipboard;
mod data_control;
mod eis;
mod layouts;
mod session;
pub mod share;
mod stream;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use freesky_api::{Frame, platform::InputEvent, platform::PermissionStatus};
use tokio::sync::mpsc;

use self::{session::Session, stream::Reader};
use crate::{
    accessibility::Accessibility,
    error::{Result, lost},
    frames::FrameSink,
    scene::Scene,
    takeover::Takeover,
    wayland::Wayland,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Desktop {
    Gnome {
        major: u32,
    },
    Kde,
    /// Some other desktop with a complete portal.
    Other,
}

impl Desktop {
    /// Whether the screen cast may say where the pointer is. Up to version 48, Mutter
    /// then sends the pointer alone first and counts that against the picture's rate
    /// limit, so that the last change on a screen may never be shown.
    fn reports_cursor(self) -> bool {
        !matches!(self, Self::Gnome { major: ..=48 })
    }
}

pub struct Portal {
    shared: Arc<Shared>,
    /// Held while a session is being opened, which may mean waiting for the user.
    opening: tokio::sync::Mutex<()>,
}

struct Shared {
    desktop: Desktop,
    app_id: String,
    wayland: Arc<Wayland>,
    takeover: Arc<Takeover>,
    accessibility: Accessibility,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    session: Option<Arc<Session>>,
    reader: Option<Reader>,
    /// Why the last session ended, if it was not our doing. Stays until the user starts
    /// something again: nothing in here reopens a session they have closed.
    lost: Option<String>,
    /// The pictures have stopped for a moment, and the user has not started anything new since.
    paused: bool,
}

impl Portal {
    pub fn new(
        desktop: Desktop,
        app_id: &str,
        wayland: Arc<Wayland>,
        takeover: Arc<Takeover>,
        accessibility: Accessibility,
    ) -> Self {
        let shared =
            Shared { desktop, app_id: app_id.into(), wayland, takeover, accessibility, state: Mutex::default() };
        Self { shared: Arc::new(shared), opening: tokio::sync::Mutex::default() }
    }

    pub fn permission(&self) -> PermissionStatus {
        if self.shared.state.lock().unwrap().session.is_some() || session::remembered() {
            PermissionStatus::Granted
        } else {
            PermissionStatus::NotDetermined
        }
    }

    /// Opens the session, asking the user if they have not agreed before.
    pub async fn request(&self) -> Result<()> {
        self.shared.state.lock().unwrap().lost = None;
        self.session().await.map(drop)
    }

    async fn session(&self) -> Result<Arc<Session>> {
        let current = || {
            let state = self.shared.state.lock().unwrap();
            match (&state.session, &state.lost) {
                (Some(session), _) => Ok(Some(session.clone())),
                (None, Some(reason)) => Err(lost(reason)),
                (None, None) => Ok(None),
            }
        };
        if let Some(session) = current()? {
            return Ok(session);
        }
        let _opening = self.opening.lock().await;
        // Somebody else may have opened it while we waited.
        if let Some(session) = current()? {
            return Ok(session);
        }
        let shared = self.shared.clone();
        let Shared { app_id, desktop, wayland, takeover, accessibility, .. } = &*shared;
        let session = Arc::new(Session::open(app_id, *desktop, wayland, takeover, accessibility).await?);
        shared.state.lock().unwrap().session = Some(session.clone());
        tokio::spawn(watch(Arc::downgrade(&session), Arc::downgrade(&shared)));
        Ok(session)
    }

    pub async fn start_capture(&self, scene: impl Scene, max_fps: u32) -> Result<mpsc::Receiver<Frame>> {
        // After a pause a session the user has closed stays closed.
        if !std::mem::take(&mut self.shared.state.lock().unwrap().paused) {
            self.request().await?;
        }
        let session = self.session().await?;
        let fd = session.pipewire().await?;
        let (sink, receiver) = FrameSink::channel();
        let (casts, takeover) = (session.casts.clone(), self.shared.takeover.clone());
        let started = tokio::task::spawn_blocking(move || Reader::start(fd, casts, scene, sink, takeover, max_fps));
        let reader = started.await.expect("starting a reader does not panic")?;
        self.shared.state.lock().unwrap().reader = Some(reader);
        Ok(receiver)
    }

    /// Only the pictures stop. The session stays, and with it the right to type and click.
    pub async fn pause(&self) {
        let reader = {
            let mut state = self.shared.state.lock().unwrap();
            state.paused = true;
            state.reader.take()
        };
        let _ = tokio::task::spawn_blocking(move || drop(reader)).await;
    }

    /// Ends the whole session, so that the desktop's own "being controlled" sign goes out.
    pub async fn stop(&self) {
        let (session, reader) = {
            let mut state = self.shared.state.lock().unwrap();
            state.paused = false;
            (state.session.take(), state.reader.take())
        };
        if let Some(reader) = reader {
            let _ = tokio::task::spawn_blocking(move || drop(reader)).await;
        }
        if let Some(session) = session {
            session.release_all().await;
            session.close().await;
        }
    }

    /// Only the pictures stop. Used to start again with other options.
    pub fn stop_reading(&self) {
        let reader = self.shared.state.lock().unwrap().reader.take();
        drop(reader);
    }

    pub async fn perform(&self, event: InputEvent) -> Result<()> {
        let session = self.session().await?;
        match session.perform(event).await {
            // The portal answers with an error of its own when the user has just closed
            // the session. Give the real reason a moment to arrive.
            Err(error) => {
                for _ in 0..10 {
                    if let Some(reason) = &self.shared.state.lock().unwrap().lost {
                        return Err(lost(reason));
                    }
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(error)
            }
            done => done,
        }
    }

    pub async fn release_all(&self) {
        let session = self.shared.state.lock().unwrap().session.clone();
        if let Some(session) = session {
            session.release_all().await;
        }
    }
}

/// Notices when the user ends the session from the desktop.
async fn watch(session: std::sync::Weak<Session>, shared: std::sync::Weak<Shared>) {
    let Some(closed) = session.upgrade().map(|session| session.closed()) else { return };
    if !closed.await {
        return;
    }
    let (Some(session), Some(shared)) = (session.upgrade(), shared.upgrade()) else { return };
    let reader = {
        let mut state = shared.state.lock().unwrap();
        if !state.session.as_ref().is_some_and(|current| Arc::ptr_eq(current, &session)) {
            return;
        }
        state.session = None;
        state.lost = Some("screen sharing and remote control were stopped from the desktop".into());
        state.reader.take()
    };
    let _ = tokio::task::spawn_blocking(move || drop(reader)).await;
}
