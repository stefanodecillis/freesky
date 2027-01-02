//! One tab of a browser, as the agent works in it: the page is the whole of its screen.
//!
//! What a browser draws around the page is not in the picture. The shortcuts for it work all the same, and
//! [`Page::notes`] says what cannot be seen.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, Weak},
    time::{Duration, Instant},
};

use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use freesky_api::{
    DisplayInfo, Frame, MouseButton, PixelFormat, Point, Rect,
    platform::{Element, InputEvent, WindowInfo},
};
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc};

use super::{
    Room,
    keys::{self, Key},
    link::{Link, News},
};
use crate::{
    error::{Result, failed, lost},
    frames::FrameSink,
};

/// There is only one, and it is the page.
const DISPLAY: u32 = 1;
/// What a wheel notch is worth.
const NOTCH: f64 = 100.0;
/// More tabs than there are digits cannot be gone to.
const MOST_TABS: usize = 9;
const MOST_ENTRIES: usize = 60;
/// A page that is drawn at all is drawn by then.
const FIRST_PICTURE: Duration = Duration::from_secs(3);
/// Its title is how the window is known among others while it is being set up.
pub const TITLE: &str = "FreeSky";
const WELCOME: &str = "data:text/html;charset=utf-8,<!doctype html><title>FreeSky</title><meta name=color-scheme \
    content=%22light dark%22><p style=%22font:16px system-ui;margin:3em%22>FreeSky works in this tab.";

pub struct Page {
    inner: Arc<Inner>,
}

struct Inner {
    link: Arc<Link>,
    browser: WindowInfo,
    state: Mutex<State>,
    news: Notify,
    /// Held while it goes from one tab to another, or leaves.
    moving: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct State {
    tab: Tab,
    /// Tabs the agent has opened. The others are the user's.
    own: HashSet<String>,
    tabs: Vec<Listed>,
    /// The page in the units of input events, and how many pixels one of them has.
    size: (f64, f64),
    scale: f64,
    /// Frames of other sites, which the browser keeps apart, and how to talk to them.
    frames: HashMap<String, String>,
    /// Where our questions are answered, out of reach of the page's own scripts. By session and frame.
    worlds: HashMap<(String, String), i64>,
    dialog: Option<Dialog>,
    /// What is in the address bar, while the agent is there.
    address: Option<String>,
    /// The entries of a list that is open. It has a window of its own, which is not in the picture.
    list: Option<Vec<String>>,
    wants_file: bool,
    sink: Option<FrameSink>,
    /// Between two pictures.
    interval: Duration,
    last: Option<Frame>,
    seq: u64,
    pointer: Point,
    buttons: u8,
    held: u8,
    /// Keys whose press was not for the page, so neither is their release.
    ours: HashSet<String>,
    gone: Option<String>,
    /// The agent is elsewhere. Nothing may bring it back but [`Page::begin`].
    is_away: bool,
}

#[derive(Default, Clone, PartialEq)]
struct Tab {
    target: String,
    session: String,
}

struct Listed {
    target: String,
    title: String,
    address: String,
}

struct Dialog {
    question: String,
    kind: String,
    text: String,
}

/// From what lies at a place to the control it belongs to. Like everything that is asked about a page this runs
/// in a world of its own, so the page cannot answer in its stead.
const CONTROL_OF: &str = r#"function () {
  const ROLES = /^(button|link|checkbox|radio|switch|tab|option|menuitem|menuitemcheckbox|menuitemradio|textbox|searchbox|combobox|listbox|slider|spinbutton|treeitem)$/i;
  const up = (n) => n.parentElement || (n.getRootNode && n.getRootNode().host) || null;
  const start = this.nodeType === 1 ? this : up(this);
  for (let e = start; e; e = up(e)) {
    if (e.tagName === 'LABEL' && e.control) return e.control;
    if (e.matches('a[href],area[href],button,input,select,textarea,summary,option,[contenteditable=""],[contenteditable="true"]')
        || ROLES.test(e.getAttribute('role') || '') || (e.tabIndex >= 0 && e.hasAttribute('tabindex'))) return e;
  }
  return start;
}"#;

/// The control with the focus, also in a frame of the same site.
const FOCUS: &str = r#"(() => {
  let e = document.activeElement;
  for (let n = 0; e && n < 30; n++) {
    if (e.shadowRoot && e.shadowRoot.activeElement) { e = e.shadowRoot.activeElement; continue; }
    if (e.tagName !== 'IFRAME' && e.tagName !== 'FRAME') break;
    let inner = null;
    try { inner = e.contentDocument; } catch {}
    if (!inner || !inner.activeElement) break;
    e = inner.activeElement;
  }
  return !e || (e === e.ownerDocument.body && !e.isContentEditable) ? null : e;
})()"#;

/// A window of its own would open on the user's screen and take their keyboard. As a tab it stays here.
const TABS_NOT_WINDOWS: &str = r#"(() => {
  const open = window.open;
  window.open = function (address, name, features) {
    const alone = typeof features === 'string' && /no(opener|referrer)/.test(features);
    return open.call(window, address, name, alone ? 'noopener' : undefined);
  };
})()"#;

const DESCRIBE: &str = r#"function () {
  const r = this.getBoundingClientRect();
  let x = r.x, y = r.y;
  for (let w = this.ownerDocument.defaultView; w; w = w.parent) {
    let f = null;
    try { f = w.frameElement; } catch {}
    if (!f) break;
    const o = f.getBoundingClientRect();
    x += o.x + f.clientLeft; y += o.y + f.clientTop;
  }
  const list = this.tagName === 'SELECT' && !this.multiple && this.size <= 1 && !this.disabled;
  return {
    tag: this.tagName.toLowerCase(), type: (this.type || '') + '',
    x, y, w: r.width, h: r.height, left: this.clientLeft || 0, top: this.clientTop || 0,
    disabled: !!this.disabled || this.getAttribute('aria-disabled') === 'true',
    focused: this.ownerDocument.activeElement === this,
    entries: list ? [...this.options].map(o => o.label.trim()) : null,
  };
}"#;

