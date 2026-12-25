//! Lending the clipboard to a character that cannot be typed, and giving it back.

use std::{
    collections::HashMap,
    io::Read,
    os::fd::OwnedFd,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use ashpd::{
    desktop::{
        Session,
        clipboard::{Clipboard as ClipboardPortal, SetSelectionOptions},
        remote_desktop::RemoteDesktop,
    },
    zbus::wire::{ObjectPath, Variant},
};
use async_trait::async_trait;
use futures_util::{StreamExt, stream};
use tokio::sync::watch;

use crate::error::{Context, Result};

/// Everything that is on a clipboard, by MIME type.
pub type Contents = Vec<(String, Arc<[u8]>)>;

/// Clipboard managers leave this type out of their history.
const DO_NOT_KEEP: (&str, &[u8]) = ("x-kde-passwordManagerHint", b"secret");
const TEXT_TYPES: [&str; 4] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "STRING"];

const MOST_TYPES: usize = 12;
const MOST_BYTES: u64 = 16 << 20;

#[async_trait]
pub trait Clipboard: Send + Sync {
    /// Puts text on the clipboard. What was there is remembered until [`Clipboard::restore`].
    async fn offer(&self, text: &str) -> Result<()>;
    /// Waits until somebody has read it since the offer was in place.
    async fn taken(&self, wait: Duration) -> bool;
    async fn restore(&self);
}

pub fn text_contents(text: &str) -> Contents {
    let bytes: Arc<[u8]> = text.as_bytes().into();
    let text = TEXT_TYPES.iter().map(|kind| ((*kind).to_owned(), bytes.clone()));
    text.chain([(DO_NOT_KEEP.0.to_owned(), DO_NOT_KEEP.1.into())]).collect()
}

/// The types worth saving: real ones, not the X11 protocol ones.
pub fn worth_saving(types: &[String]) -> impl Iterator<Item = &String> {
    let protocol = ["TARGETS", "TIMESTAMP", "MULTIPLE", "SAVE_TARGETS"];
    types.iter().filter(move |kind| !protocol.contains(&kind.as_str())).take(MOST_TYPES)
}

/// Counts reads of the text, to know when an application has pasted it.
pub struct Reads {
    sender: watch::Sender<u64>,
    seen: Mutex<u64>,
}

impl Default for Reads {
    fn default() -> Self {
        Self { sender: watch::Sender::new(0), seen: Mutex::new(0) }
    }
}

impl Reads {
    pub fn add(&self, kind: &str) {
        if kind != DO_NOT_KEEP.0 {
            self.sender.send_modify(|count| *count += 1);
        }
    }

    pub fn count(&self) -> u64 {
        *self.sender.borrow()
    }

    /// Lets the reads of clipboard managers pass, so that the next one is the
    /// application's. `before` is the count from before the offer.
    pub async fn settle(&self, before: u64, wait: Duration) {
        let mut receiver = self.sender.subscribe();
        let _ = tokio::time::timeout(wait, receiver.wait_for(|count| *count > before)).await;
        *self.seen.lock().unwrap() = *self.sender.borrow();
    }

    pub async fn wait(&self, wait: Duration) -> bool {
        let seen = *self.seen.lock().unwrap();
        let mut receiver = self.sender.subscribe();
        tokio::time::timeout(wait, receiver.wait_for(|count| *count > seen)).await.is_ok_and(|read| read.is_ok())
    }
}

/// Reads a pipe to its end, but not for ever: the other side may have hung.
pub fn read_pipe(fd: OwnedFd) -> Option<Arc<[u8]>> {
    use rustix::event::{PollFd, PollFlags, Timespec};
    let mut file = std::fs::File::from(fd);
    let (mut bytes, mut chunk) = (Vec::new(), vec![0; 64 << 10]);
    let deadline = Instant::now() + Duration::from_millis(500);
    loop {
        let left = Timespec::try_from(deadline.checked_duration_since(Instant::now())?).ok()?;
        let ready = rustix::event::poll(&mut [PollFd::new(&file, PollFlags::IN)], Some(&left)).ok()?;
        if ready == 0 {
            return None;
        }
        match file.read(&mut chunk).ok()? {
            0 => return Some(bytes.into()),
            count => bytes.extend_from_slice(&chunk[..count]),
        }
        if bytes.len() as u64 > MOST_BYTES {
            return None;
        }
    }
}

