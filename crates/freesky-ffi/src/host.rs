//! A [`Platform`] whose hands are callbacks into the native shell.

use std::{
    collections::HashMap,
    ffi::{CString, c_char, c_void},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use freesky_api::{
    DisplayInfo, Frame, Point,
    audio::AudioIo,
    geometry::DisplayId,
    platform::{
        Capabilities, CaptureOptions, Element, HumanActivity, InputEvent, Permission, PermissionStatus, Platform,
        PlatformError, SecretStore, WindowInfo,
    },
    telemetry::Held,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::sync::{Notify, broadcast, mpsc, oneshot};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FreeSkyHost {
    pub context: *mut c_void,
    pub event: extern "C" fn(*mut c_void, *const c_char),
    pub request: extern "C" fn(*mut c_void, u64, *const c_char),
    pub input: extern "C" fn(*mut c_void, *const c_char) -> i32,
    pub release_all: extern "C" fn(*mut c_void),
    pub play: extern "C" fn(*mut c_void, u32, *const i16, usize),
}

// SAFETY: the header requires callbacks and context to be usable from any thread.
unsafe impl Send for FreeSkyHost {}
unsafe impl Sync for FreeSkyHost {}

/// Questions the shell answers asynchronously.
#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostRequest<'a> {
    Permission {
        permission: Permission,
    },
    RequestPermission {
        permission: Permission,
    },
    Displays,
    StartCapture {
        options: CaptureOptions,
    },
    StopCapture,
    ActiveWindow,
    /// The topmost window at a position, whoever owns it.
    WindowAt {
        at: Point,
    },
    ElementAt {
        at: Point,
    },
    FocusedElement,
    Elements {
        limit: usize,
    },
    InSight {
        limit: usize,
    },
    OpenApp {
        name: &'a str,
    },
    /// See [`Platform::work_inside`]. Everything after the answer, a [`WindowInfo`], is about that window.
    WorkInside {
        app: &'a str,
    },
    LeaveApp,
    /// The name of the application that opens web pages, or null.
    DefaultBrowser,
    /// See [`Platform::held`]. Answered with a list, in which there may be "voice_processing".
    Held,
    StartInput {
        rate: u32,
    },
    StopInput,
    /// Answered with the milliseconds that were heard.
    StopPlayback,
    GetSecret {
        name: &'a str,
    },
    SetSecret {
        name: &'a str,
        value: &'a str,
    },
    DeleteSecret {
        name: &'a str,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Reply {
    Ok(Value),
    Error(PlatformError),
}

#[derive(Deserialize)]
struct WindowInSight {
    window: WindowInfo,
    elements: Vec<Element>,
}

/// Prompts wait for a person; nothing else should take this long.
const PROMPT_TIMEOUT: Duration = Duration::from_secs(120);
/// macOS asks for a password after an update, once for every key, and one question waits behind
/// the other. Whoever is not there right away has not refused.
const SECRET_TIMEOUT: Duration = Duration::from_secs(3600);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// The application may have to be started first.
const INSIDE_TIMEOUT: Duration = Duration::from_secs(15);
/// Accessibility queries run before a click, and a hung application can stall them.
const LOOKUP_TIMEOUT: Duration = Duration::from_millis(50);

pub struct HostPlatform {
    /// `None` once the shell is going away. Held for reading during every callback, so
    /// that taking it out waits for the last one.
    host: RwLock<Option<FreeSkyHost>>,
    capabilities: Capabilities,
    next_id: AtomicU64,
    waiting: Mutex<HashMap<u64, oneshot::Sender<Reply>>>,
    activity: broadcast::Sender<HumanActivity>,
    /// Present only while capturing. Each session has its own, so nothing can cross over.
    frames: Mutex<Option<Arc<LatestFrames>>>,
    microphone: Mutex<Option<mpsc::Sender<Vec<i16>>>>,
}

/// Holds only the newest frame of each display, so a slow reader skips old ones.
#[derive(Default)]
struct LatestFrames {
    slots: Mutex<HashMap<DisplayId, Frame>>,
    changed: Notify,
}

/// Forgets the request if its caller stops waiting.
struct Waiting<'a> {
    platform: &'a HostPlatform,
    id: u64,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.platform.waiting.lock().unwrap().remove(&self.id);
    }
}

fn failed(message: impl std::fmt::Display) -> PlatformError {
    PlatformError::Failed { message: message.to_string() }
}

fn json(value: &impl Serialize) -> CString {
    // serde_json escapes NUL, so the text never contains one.
    CString::new(serde_json::to_vec(value).expect("our own types serialise")).expect("JSON has no NUL byte")
}