/// What [`DESCRIBE`] says, and what the browser calls it.
struct Found {
    element: Element,
    entries: Option<Vec<String>>,
}

impl Page {
    /// Nothing is opened yet.
    pub fn new(link: Arc<Link>, browser: WindowInfo, news: mpsc::UnboundedReceiver<News>) -> Self {
        let state = Mutex::new(State { scale: 1.0, is_away: true, ..State::default() });
        let (news_of, moving) = (Notify::new(), tokio::sync::Mutex::default());
        let inner = Arc::new(Inner { link, browser, state, news: news_of, moving });
        tokio::spawn(follow(Arc::downgrade(&inner), news));
        Self { inner }
    }

    /// Opens a tab in the browser's window. A window of its own would take the user's keyboard.
    pub async fn begin(&self) -> Result<()> {
        self.inner.link.call(None, "Target.setDiscoverTargets", json!({"discover": true})).await?;
        {
            let mut state = self.inner.state();
            (state.gone, state.is_away) = (None, false);
        }
        self.inner.new_tab(WELCOME).await
    }

    /// Sees whether it is drawn, and how large it is.
    pub async fn measure(&self) -> Result<()> {
        let pictures = self.start_capture(10).await;
        self.pause_capture().await;
        pictures.map(drop)
    }

    pub fn is_usable(&self) -> bool {
        !self.inner.link.has_ended()
    }
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value> {
        let session = self.state().tab.session.clone();
        self.link.call(Some(&session), method, params).await
    }

    async fn new_tab(&self, address: &str) -> Result<()> {
        let made = self.link.call(None, "Target.createTarget", json!({"url": address})).await?;
        let target = made["targetId"].as_str().unwrap_or_default().to_owned();
        self.state().own.insert(target.clone());
        self.go_to(&target).await
    }

    /// Makes this the tab that is seen and worked in.
    async fn go_to(&self, target: &str) -> Result<()> {
        let _moving = self.moving.lock().await;
        if self.state().is_away {
            return Err(lost("you have left it"));
        }
        let attached = json!({"targetId": target, "flatten": true});
        let attached = self.link.call(None, "Target.attachToTarget", attached).await?;
        let session = attached["sessionId"].as_str().unwrap_or_default().to_owned();
        let tab = Tab { target: target.into(), session };
        let (before, is_watched, is_own) = {
            let mut state = self.state();
            let is_own = state.own.contains(target);
            let before = std::mem::replace(&mut state.tab, tab.clone());
            (state.dialog, state.address, state.list) = (None, None, None);
            (state.wants_file, state.gone) = (false, None);
            state.last = None;
            (before, state.sink.is_some(), is_own)
        };
        self.link.call(None, "Target.activateTarget", json!({"targetId": target})).await?;
        let session = Some(&*tab.session);
        self.link.call(session, "Page.enable", json!({})).await?;
        self.link.call(session, "DOM.enable", json!({})).await?;
        if is_own {
            let script = json!({"source": TABS_NOT_WINDOWS, "runImmediately": true});
            self.link.call(session, "Page.addScriptToEvaluateOnNewDocument", script).await?;
        }
        // Pages hold back what only a page in front may do, and this one is, for the agent.
        self.link.call(session, "Emulation.setFocusEmulationEnabled", json!({"enabled": true})).await?;
        // The system's own dialog would open on the user's screen.
        self.link.call(session, "Page.setInterceptFileChooserDialog", json!({"enabled": true})).await?;
        self.watch_frames(&tab.session);
        if is_watched {
            self.link.call(session, "Page.startScreencast", screencast()).await?;
        }
        if !before.session.is_empty() {
            self.link.tell(None, "Target.detachFromTarget", json!({"sessionId": before.session}));
        }
        Ok(())
    }