/// The clipboard of a remote control session, as GNOME offers it.
pub struct PortalClipboard {
    portal: Arc<ClipboardPortal>,
    session: Arc<Session<RemoteDesktop>>,
    state: Arc<Mutex<State>>,
    reads: Arc<Reads>,
    task: tokio::task::JoinHandle<()>,
}

#[derive(Default)]
struct State {
    /// What we hand out when asked.
    serving: Contents,
    /// Set between an offer and giving the clipboard back.
    saved: Option<Contents>,
    /// What the current owner has, if that is not us.
    theirs: Vec<String>,
}

enum Notice {
    Owner { ours: bool, types: Vec<String> },
    Transfer { kind: String, serial: u32 },
}

impl PortalClipboard {
    /// Has to run before the session starts, or the first owner is never heard of.
    pub async fn start(portal: ClipboardPortal, session: Arc<Session<RemoteDesktop>>) -> Option<Self> {
        let portal = Arc::new(portal);
        let (state, reads) = (Arc::new(Mutex::new(State::default())), Arc::new(Reads::default()));
        let (listening, ready) = tokio::sync::oneshot::channel();
        let task = tokio::spawn({
            let (portal, session, state, reads) = (portal.clone(), session.clone(), state.clone(), reads.clone());
            async move {
                // Not through ashpd: GNOME wraps the list of types in a structure, which it
                // does not expect and then drops the whole signal for.
                let Ok(owners) = portal.receive_signal("SelectionOwnerChanged").await else { return };
                let Ok(transfers) = portal.receive_selection_transfer::<RemoteDesktop>().await else { return };
                let owners = owners.map(|message| {
                    let body = message.body();
                    let details: Option<(ObjectPath, HashMap<&str, Variant>)> = body.deserialize().ok();
                    let details = details.map(|(_, details)| details).unwrap_or_default();
                    let ours = matches!(details.get("session_is_owner"), Some(Variant::Bool(true)));
                    Notice::Owner { ours, types: details.get("mime_types").map(strings).unwrap_or_default() }
                });
                let transfers = transfers.map(|(_, kind, serial)| Notice::Transfer { kind, serial });
                let mut notices = stream::select(owners.boxed(), transfers.boxed());
                let _ = listening.send(());
                while let Some(notice) = notices.next().await {
                    match notice {
                        Notice::Owner { ours, types } => {
                            state.lock().unwrap().theirs = if ours { Vec::new() } else { types };
                        }
                        Notice::Transfer { kind, serial } => {
                            let found = {
                                let state = state.lock().unwrap();
                                state.serving.iter().find(|(offered, _)| *offered == kind).map(|(_, data)| data.clone())
                            };
                            let written = match (found, portal.selection_write(&session, serial).await) {
                                (Some(data), Ok(fd)) => write_pipe(fd.into(), data).await,
                                _ => false,
                            };
                            let _ = portal.selection_write_done(&session, serial, written).await;
                            reads.add(&kind);
                        }
                    }
                }
            }
        });
        ready.await.ok()?;
        Some(Self { portal, session, state, reads, task })
    }

    /// The user decides with the rest of the session. Only its start says how.
    pub async fn request(&self) {
        let _ = self.portal.request(&self.session, Default::default()).await;
    }

    /// Remembers what is on the clipboard, unless that is our own text.
    async fn save(&self) {
        let (theirs, serving, lending) = {
            let state = self.state.lock().unwrap();
            (state.theirs.clone(), state.serving.clone(), state.saved.is_some())
        };
        let mut contents = Contents::new();
        if theirs.is_empty() {
            if lending {
                return;
            }
            // Nobody else owns it, so it is still what we gave back last time.
            contents = serving;
        }
        for kind in worth_saving(&theirs) {
            let read = self.portal.selection_read(&self.session, kind).await;
            if let Ok(fd) = read
                && let Ok(Some(data)) = tokio::task::spawn_blocking(move || read_pipe(fd.into())).await
            {
                contents.push((kind.clone(), data));
            }
        }
        self.state.lock().unwrap().saved = Some(contents);
    }

