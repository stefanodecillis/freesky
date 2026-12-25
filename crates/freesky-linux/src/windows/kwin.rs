//! KWin says where windows are only to its own scripts, so FreeSky loads one that
//! passes it on. Any program of the user may do that.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use freesky_api::Rect;
use serde::Deserialize;
use zbus::{Connection, message::Header};

use super::{Window, Windows};
use crate::error::{Context, Result, failed};

const KWIN: &str = "org.kde.KWin";
const SCRIPT: &str = include_str!("kwin.js");

pub struct Kwin {
    bus: Connection,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    windows: Option<Vec<Window>>,
    primary: Option<String>,
}

#[derive(Deserialize)]
struct Report {
    windows: Vec<Reported>,
    primary: Option<String>,
}

#[derive(Deserialize)]
struct Reported {
    id: String,
    app: String,
    title: String,
    pid: i64,
    outer: [f64; 4],
    content: [f64; 4],
    focused: bool,
    visible: bool,
    popup: bool,
}

struct Inbox {
    state: Arc<Mutex<State>>,
    kwin: String,
}

#[zbus::interface(name = "org.freesky.Windows")]
impl Inbox {
    fn update(&self, #[zbus(header)] header: Header<'_>, report: &str) {
        // Anybody on the bus could call this, but only KWin knows.
        if header.sender().is_none_or(|sender| sender.as_str() != self.kwin) {
            return;
        }
        let Ok(report) = serde_json::from_str::<Report>(report) else { return };
        let rect = |[x, y, w, h]: [f64; 4]| Rect::new(x, y, w, h);
        let windows = report.windows.into_iter().map(|window| Window {
            id: window.id,
            app_id: window.app,
            title: window.title,
            pid: u32::try_from(window.pid).ok().filter(|pid| *pid > 0),
            content: rect(window.content),
            outer: rect(window.outer),
            focused: window.focused,
            visible: window.visible,
            popup: window.popup,
        });
        let mut state = self.state.lock().unwrap();
        state.windows = Some(windows.collect());
        state.primary = report.primary;
    }
}

impl Kwin {
    pub async fn connect(bus: &Connection) -> Result<Self> {
        let state = Arc::new(Mutex::new(State::default()));
        let dbus = zbus::fdo::DBusProxy::new(bus).await.context("could not reach the session bus")?;
        let kwin = dbus.get_name_owner(KWIN.try_into().expect("a valid name")).await.context("KWin is not running")?;
        let inbox = Inbox { state: state.clone(), kwin: kwin.to_string() };
        bus.object_server().at("/windows", inbox).await.context("could not listen to KWin")?;
        let us = bus.unique_name().ok_or_else(|| failed("the session bus gave us no name"))?;
        let kwin = Self { bus: bus.clone(), state };
        kwin.run("freesky-windows", &SCRIPT.replace("SERVICE", us)).await?;
        // It answers at once, or not at all if scripting is disabled.
        for _ in 0..100 {
            if kwin.state.lock().unwrap().windows.is_some() {
                return Ok(kwin);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Err(failed("KWin did not say where its windows are"))
    }

    pub fn primary(&self) -> Option<String> {
        self.state.lock().unwrap().primary.clone()
    }

    async fn run(&self, name: &str, source: &str) -> Result<()> {
        let folder =
            std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).ok_or_else(|| failed("no runtime folder"))?;
        let file = folder.join(format!("{name}-{}.js", std::process::id()));
        std::fs::write(&file, source).context("could not write a script for KWin")?;
        let done = self.load(name, &file.to_string_lossy()).await.context("KWin did not run our script");
        let _ = std::fs::remove_file(&file);
        done
    }

    async fn load(&self, name: &str, file: &str) -> zbus::Result<()> {
        let scripting = ("/Scripting", Some("org.kde.kwin.Scripting"));
        // Left over from a FreeSky that did not end cleanly, or a script that has run.
        self.bus.call_method(Some(KWIN), scripting.0, scripting.1, "unloadScript", &(name)).await?;
        let answer = self.bus.call_method(Some(KWIN), scripting.0, scripting.1, "loadScript", &(file, name)).await?;
        let id: i32 = answer.body().deserialize()?;
        let path = format!("/Scripting/Script{id}");
        self.bus.call_method(Some(KWIN), path.as_str(), Some("org.kde.kwin.Script"), "run", &()).await?;
        Ok(())
    }
}

impl Drop for Kwin {
    fn drop(&mut self) {
        let bus = self.bus.clone();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let unload = ("freesky-windows",);
                let _ = bus
                    .call_method(Some(KWIN), "/Scripting", Some("org.kde.kwin.Scripting"), "unloadScript", &unload)
                    .await;
            });
        }
    }
}

#[async_trait::async_trait]
impl Windows for Kwin {
    fn list(&self) -> Option<Vec<Window>> {
        self.state.lock().unwrap().windows.clone()
    }

    async fn focus(&self, id: &str) -> Result<()> {
        // The id comes from KWin and is a UUID. Nothing else may end up in a script.
        if !id.chars().all(|ch| ch.is_ascii_hexdigit() || "{}-".contains(ch)) {
            return Err(failed("KWin gave a window a strange name"));
        }
        let source = format!(
            "for (const w of workspace.stackingOrder) if (String(w.internalId) === \"{id}\") {{ \
             w.minimized = false; workspace.activeWindow = w; }}"
        );
        self.run("freesky-focus", &source).await
    }
}