    fn watch_frames(&self, session: &str) {
        let all = json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true});
        self.link.tell(Some(session), "Target.setAutoAttach", all);
    }

    /// The browser says when a tab comes or goes, but not when it only gets another title.
    async fn refresh(&self) {
        let targets = self.link.call(None, "Target.getTargets", json!({})).await.unwrap_or_default();
        let mut state = self.state();
        for info in targets["targetInfos"].as_array().into_iter().flatten() {
            state.list(info);
        }
    }

    /// Waits for a picture, which also says how large the page is.
    async fn first_picture(&self) -> Result<()> {
        let until = tokio::time::Instant::now() + FIRST_PICTURE;
        loop {
            let news = self.news.notified();
            {
                let state = self.state();
                if let Some(reason) = &state.gone {
                    return Err(lost(reason));
                }
                // While it asks something it draws nothing.
                if state.last.is_some() || (state.dialog.is_some() && state.size.0 > 0.0) {
                    return Ok(());
                }
            }
            if tokio::time::timeout_at(until, news).await.is_err() {
                return Err(failed("the browser draws nothing. Its window may be minimised, or hidden by others"));
            }
        }
    }

    /// `frame`: `None` for the outermost of this session.
    async fn world(&self, session: &str, frame: Option<&str>) -> Result<i64> {
        let key = (session.to_owned(), frame.unwrap_or_default().to_owned());
        if let Some(world) = self.state().worlds.get(&key) {
            return Ok(*world);
        }
        let frame = match frame {
            Some(frame) => json!(frame),
            None => {
                let tree = self.link.call(Some(session), "Page.getFrameTree", json!({})).await?;
                tree["frameTree"]["frame"]["id"].clone()
            }
        };
        let made = json!({"frameId": frame, "worldName": "freesky"});
        let made = self.link.call(Some(session), "Page.createIsolatedWorld", made).await?;
        let world = made["executionContextId"].as_i64().ok_or_else(|| failed("the page does not answer"))?;
        self.state().worlds.insert(key, world);
        Ok(world)
    }

    /// The control at a place of the page, or the one with the focus.
    async fn find(&self, at: Option<Point>) -> Option<Found> {
        let (mut session, mut at, mut moved) = (self.state().tab.session.clone(), at, Point::new(0.0, 0.0));
        // A frame of another site may hold one of yet another.
        for _ in 0..4 {
            let object = match self.object(&session, at).await {
                Ok(object) => object,
                Err(_) => {
                    // The page may have changed since the world was made.
                    self.state().worlds.retain(|(of, _), _| *of != session);
                    self.object(&session, at).await.ok()?
                }
            };
            let object = object?;
            let described = json!({"objectId": object, "functionDeclaration": DESCRIBE, "returnByValue": true});
            let named = json!({"objectId": object, "fetchRelatives": false});
            let (described, named) = tokio::join!(
                self.link.call(Some(&session), "Runtime.callFunctionOn", described),
                self.link.call(Some(&session), "Accessibility.getPartialAXTree", named),
            );
            let described = described.ok()?["result"]["value"].take();
            if matches!(described["tag"].as_str(), Some("iframe" | "frame")) {
                let node = self.link.call(Some(&session), "DOM.describeNode", json!({"objectId": object})).await;
                let frame = node.ok()?["node"]["frameId"].as_str().map(str::to_owned);
                let inner = frame.and_then(|frame| self.state().frames.get(&frame).cloned());
                if let Some(inner) = inner {
                    let number = |key: &str| described[key].as_f64().unwrap_or_default();
                    let origin = Point::new(number("x") + number("left"), number("y") + number("top"));
                    moved = Point::new(moved.x + origin.x, moved.y + origin.y);
                    at = at.map(|at| Point::new(at.x - origin.x, at.y - origin.y));
                    session = inner;
                    continue;
                }
            }
            return Some(found(&described, &named.unwrap_or_default()["nodes"][0], moved));
        }
        None
    }

    async fn object(&self, session: &str, at: Option<Point>) -> Result<Option<String>> {
        match at {
            Some(at) => self.control_at(session, at).await,
            None => self.focus(session).await,
        }
    }

    /// The browser itself says what lies there, also behind walls that a script cannot look over.
    async fn control_at(&self, session: &str, at: Point) -> Result<Option<String>> {
        let shape = self.link.call(Some(session), "Page.getLayoutMetrics", json!({})).await?;
        let scrolled = |key: &str| shape["cssLayoutViewport"][key].as_f64().unwrap_or_default();
        let place =
            json!({"x": (at.x + scrolled("pageX")).round() as i64, "y": (at.y + scrolled("pageY")).round() as i64});
        let hit = self.link.call(Some(session), "DOM.getNodeForLocation", place).await?;
        let world = self.world(session, hit["frameId"].as_str()).await?;
        let node = json!({"backendNodeId": hit["backendNodeId"], "executionContextId": world});
        let node = self.link.call(Some(session), "DOM.resolveNode", node).await?;
        let question = json!({"objectId": node["object"]["objectId"], "functionDeclaration": CONTROL_OF});
        let answer = self.link.call(Some(session), "Runtime.callFunctionOn", question).await?;
        Ok(answer["result"]["objectId"].as_str().map(str::to_owned))
    }

    async fn focus(&self, session: &str) -> Result<Option<String>> {
        let world = self.world(session, None).await?;
        let question = json!({"expression": FOCUS, "contextId": world});
        let answer = self.link.call(Some(session), "Runtime.evaluate", question).await?;
        if answer.get("exceptionDetails").is_some() {
            return Err(failed("the page does not answer"));
        }
        let Some(mut object) = answer["result"]["objectId"].as_str().map(str::to_owned) else { return Ok(None) };
        // What a component keeps closed only the browser can look into.
        for _ in 0..4 {
            let node = json!({"objectId": object, "pierce": true});
            let Ok(node) = self.link.call(Some(session), "DOM.describeNode", node).await else { break };
            let roots = node["node"]["shadowRoots"].as_array().cloned().unwrap_or_default();
            let Some(root) = roots.iter().find(|root| root["shadowRootType"] == "closed") else { break };
            let root = json!({"backendNodeId": root["backendNodeId"], "executionContextId": world});
            let Ok(root) = self.link.call(Some(session), "DOM.resolveNode", root).await else { break };
            let question = json!({"objectId": root["object"]["objectId"],
                "functionDeclaration": "function () { return this.activeElement; }"});
            let Ok(answer) = self.link.call(Some(session), "Runtime.callFunctionOn", question).await else { break };
            let Some(inner) = answer["result"]["objectId"].as_str() else { break };
            object = inner.to_owned();
        }
        Ok(Some(object))
    }

    /// Sends an input event and waits until the page has dealt with it, or asks something because of it.
    async fn send(&self, method: &str, params: Value) -> Result<()> {
        let session = self.state().tab.session.clone();
        let answer = self.link.ask(Some(&session), method, params)?;
        let asks = async {
            loop {
                let news = self.news.notified();
                {
                    let state = self.state();
                    if state.dialog.is_some() || state.tab.session != session {
                        return;
                    }
                }
                news.await;
            }
        };
        tokio::select! {
            biased;
            answer = answer => match answer {
                Ok(answer) => answer.map(drop),
                Err(_) => Err(lost("the browser has ended the connection")),
            },
            () = asks => Ok(()),
            () = tokio::time::sleep(Duration::from_secs(4)) => {
                Err(failed("the page does not react. If it stays like that, call whole_screen"))
            }
        }
    }

    async fn mouse(&self, kind: &str, at: Point, more: Value) -> Result<()> {
        let mut event = {
            let mut state = self.state();
            state.pointer = at;
            json!({"type": kind, "x": at.x, "y": at.y, "buttons": state.buttons, "modifiers": state.held})
        };
        if let (Some(event), Value::Object(more)) = (event.as_object_mut(), more) {
            event.extend(more);
        }
        self.send("Input.dispatchMouseEvent", event).await
    }

    async fn button(&self, button: MouseButton, down: bool, at: Point, clicks: u8) -> Result<()> {
        if button == MouseButton::Right {
            let why = "the menu of a right click cannot be seen from inside. Look for the same command elsewhere on the \
                       page, or call whole_screen";
            return Err(failed(why));
        }
        let (name, bit) = if button == MouseButton::Middle { ("middle", 4) } else { ("left", 1) };
        {
            let mut state = self.state();
            state.buttons = if down { state.buttons | bit } else { state.buttons & !bit };
            if down {
                (state.address, state.list) = (None, None);
            }
        }
        let kind = if down { "mousePressed" } else { "mouseReleased" };
        self.mouse(kind, at, json!({"button": name, "clickCount": clicks.max(1)})).await?;
        if !down && button == MouseButton::Left {
            let entries = tokio::time::timeout(Duration::from_millis(300), self.find(Some(at))).await;
            let entries = entries.ok().flatten().and_then(|found| found.entries);
            self.state().list = entries;
        }
        Ok(())
    }

    async fn key(&self, name: &str, down: bool) -> Result<()> {
        if let Some(bit) = keys::modifier(name) {
            let held = {
                let mut state = self.state();
                state.held = if down { state.held | bit } else { state.held & !bit };
                state.held
            };
            if self.state().dialog.is_some() {
                return Ok(());
            }
            let (key, code, number) = keys::modifier_key(bit);
            let kind = if down { "rawKeyDown" } else { "keyUp" };
            let event =
                json!({"type": kind, "key": key, "code": code, "windowsVirtualKeyCode": number, "modifiers": held});
            return self.send("Input.dispatchKeyEvent", event).await;
        }
        if !down && self.state().ours.remove(name) {
            return Ok(());
        }
        if down && self.is_for_the_browser(name).await? {
            self.state().ours.insert(name.into());
            return Ok(());
        }
        let held = self.state().held;
        let Some(Key { key, code, number, text }) = keys::key(name, held) else {
            return Err(failed(format!(
                "the key {name} does nothing in a page. For the browser itself call whole_screen"
            )));
        };
        if down && matches!(name, "enter" | "escape" | "tab") {
            self.state().list = None;
        }
        let kind = match (down, &text) {
            (false, _) => "keyUp",
            (true, Some(_)) => "keyDown",
            (true, None) => "rawKeyDown",
        };
        let mut event =
            json!({"type": kind, "key": key, "code": code, "windowsVirtualKeyCode": number, "modifiers": held});
        if let Some(text) = text.filter(|_| down) {
            event["text"] = text.into();
        }
        self.send("Input.dispatchKeyEvent", event).await
    }

    /// Does what the browser itself would do with this key, if it would.
    async fn is_for_the_browser(&self, name: &str) -> Result<bool> {
        let (held, dialog, address) = {
            let state = self.state();
            (state.held, state.dialog.is_some(), state.address.clone())
        };
        if dialog {
            return match name {
                "enter" => self.answer(true).await.map(|()| true),
                "escape" => self.answer(false).await.map(|()| true),
                "backspace" => {
                    if let Some(dialog) = &mut self.state().dialog {
                        dialog.text.pop();
                    }
                    Ok(true)
                }
                _ => Err(self.asks()),
            };
        }
        let is_shortcut =
            matches!((name, held), ("l" | "t" | "w" | "r", keys::CONTROL) | ("left" | "right", keys::ALT))
                || (held == keys::CONTROL && name.len() == 1 && ("1"..="9").contains(&name))
                || name == "f5";
        // Whatever is not for the browser would go to the page, whose field still has the focus, although the agent
        // means the address bar.
        if let Some(address) = address.filter(|_| !is_shortcut) {
            match name {
                _ if held & !keys::SHIFT != 0 => {
                    return Err(failed(
                        "you are in the address bar. Only typing, enter, escape and backspace work there",
                    ));
                }
                "enter" => {
                    self.state().address = None;
                    let to = keys::destination(&address).ok_or_else(|| failed("nothing is in the address bar"))?;
                    self.navigate(&to).await?;
                }
                "escape" => self.state().address = None,
                "backspace" => {
                    let mut state = self.state();
                    state.address.as_mut().map(String::pop);
                }
                _ if name.chars().count() == 1 => {
                    let letter = if held == 0 { name.to_owned() } else { name.to_uppercase() };
                    self.state().address.get_or_insert_default().push_str(&letter);
                }
                "space" => self.state().address.get_or_insert_default().push(' '),
                _ => return Err(failed("you are in the address bar. Type an address or a search, then press enter")),
            }
            return Ok(true);
        }
        let control = held & keys::CONTROL != 0;
        match (name, held) {
            ("f5", _) => self.reload().await?,
            ("left", keys::ALT) => self.travel(-1).await?,
            ("right", keys::ALT) => self.travel(1).await?,
            ("r", _) if control => self.reload().await?,
            ("l", _) if control => self.state().address = Some(String::new()),
            ("t", keys::CONTROL) => {
                self.new_tab("about:blank").await?;
                self.state().address = Some(String::new());
            }
            ("w", keys::CONTROL) => self.close_tab().await?,
            (digit, keys::CONTROL) if digit.len() == 1 && ("1"..="9").contains(&digit) => {
                let place = digit.parse::<usize>().unwrap_or(1) - 1;
                let target = self.state().tabs.get(place).map(|tab| tab.target.clone());
                let target = target.ok_or_else(|| failed(format!("there is no tab {digit}")))?;
                if target != self.state().tab.target {
                    self.go_to(&target).await?;
                }
            }
            (key, _) if control && keys::OF_THE_BROWSER.contains(&key) => {
                return Err(failed(
                    "that belongs to the browser and cannot be seen from inside. Call whole_screen for it",
                ));
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    async fn navigate(&self, to: &str) -> Result<()> {
        let answer = self.call("Page.navigate", json!({"url": to})).await?;
        match answer["errorText"].as_str().filter(|error| !error.is_empty() && *error != "net::ERR_ABORTED") {
            Some(error) => Err(failed(format!("the browser could not open {to}: {error}"))),
            None => Ok(()),
        }
    }

    async fn reload(&self) -> Result<()> {
        self.call("Page.reload", json!({})).await.map(drop)
    }

    async fn travel(&self, by: i64) -> Result<()> {
        let history = self.call("Page.getNavigationHistory", json!({})).await?;
        let place = history["currentIndex"].as_i64().unwrap_or(0) + by;
        let entry = usize::try_from(place).ok().and_then(|place| history["entries"].get(place));
        let entry = entry.ok_or_else(|| failed("there is no page to go to"))?;
        self.call("Page.navigateToHistoryEntry", json!({"entryId": entry["id"]})).await.map(drop)
    }

    async fn close_tab(&self) -> Result<()> {
        let (target, is_own) = {
            let state = self.state();
            (state.tab.target.clone(), state.own.contains(&state.tab.target))
        };
        if !is_own {
            return Err(failed("this tab is the user's, so it stays open"));
        }
        let next = {
            let state = self.state();
            let own = state.tabs.iter().find(|tab| tab.target != target && state.own.contains(&tab.target));
            own.map(|tab| tab.target.clone())
        };
        match next {
            Some(next) => self.go_to(&next).await?,
            // The others are the user's, and the window might close with it.
            None => return self.navigate(WELCOME).await,
        }
        self.link.call(None, "Target.closeTarget", json!({"targetId": target})).await.map(drop)
    }

    async fn answer(&self, yes: bool) -> Result<()> {
        let Some(dialog) = self.state().dialog.take() else { return Ok(()) };
        let answer = json!({"accept": yes, "promptText": dialog.text});
        self.call("Page.handleJavaScriptDialog", answer).await.map(drop)
    }

    fn asks(&self) -> freesky_api::platform::PlatformError {
        let question = self.state().dialog.as_ref().map(|dialog| dialog.question.clone()).unwrap_or_default();
        failed(format!("the page asks \"{question}\" and waits. Press enter for OK or escape for Cancel first"))
    }

    async fn text(&self, grapheme: &str) -> Result<()> {
        {
            let mut state = self.state();
            if let Some(dialog) = &mut state.dialog {
                if dialog.kind != "prompt" {
                    drop(state);
                    return Err(self.asks());
                }
                dialog.text.push_str(grapheme);
                return Ok(());
            }
            if let Some(address) = &mut state.address {
                address.push_str(grapheme);
                return Ok(());
            }
        }
        // Some pages act on the keys themselves, and an open list listens to nothing else.
        let in_list = self.state().list.is_some();
        match keys::typed(grapheme, in_list) {
            Some(Key { key, code, number, text }) => {
                let event = json!({"type": "keyDown", "key": key, "code": code, "windowsVirtualKeyCode": number,
                    "text": text, "modifiers": 0});
                self.send("Input.dispatchKeyEvent", event).await?;
                let event = json!({"type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": number});
                self.send("Input.dispatchKeyEvent", event).await
            }
            None => self.send("Input.insertText", json!({"text": grapheme})).await,
        }
    }

    fn picture(&self, session: Option<&str>, params: &Value) {
        let Some(frame) = params["data"].as_str().and_then(|data| STANDARD.decode(data).ok()) else { return };
        let number = |key: &str| params["metadata"][key].as_f64().filter(|value| *value > 0.0);
        let (Some(w), Some(h)) = (number("deviceWidth"), number("deviceHeight")) else { return };
        let Some((data, width, height)) = decode(&frame) else { return };
        let mut state = self.state();
        // It may have gone to another tab while this was read.
        if session != Some(&*state.tab.session) || state.is_away {
            return;
        }
        state.size = (w, h);
        state.scale = f64::from(width) / w;
        state.seq += 1;
        let frame = Frame {
            display: DISPLAY,
            seq: state.seq,
            captured_at: Instant::now(),
            width,
            height,
            stride: width * 4,
            format: PixelFormat::Rgba8,
            data,
            cursor: None,
        };
        state.last = Some(frame.clone());
        if let Some(sink) = &state.sink {
            sink.push(frame);
        }
        drop(state);
        self.news.notify_waiters();
    }

    async fn heard(self: &Arc<Self>, news: News) {
        let News { session, method, params } = news;
        let ours = session.as_deref() == Some(&*self.state().tab.session);
        match &*method {
            "Page.screencastFrame" if ours => {
                let (inner, interval) = (self.clone(), self.state().interval);
                let began = tokio::time::Instant::now();
                tokio::spawn(async move {
                    let ack = json!({"sessionId": params["sessionId"]});
                    let (of, from) = (inner.clone(), session.clone());
                    let _ = tokio::task::spawn_blocking(move || of.picture(from.as_deref(), &params)).await;
                    // The next one only comes after this.
                    tokio::time::sleep_until(began + interval).await;
                    inner.link.tell(session.as_deref(), "Page.screencastFrameAck", ack);
                });
            }
            "Page.javascriptDialogOpening" if ours => {
                let text = |key: &str| params[key].as_str().unwrap_or_default().to_owned();
                let kind = text("type");
                let question = if kind == "beforeunload" { "Leave this page?".into() } else { text("message") };
                self.state().dialog = Some(Dialog { question, kind, text: text("defaultPrompt") });
            }
            "Page.javascriptDialogClosed" if ours => self.state().dialog = None,
            "Page.fileChooserOpened" if ours => self.state().wants_file = true,
            "Page.frameNavigated" => {
                let mut state = self.state();
                let session = session.as_deref().unwrap_or_default();
                state.worlds.retain(|(of, _), _| of != session);
                if ours && params["frame"].get("parentId").is_none() {
                    (state.list, state.wants_file) = (None, false);
                }
            }
            "Target.attachedToTarget" => {
                let inner = params["sessionId"].as_str().unwrap_or_default().to_owned();
                if params["targetInfo"]["type"] == "iframe" {
                    let frame = params["targetInfo"]["targetId"].as_str().unwrap_or_default().to_owned();
                    self.watch_frames(&inner);
                    self.link.tell(Some(&inner), "DOM.enable", json!({}));
                    self.state().frames.insert(frame, inner);
                }
            }
            "Target.detachedFromTarget" => {
                let gone = params["sessionId"].as_str().unwrap_or_default();
                let mut state = self.state();
                state.frames.retain(|_, session| session != gone);
                state.worlds.retain(|(of, _), _| of != gone);
            }
            "Target.targetCreated" | "Target.targetInfoChanged" => {
                let info = &params["targetInfo"];
                let is_new = self.state().list(info);
                let opener = info["openerId"].as_str().unwrap_or_default();
                if is_new && !opener.is_empty() && opener == self.state().tab.target {
                    let target = info["targetId"].as_str().unwrap_or_default().to_owned();
                    self.state().own.insert(target.clone());
                    // The page has opened another, which now lies over it.
                    let inner = self.clone();
                    tokio::spawn(async move { inner.go_to(&target).await });
                }
            }
            "Target.targetDestroyed" | "Target.targetCrashed" => {
                let target = params["targetId"].as_str().unwrap_or_default().to_owned();
                let next = {
                    let mut state = self.state();
                    state.tabs.retain(|tab| tab.target != target);
                    state.own.remove(&target);
                    let was_here = state.tab.target == target;
                    let next = state.tabs.iter().find(|tab| state.own.contains(&tab.target));
                    let next = next.map(|tab| tab.target.clone());
                    if was_here && next.is_none() {
                        state.end("its tab was closed");
                    }
                    next.filter(|_| was_here)
                };
                if let Some(next) = next {
                    let inner = self.clone();
                    tokio::spawn(async move { inner.go_to(&next).await });
                }
            }
            _ => return,
        }
        self.news.notify_waiters();
    }
}

impl State {
    /// Notes a tab. `true` if it was not known.
    fn list(&mut self, info: &Value) -> bool {
        let text = |key: &str| info[key].as_str().unwrap_or_default().to_owned();
        let (target, title, address) = (text("targetId"), text("title"), text("url"));
        if info["type"] != "page" || address.starts_with("devtools://") {
            return false;
        }
        match self.tabs.iter_mut().find(|tab| tab.target == target) {
            Some(tab) => {
                (tab.title, tab.address) = (title, address);
                false
            }
            None => {
                self.tabs.push(Listed { target, title, address });
                true
            }
        }
    }

    /// No picture comes any more, and whoever waits for one hears why.
    fn end(&mut self, reason: &str) {
        self.gone = Some(reason.into());
        (self.sink, self.last) = (None, None);
    }

    fn here(&self) -> Option<&Listed> {
        self.tabs.iter().find(|tab| tab.target == self.tab.target)
    }

    /// What the picture does not show.
    fn notes(&self) -> String {
        let short = |text: &str, most: usize| -> String {
            let text = text.replace(['\n', '"', '[', ']'], " ");
            if text.chars().count() <= most { text } else { text.chars().take(most).collect::<String>() + "…" }
        };
        let mut notes = Vec::new();
        if let Some(tab) = self.here() {
            let address = if tab.address.starts_with("data:") { "a new tab" } else { &tab.address };
            notes.push(format!("Address: {}", short(address, 200)));
        }
        if self.tabs.len() > 1 {
            let tabs = self.tabs.iter().take(MOST_TABS).enumerate().map(|(n, tab)| {
                let mark = if tab.target == self.tab.target { " (this one)" } else { "" };
                format!("{} \"{}\"{mark}", n + 1, short(&tab.title, 50))
            });
            notes.push(format!("Tabs, mod and the digit goes to one: {}", tabs.collect::<Vec<_>>().join(", ")));
        }
        if let Some(address) = &self.address {
            let has =
                if address.is_empty() { "It is empty".into() } else { format!("It has \"{}\"", short(address, 200)) };
            notes.push(format!("You are in the address bar. {has}, enter goes there"));
        }
        if let Some(entries) = &self.list {
            let more = if entries.len() > MOST_ENTRIES { ", and more" } else { "" };
            let entries: Vec<_> = entries.iter().take(MOST_ENTRIES).map(|entry| short(entry, 60)).collect();
            notes.push(format!(
                "A list is open, which the picture does not show: {}{more}. Type the beginning of the entry you want, then \
                 press enter. Escape closes it",
                entries.join(" | ")
            ));
        }
        if let Some(dialog) = &self.dialog {
            let typed = if dialog.kind == "prompt" {
                format!(", the answer so far is \"{}\"", dialog.text)
            } else {
                String::new()
            };
            notes.push(format!(
                "The page asks \"{}\" and waits{typed}. Enter is OK, escape is Cancel",
                short(&dialog.question, 300)
            ));
        }
        if self.wants_file {
            notes.push("The page wants a file. That can only be chosen on the whole screen".into());
        }
        notes.join(". ") + "."
    }
}

#[async_trait]
impl Room for Page {
    async fn displays(&self) -> Result<Vec<DisplayInfo>> {
        let state = self.inner.state();
        if let Some(reason) = &state.gone {
            return Err(lost(reason));
        }
        let (w, h) = state.size;
        let (bounds, scale) = (Rect::new(0.0, 0.0, w, h), state.scale);
        Ok(vec![DisplayInfo { id: DISPLAY, name: self.inner.browser.app_name.clone(), bounds, scale, primary: true }])
    }

    async fn start_capture(&self, max_fps: u32) -> Result<mpsc::Receiver<Frame>> {
        let (sink, receiver) = FrameSink::channel();
        {
            let mut state = self.inner.state();
            if let Some(reason) = &state.gone {
                return Err(lost(reason));
            }
            state.interval = Duration::from_secs(1) / max_fps.clamp(1, 60);
            // While the page asks something it does not draw, and how it was is all there is to see.
            if state.dialog.is_some()
                && let Some(last) = &state.last
            {
                sink.push(Frame { captured_at: Instant::now(), ..last.clone() });
            } else {
                state.last = None;
            }
            state.sink = Some(sink);
        }
        if self.inner.state().dialog.is_none() {
            self.inner.call("Page.startScreencast", screencast()).await?;
            self.inner.first_picture().await?;
        }
        Ok(receiver)
    }

    async fn pause_capture(&self) {
        let session = {
            let mut state = self.inner.state();
            state.sink = None;
            state.tab.session.clone()
        };
        let _ = self.inner.link.call(Some(&session), "Page.stopScreencast", json!({})).await;
    }

    async fn input(&self, event: InputEvent) -> Result<()> {
        if let Some(reason) = &self.inner.state().gone {
            return Err(lost(reason));
        }
        let is_mouse = !matches!(event, InputEvent::Key { .. } | InputEvent::Text { .. });
        if is_mouse && self.inner.state().dialog.is_some() {
            return match event {
                InputEvent::PointerMove { .. } => Ok(()),
                _ => Err(self.inner.asks()),
            };
        }
        match event {
            InputEvent::PointerMove { to } => {
                let button = if self.inner.state().buttons & 1 != 0 { "left" } else { "none" };
                self.inner.mouse("mouseMoved", to, json!({"button": button})).await
            }
            InputEvent::Button { button, down, at, click_count } => {
                self.inner.button(button, down, at, click_count).await
            }
            InputEvent::Scroll { dx, dy } => {
                let at = self.inner.state().pointer;
                self.inner.mouse("mouseWheel", at, json!({"deltaX": dx * NOTCH, "deltaY": dy * NOTCH})).await
            }
            InputEvent::Key { key, down } => self.inner.key(&key.to_lowercase(), down).await,
            InputEvent::Text { grapheme } => self.inner.text(&grapheme).await,
        }
    }

    async fn release_all(&self) {
        let (buttons, held, at) = {
            let mut state = self.inner.state();
            state.ours.clear();
            (std::mem::take(&mut state.buttons), std::mem::take(&mut state.held), state.pointer)
        };
        let session = self.inner.state().tab.session.clone();
        for (bit, name) in [(1, "left"), (4, "middle")] {
            if buttons & bit != 0 {
                let event = json!({"type": "mouseReleased", "x": at.x, "y": at.y, "button": name, "clickCount": 1});
                let _ = self.inner.link.call(Some(&session), "Input.dispatchMouseEvent", event).await;
            }
        }
        for bit in [keys::ALT, keys::CONTROL, keys::SHIFT] {
            if held & bit != 0 {
                let (key, code, number) = keys::modifier_key(bit);
                let event = json!({"type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": number});
                let _ = self.inner.link.call(Some(&session), "Input.dispatchKeyEvent", event).await;
            }
        }
    }

    async fn window(&self) -> Option<WindowInfo> {
        self.inner.refresh().await;
        let state = self.inner.state();
        let title = state.here().map(|tab| tab.title.clone()).unwrap_or_default();
        let bounds = Some(Rect::new(0.0, 0.0, state.size.0, state.size.1));
        Some(WindowInfo { title, bounds, ..self.inner.browser.clone() })
    }

    async fn element_at(&self, at: Point) -> Option<Element> {
        if self.inner.state().dialog.is_some() {
            return None;
        }
        Some(self.inner.find(Some(at)).await?.element)
    }

    async fn focused_element(&self) -> Option<Element> {
        {
            let state = self.inner.state();
            let named = |role: &str, name: &str| {
                let (role, name) = (role.into(), name.into());
                Some(Element { role, name, bounds: None, focused: true, enabled: true, state: None })
            };
            if let Some(dialog) = &state.dialog {
                // Enter says yes to the question, so that is what is judged. What is typed may be a secret.
                let question = dialog.question.to_lowercase();
                let wants_secret = ["password", "passcode", "pin"].iter().any(|word| question.contains(word));
                let role = if dialog.kind == "prompt" && wants_secret { "password_field" } else { "button" };
                return named(role, &dialog.question);
            }
            if state.address.is_some() {
                return named("text_field", "Address and search bar");
            }
        }
        Some(self.inner.find(None).await?.element)
    }

    async fn notes(&self) -> Option<String> {
        self.inner.refresh().await;
        Some(self.inner.state().notes())
    }

    /// The user's tabs stay as they are, and so does what the agent has found.
    async fn leave(&self) {
        if self.inner.state().is_away {
            return;
        }
        self.release_all().await;
        self.inner.state().is_away = true;
        // What was on its way to another tab arrives first, or finds that it is too late.
        let _moving = self.inner.moving.lock().await;
        let (tab, is_empty) = {
            let mut state = self.inner.state();
            (state.sink, state.last, state.address, state.list) = (None, None, None, None);
            let is_empty =
                state.here().is_some_and(|tab| tab.address.starts_with("data:") || tab.address == "about:blank");
            let is_own = state.own.contains(&state.tab.target);
            (std::mem::take(&mut state.tab), is_empty && is_own && state.tabs.len() > 1)
        };
        if tab.session.is_empty() {
            return;
        }
        if is_empty {
            let _ = self.inner.link.call(None, "Target.closeTarget", json!({"targetId": tab.target})).await;
        } else {
            let _ = self.inner.link.call(Some(&tab.session), "Page.stopScreencast", json!({})).await;
            let _ = self.inner.link.call(None, "Target.detachFromTarget", json!({"sessionId": tab.session})).await;
        }
    }
}

async fn follow(inner: Weak<Inner>, mut news: mpsc::UnboundedReceiver<News>) {
    while let Some(one) = news.recv().await {
        let Some(inner) = inner.upgrade() else { return };
        inner.heard(one).await;
    }
    if let Some(inner) = inner.upgrade() {
        inner.state().end("the browser was closed, or the user has ended the connection");
        inner.news.notify_waiters();
    }
}

fn screencast() -> Value {
    json!({"format": "jpeg", "quality": 92, "everyNthFrame": 1})
}

fn decode(jpeg: &[u8]) -> Option<(Arc<[u8]>, u32, u32)> {
    use zune_jpeg::{
        JpegDecoder,
        zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions},
    };
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    let pixels = decoder.decode().ok()?;
    let (width, height) = decoder.dimensions()?;
    (pixels.len() == width * height * 4).then(|| (pixels.into(), width as u32, height as u32))
}

fn found(described: &Value, named: &Value, moved: Point) -> Found {
    let number = |key: &str| described[key].as_f64().unwrap_or_default();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let bounds = Rect::new(number("x") + moved.x, number("y") + moved.y, number("w"), number("h"));
    let element = Element {
        role: role(&text(&described["tag"]), &text(&described["type"]), &text(&named["role"]["value"])).into(),
        name: text(&named["name"]["value"]),
        bounds: Some(bounds),
        focused: described["focused"] == true,
        enabled: described["disabled"] != true,
        state: None,
    };
    let entries = described["entries"].as_array();
    let entries = entries.map(|entries| entries.iter().map(text).collect());
    Found { element, entries }
}

/// In the same words as [`crate::accessibility`].
fn role(tag: &str, kind: &str, role: &str) -> &'static str {
    match (tag, kind) {
        ("input", "password") => return "password_field",
        ("textarea", _) => return "text_area",
        ("input", "file") => return "button",
        ("iframe" | "frame", _) => return "document",
        _ => {}
    }
    match role {
        "button" | "disclosureTriangle" | "DisclosureTriangle" | "PopUpButton" | "popUpButton" => "button",
        "ToggleButton" | "toggleButton" => "toggle_button",
        "switch" => "switch",
        "link" => "link",
        "checkbox" => "check_box",
        "radio" => "radio_button",
        "textbox" | "searchbox" | "Date" | "DateTime" | "InputTime" | "TextField" => "text_field",
        "combobox" | "listbox" | "MenuListPopup" => "combo_box",
        "spinbutton" => "spin_button",
        "slider" => "slider",
        "option" | "listitem" | "MenuListOption" => "list_item",
        "menuitem" | "menuitemcheckbox" | "menuitemradio" => "menu_item",
        "menu" | "menubar" => "menu",
        "tab" => "tab",
        "treeitem" => "tree_item",
        "cell" | "gridcell" | "row" => "table_cell",
        "image" | "img" => "image",
        "heading" => "heading",
        "dialog" | "alertdialog" => "dialog",
        "StaticText" | "LabelText" | "paragraph" => "label",
        "RootWebArea" | "document" => "document",
        _ => "group",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(target: &str, title: &str, address: &str) -> Value {
        json!({"type": "page", "targetId": target, "title": title, "url": address})
    }

    #[test]
    fn the_notes_say_what_the_picture_does_not_show() {
        let mut state = State { tab: Tab { target: "b".into(), session: "s".into() }, ..State::default() };
        assert!(state.list(&tab("a", "Mail", "https://mail.example")));
        assert_eq!(state.notes(), ".", "nothing is known about this one yet");
        assert!(state.list(&tab("b", "", "data:text/html,x")) && !state.list(&tab("b", "New", "data:text/html,x")));
        assert!(!state.list(&json!({"type": "service_worker", "targetId": "c", "url": "https://x"})));
        let notes = state.notes();
        assert!(notes.contains("Address: a new tab") && notes.contains("1 \"Mail\", 2 \"New\" (this one)"), "{notes}");
        state.address = Some("exa".into());
        assert!(state.notes().contains("in the address bar. It has \"exa\""));
        state.list = Some(vec!["Free".into(), "Team".into()]);
        assert!(state.notes().contains("Free | Team. Type the beginning"));
        let dialog = |kind: &str| Dialog { question: "Delete \"it\"?".into(), kind: kind.into(), text: "x".into() };
        state.dialog = Some(dialog("confirm"));
        assert!(state.notes().contains("The page asks \"Delete  it ?\" and waits. Enter is OK"), "{}", state.notes());
        state.dialog = Some(dialog("prompt"));
        assert!(state.notes().contains("the answer so far is \"x\""));
    }

    #[test]
    fn controls_have_the_same_names_as_elsewhere() {
        assert_eq!(role("input", "password", "textbox"), "password_field");
        assert_eq!(role("input", "text", "textbox"), "text_field");
        assert_eq!(role("div", "", "button"), "button");
        assert_eq!(role("select", "select-one", "combobox"), "combo_box");
        assert_eq!(role("div", "", "generic"), "group");
        let described = json!({"tag": "button", "type": "submit", "x": 5, "y": 6, "w": 7, "h": 8, "disabled": true});
        let named = json!({"role": {"value": "button"}, "name": {"value": "Pay now"}});
        let Found { element, entries } = found(&described, &named, Point::new(100.0, 0.0));
        assert_eq!((&*element.role, &*element.name, element.enabled), ("button", "Pay now", false));
        assert_eq!((element.bounds, entries), (Some(Rect::new(105.0, 6.0, 7.0, 8.0)), None));
    }
}