impl HostPlatform {
    pub fn new(host: FreeSkyHost, capabilities: Capabilities) -> Self {
        Self {
            host: RwLock::new(Some(host)),
            capabilities,
            next_id: AtomicU64::new(1),
            waiting: Mutex::default(),
            activity: broadcast::channel(64).0,
            frames: Mutex::default(),
            microphone: Mutex::default(),
        }
    }

    fn call<T>(&self, f: impl FnOnce(&FreeSkyHost) -> T) -> Result<T, PlatformError> {
        let host = self.host.read().unwrap();
        host.as_ref().map(f).ok_or_else(|| PlatformError::SessionLost { reason: "FreeSky is closing".into() })
    }

    /// Waits for running callbacks. None begins afterwards.
    pub fn disconnect(&self) {
        *self.host.write().unwrap() = None;
    }

    pub fn emit(&self, event: &freesky_api::Event) {
        let _ = self.call(|host| (host.event)(host.context, json(event).as_ptr()));
    }

    pub fn reply(&self, id: u64, reply: &str) {
        let Some(waiting) = self.waiting.lock().unwrap().remove(&id) else { return };
        let reply = serde_json::from_str(reply)
            .unwrap_or_else(|error| Reply::Error(failed(format!("the app sent a malformed reply: {error}"))));
        let _ = waiting.send(reply);
    }

    pub fn push_frame(&self, frame: Frame) {
        let Some(frames) = self.frames.lock().unwrap().clone() else { return };
        frames.slots.lock().unwrap().insert(frame.display, frame);
        frames.changed.notify_one();
    }

    pub fn push_audio(&self, samples: &[i16]) {
        let mut microphone = self.microphone.lock().unwrap();
        if let Some(sender) = &*microphone
            && let Err(mpsc::error::TrySendError::Closed(_)) = sender.try_send(samples.to_vec())
        {
            *microphone = None;
        }
    }

    pub fn human_activity(&self, activity: HumanActivity) {
        let _ = self.activity.send(activity);
    }

    async fn ask<T: DeserializeOwned>(&self, request: HostRequest<'_>, timeout: Duration) -> Result<T, PlatformError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = oneshot::channel();
        self.waiting.lock().unwrap().insert(id, sender);
        let _forget = Waiting { platform: self, id };
        self.call(|host| (host.request)(host.context, id, json(&request).as_ptr()))?;
        match tokio::time::timeout(timeout, receiver).await {
            Ok(Ok(Reply::Ok(value))) => serde_json::from_value(value).map_err(failed),
            Ok(Ok(Reply::Error(error))) => Err(error),
            Ok(Err(_)) => Err(failed("the app dropped the request")),
            Err(_) => Err(failed("the app did not answer in time")),
        }
    }
}

#[async_trait]
impl Platform for HostPlatform {
    fn capabilities(&self) -> Capabilities {
        self.capabilities.clone()
    }

    async fn permission(&self, permission: Permission) -> PermissionStatus {
        self.ask(HostRequest::Permission { permission }, REQUEST_TIMEOUT).await.unwrap_or(PermissionStatus::Unavailable)
    }

    async fn request_permission(&self, permission: Permission) -> Result<PermissionStatus, PlatformError> {
        self.ask(HostRequest::RequestPermission { permission }, PROMPT_TIMEOUT).await
    }

    async fn displays(&self) -> Result<Vec<DisplayInfo>, PlatformError> {
        self.ask(HostRequest::Displays, REQUEST_TIMEOUT).await
    }

