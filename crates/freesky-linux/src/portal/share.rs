//! A window that the user shares, not to be looked at but to keep it awake: GNOME and Plasma stop drawing
//! what is fully covered, except while it is being recorded.

use std::{sync::Arc, time::Duration};

use ashpd::{
    desktop::{
        PersistMode,
        screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
    },
    zbus,
};
use freesky_api::{Point, Rect};
use futures_util::StreamExt;

use super::{
    session::{read_token, write_token},
    stream::{Cast, Reader},
};
use crate::{
    error::{Context, Result, failed},
    frames::FrameSink,
    layout::Output,
    scene::Scene,
    takeover::Takeover,
};

/// Under this name the desktop's proof is kept that the user has agreed before.
const TOKEN: &str = "portal-window";
/// Enough for the window to be drawn in full, see `docs/linux.md`.
const RATE: u32 = 60;

/// How long the user has to choose. Without an answer it goes on as if they had said no.
const PATIENCE: Duration = Duration::from_secs(60);

pub struct Share {
    _session: Closing,
    reader: tokio::task::JoinHandle<()>,
}

/// The desktop goes on sharing until it is told, also if nobody has waited for the answer.
struct Closing(Arc<ashpd::desktop::Session<Screencast>>);

impl Drop for Closing {
    fn drop(&mut self) {
        let session = self.0.clone();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move { session.close().await });
        }
    }
}

impl Share {
    /// Asks the user which window, unless they have chosen one like it before.
    pub async fn ask(app_id: &str) -> Result<Self> {
        let asking = tokio::time::timeout(PATIENCE, Self::choose(app_id)).await;
        asking.unwrap_or_else(|_| Err(failed("nobody has chosen a window to share")))
    }

    async fn choose(app_id: &str) -> Result<Self> {
        let bus = zbus::Connection::session().await.context("could not reach the session bus")?;
        if let Ok(id) = app_id.parse() {
            let _ = ashpd::register_host_app_with_connection(bus.clone(), id).await;
        }
        let refused = "the window was not shared";
        let screen = Screencast::with_connection(bus).await.context(refused)?;
        let session = Arc::new(screen.create_session(Default::default()).await.context(refused)?);
        let ours = Closing(session.clone());
        let token = read_token(TOKEN);
        let sources = SelectSourcesOptions::default()
            .set_multiple(false)
            .set_cursor_mode(CursorMode::HIDDEN)
            .set_sources(SourceType::WINDOW)
            .set_persist_mode(PersistMode::ExplicitlyRevoked)
            .set_restore_token(token.as_deref());
        let chosen = screen.select_sources(&session, sources).await.and_then(|request| request.response());
        chosen.context(refused)?;
        let started = screen.start(&session, None, Default::default()).await;
        let started = started.and_then(|request| request.response()).context(refused)?;
        if let Some(token) = started.restore_token() {
            write_token(TOKEN, token);
        }
        let node = started.streams().first().ok_or_else(|| failed(refused))?.pipe_wire_node_id();
        let fd = screen.open_pipe_wire_remote(&session, Default::default()).await.context(refused)?;
        let cast = Cast { node, display: 1, bounds: Rect::new(0.0, 0.0, 1.0, 1.0), refresh: RATE.into() };
        let (sink, mut pictures) = FrameSink::channel();
        let reader = tokio::task::spawn_blocking(move || {
            Reader::start(fd, vec![cast], Unseen, sink, Arc::new(Takeover::default()), RATE)
        });
        let reader = reader.await.context(refused)??;
        let closing = session.clone();
        let reader = tokio::spawn(async move {
            let closed = async {
                if let Ok(closed) = closing.receive_closed().await {
                    Box::pin(closed).next().await;
                }
            };
            // Nobody looks at them.
            let pictures = async { while pictures.recv().await.is_some() {} };
            tokio::select! { () = closed => {}, () = pictures => {} }
            let _ = tokio::task::spawn_blocking(move || drop(reader)).await;
        });
        Ok(Self { _session: ours, reader })
    }

    pub fn has_ended(&self) -> bool {
        self.reader.is_finished()
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

struct Unseen;

impl Scene for Unseen {
    fn output(&self, _: u32) -> Option<Output> {
        None
    }

    fn excluded(&self) -> Option<Vec<Rect>> {
        Some(Vec::new())
    }

    fn cursor(&self) -> Option<Point> {
        None
    }
}