    async fn serve(&self, contents: Contents) -> Result<()> {
        let types: Vec<String> = contents.iter().map(|(kind, _)| kind.clone()).collect();
        let types: Vec<&str> = types.iter().map(String::as_str).collect();
        {
            let mut state = self.state.lock().unwrap();
            state.serving = contents;
            // Ours from here on, unless we hear otherwise.
            state.theirs.clear();
        }
        let options = SetSelectionOptions::default().set_mime_types(&types);
        self.portal.set_selection(&self.session, options).await.context("the desktop did not lend its clipboard")
    }
}

/// Every text in a value, however deep.
fn strings(value: &Variant) -> Vec<String> {
    match value {
        Variant::Str(text) => vec![text.to_string()],
        Variant::Variant(inner) => strings(inner),
        Variant::Array(items) => items.iter().flat_map(strings).collect(),
        Variant::Structure(parts) => parts.fields().iter().flat_map(strings).collect(),
        _ => Vec::new(),
    }
}

pub async fn write_pipe(fd: OwnedFd, data: Arc<[u8]>) -> bool {
    let write = move || std::io::Write::write_all(&mut std::fs::File::from(fd), &data).is_ok();
    tokio::task::spawn_blocking(write).await.unwrap_or(false)
}

#[async_trait]
impl Clipboard for PortalClipboard {
    async fn offer(&self, text: &str) -> Result<()> {
        // An application may still be busy copying something, and take the clipboard back.
        for _ in 0..3 {
            self.save().await;
            let before = self.reads.count();
            self.serve(text_contents(text)).await?;
            // Mutter keeps a copy of every new clipboard and always reads it first, however
            // busy it is.
            self.reads.settle(before, Duration::from_secs(1)).await;
            if self.state.lock().unwrap().theirs.is_empty() {
                break;
            }
        }
        Ok(())
    }

    async fn taken(&self, wait: Duration) -> bool {
        self.reads.wait(wait).await
    }

    async fn restore(&self) {
        let saved = self.state.lock().unwrap().saved.take();
        if let Some(saved) = saved {
            let _ = self.serve(saved).await;
        }
    }
}

impl Drop for PortalClipboard {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hung_clipboard_owner_does_not_hang_us() {
        let (reader, writer) = std::io::pipe().unwrap();
        let start = Instant::now();
        assert!(read_pipe(reader.into()).is_none());
        assert!(start.elapsed() < Duration::from_secs(2));
        drop(writer);
        let (reader, mut writer) = std::io::pipe().unwrap();
        std::io::Write::write_all(&mut writer, b"copied").unwrap();
        drop(writer);
        assert_eq!(read_pipe(reader.into()).as_deref(), Some(&b"copied"[..]));
    }

    #[test]
    fn types_are_found_in_either_form() {
        let plain = Variant::from(vec!["text/plain", "text/html"]);
        let wrapped = Variant::from((vec!["text/plain", "text/html"],));
        assert_eq!(strings(&plain), ["text/plain", "text/html"]);
        assert_eq!(strings(&wrapped), strings(&plain));
    }

    #[tokio::test]
    async fn a_clipboard_managers_read_is_not_the_applications() {
        let reads = Reads::default();
        reads.add("text/plain");
        reads.settle(0, Duration::from_secs(9)).await;
        assert!(!reads.wait(Duration::from_millis(20)).await);
        reads.add(DO_NOT_KEEP.0);
        assert!(!reads.wait(Duration::from_millis(20)).await, "only looking whether to keep it");
        reads.add("text/plain");
        assert!(reads.wait(Duration::from_millis(20)).await);
    }
}