    async fn start_capture(&self, options: CaptureOptions) -> Result<mpsc::Receiver<Frame>, PlatformError> {
        let frames = Arc::new(LatestFrames::default());
        *self.frames.lock().unwrap() = Some(frames.clone());
        if let Err(error) = self.ask::<()>(HostRequest::StartCapture { options }, REQUEST_TIMEOUT).await {
            *self.frames.lock().unwrap() = None;
            return Err(error);
        }
        let (sender, receiver) = mpsc::channel(1);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = frames.changed.notified() => {}
                    () = sender.closed() => return,
                }
                let ready: Vec<Frame> = frames.slots.lock().unwrap().drain().map(|(_, frame)| frame).collect();
                for frame in ready {
                    if sender.send(frame).await.is_err() {
                        return;
                    }
                }
            }
        });
        Ok(receiver)
    }

    async fn stop_capture(&self) {
        *self.frames.lock().unwrap() = None;
        let _ = self.ask::<()>(HostRequest::StopCapture, REQUEST_TIMEOUT).await;
    }

    async fn input(&self, event: InputEvent) -> Result<(), PlatformError> {
        match self.call(|host| (host.input)(host.context, json(&event).as_ptr()))? {
            0 => Ok(()),
            1 => Err(PlatformError::PermissionDenied { permission: Permission::InputControl }),
            3 => Err(failed(
                "nothing was done: the user is using this application themselves now, or its window is gone. Wait a \
                 moment and look again, or call whole_screen",
            )),
            4 => Err(failed(
                "that cannot be done from inside: menus and right clicks would take the user's keyboard. Use a shortcut or \
                 another control for it, or call whole_screen",
            )),
            _ => Err(failed("macOS did not accept the input")),
        }
    }

    async fn release_all(&self) {
        let _ = self.call(|host| (host.release_all)(host.context));
    }

    fn human_activity(&self) -> broadcast::Receiver<HumanActivity> {
        self.activity.subscribe()
    }

    async fn active_window(&self) -> Option<WindowInfo> {
        self.ask(HostRequest::ActiveWindow, LOOKUP_TIMEOUT).await.ok().flatten()
    }

    async fn window_at(&self, at: Point) -> Option<WindowInfo> {
        self.ask(HostRequest::WindowAt { at }, LOOKUP_TIMEOUT).await.ok().flatten()
    }

    async fn element_at(&self, at: Point) -> Option<Element> {
        self.ask(HostRequest::ElementAt { at }, LOOKUP_TIMEOUT).await.ok().flatten()
    }

    async fn focused_element(&self) -> Option<Element> {
        self.ask(HostRequest::FocusedElement, LOOKUP_TIMEOUT).await.ok().flatten()
    }

    async fn elements(&self, limit: usize) -> Vec<Element> {
        self.ask(HostRequest::Elements { limit }, REQUEST_TIMEOUT).await.unwrap_or_default()
    }

    async fn in_sight(&self, limit: usize) -> Vec<(WindowInfo, Vec<Element>)> {
        self.ask::<Vec<WindowInSight>>(HostRequest::InSight { limit }, REQUEST_TIMEOUT)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|seen| (seen.window, seen.elements))
            .collect()
    }

    async fn open_app(&self, name: &str) -> Result<(), PlatformError> {
        self.ask(HostRequest::OpenApp { name }, REQUEST_TIMEOUT).await
    }

    async fn work_inside(&self, app: &str) -> Result<WindowInfo, PlatformError> {
        self.ask(HostRequest::WorkInside { app }, INSIDE_TIMEOUT).await
    }

    async fn leave_app(&self) {
        let _ = self.ask::<()>(HostRequest::LeaveApp, REQUEST_TIMEOUT).await;
    }

    async fn default_browser(&self) -> Option<String> {
        self.ask(HostRequest::DefaultBrowser, REQUEST_TIMEOUT).await.ok().flatten()
    }

    async fn held(&self) -> Vec<Held> {
        let names: Vec<String> = self.ask(HostRequest::Held, REQUEST_TIMEOUT).await.unwrap_or_default();
        Held::ALL.iter().copied().filter(|held| names.iter().any(|name| name == held.name())).collect()
    }
}

#[async_trait]
impl AudioIo for HostPlatform {
    async fn start_input(&self, rate: u32) -> Result<mpsc::Receiver<Vec<i16>>, PlatformError> {
        let (sender, receiver) = mpsc::channel(64);
        *self.microphone.lock().unwrap() = Some(sender);
        // The first start may show the microphone prompt.
        let started = self.ask::<()>(HostRequest::StartInput { rate }, PROMPT_TIMEOUT).await;
        if started.is_err() {
            *self.microphone.lock().unwrap() = None;
        }
        started.map(|()| receiver)
    }

    async fn stop_input(&self) {
        *self.microphone.lock().unwrap() = None;
        let _ = self.ask::<()>(HostRequest::StopInput, REQUEST_TIMEOUT).await;
    }

    async fn play(&self, rate: u32, samples: Vec<i16>) -> Result<(), PlatformError> {
        self.call(|host| (host.play)(host.context, rate, samples.as_ptr(), samples.len()))
    }

    async fn stop_playback(&self) -> u32 {
        self.ask(HostRequest::StopPlayback, REQUEST_TIMEOUT).await.unwrap_or(0)
    }
}

#[async_trait]
impl SecretStore for HostPlatform {
    async fn get(&self, name: &str) -> Result<Option<String>, PlatformError> {
        self.ask(HostRequest::GetSecret { name }, SECRET_TIMEOUT).await
    }

    async fn set(&self, name: &str, value: &str) -> Result<(), PlatformError> {
        self.ask(HostRequest::SetSecret { name, value }, SECRET_TIMEOUT).await
    }

    async fn delete(&self, name: &str) -> Result<(), PlatformError> {
        self.ask(HostRequest::DeleteSecret { name }, SECRET_TIMEOUT).await
    }
}
