//! Sway's IPC socket.

use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::Mutex,
    time::Duration,
};

use freesky_api::Rect;
use serde_json::Value;

use super::{Window, Windows};
use crate::error::{Context, Result, failed};

const RUN_COMMAND: u32 = 0;
const GET_OUTPUTS: u32 = 3;
const GET_TREE: u32 = 4;
const GET_VERSION: u32 = 7;
const GET_SEATS: u32 = 101;

pub struct Sway {
    path: PathBuf,
    stream: Mutex<Option<UnixStream>>,
}

impl Sway {
    pub fn detect() -> Option<Self> {
        let sway = Self { path: std::env::var_os("SWAYSOCK")?.into(), stream: Mutex::default() };
        sway.version().is_some().then_some(sway)
    }

    pub fn version(&self) -> Option<String> {
        let version = self.ask(GET_VERSION, "").ok()?;
        Some(format!("{}.{}", version["major"], version["minor"]))
    }

    pub fn command(&self, command: &str) -> Result<()> {
        let answer = self.ask(RUN_COMMAND, command).context("Sway did not answer")?;
        match answer[0]["success"].as_bool() {
            Some(true) => Ok(()),
            _ => Err(failed(answer[0]["error"].as_str().unwrap_or("Sway refused it"))),
        }
    }

    pub fn outputs(&self) -> Vec<String> {
        let outputs = self.ask(GET_OUTPUTS, "").unwrap_or_default();
        let names = outputs.as_array().into_iter().flatten().filter_map(|output| output["name"].as_str());
        names.map(str::to_owned).collect()
    }

    pub fn workspace_of(&self, window: &str) -> Option<String> {
        workspace_of(&self.ask(GET_TREE, "").ok()?, window, None)
    }

    /// Dialogs float, for Sway knows which window they belong to.
    pub fn is_floating(&self, window: &str) -> bool {
        let tree = self.ask(GET_TREE, "").unwrap_or_default();
        find(&tree, window).is_some_and(|node| node["type"] == "floating_con")
    }

    pub fn seats(&self) -> Vec<String> {
        let seats = self.ask(GET_SEATS, "").unwrap_or_default();
        let names = seats.as_array().into_iter().flatten().filter_map(|seat| seat["name"].as_str());
        names.map(str::to_owned).collect()
    }

    /// The window that gets what this seat types.
    pub fn focus_of(&self, seat: &str) -> Option<String> {
        let seats = self.ask(GET_SEATS, "").ok()?;
        let seat = seats.as_array()?.iter().find(|one| one["name"] == seat)?;
        seat["focus"].as_u64().map(|id| id.to_string())
    }

    fn ask(&self, kind: u32, payload: &str) -> io::Result<Value> {
        let mut stream = self.stream.lock().unwrap();
        // A second attempt covers a socket that went away while nobody was asking.
        let answer = match self.exchange(&mut stream, kind, payload) {
            Err(error) if error.kind() != io::ErrorKind::WouldBlock => {
                *stream = None;
                self.exchange(&mut stream, kind, payload)
            }
            other => other,
        };
        if answer.is_err() {
            *stream = None;
        }
        serde_json::from_slice(&answer?).map_err(Into::into)
    }

    fn exchange(&self, slot: &mut Option<UnixStream>, kind: u32, payload: &str) -> io::Result<Vec<u8>> {
        if slot.is_none() {
            let stream = UnixStream::connect(&self.path)?;
            stream.set_read_timeout(Some(Duration::from_millis(500)))?;
            stream.set_write_timeout(Some(Duration::from_millis(500)))?;
            *slot = Some(stream);
        }
        let stream = slot.as_mut().expect("just connected");
        let mut message = b"i3-ipc".to_vec();
        message.extend((payload.len() as u32).to_ne_bytes());
        message.extend(kind.to_ne_bytes());
        message.extend(payload.as_bytes());
        stream.write_all(&message)?;
        let mut header = [0; 14];
        stream.read_exact(&mut header)?;
        let length = u32::from_ne_bytes(header[6..10].try_into().expect("four bytes"));
        let mut answer = vec![0; length as usize];
        stream.read_exact(&mut answer)?;
        Ok(answer)
    }
}

#[async_trait::async_trait]
impl Windows for Sway {
    fn list(&self) -> Option<Vec<Window>> {
        let mut windows = Vec::new();
        collect(&self.ask(GET_TREE, "").ok()?, &mut windows);
        windows.sort_by_key(|(layer, _)| *layer);
        Some(windows.into_iter().map(|(_, window)| window).collect())
    }

    async fn focus(&self, id: &str) -> Result<()> {
        let answer = self.ask(RUN_COMMAND, &format!("[con_id={id}] focus")).context("Sway did not answer")?;
        match answer[0]["success"].as_bool() {
            Some(true) => Ok(()),
            _ => Err(failed("Sway would not focus that window")),
        }
    }
}

fn find<'a>(node: &'a Value, window: &str) -> Option<&'a Value> {
    if node["id"].as_u64().is_some_and(|id| window.parse() == Ok(id)) {
        return Some(node);
    }
    let children = ["nodes", "floating_nodes"].into_iter().filter_map(|key| node[key].as_array()).flatten();
    children.into_iter().find_map(|child| find(child, window))
}

fn workspace_of(node: &Value, window: &str, within: Option<&str>) -> Option<String> {
    let within = if node["type"] == "workspace" { node["name"].as_str() } else { within };
    if node["id"].as_u64().is_some_and(|id| window.parse() == Ok(id)) {
        return within.map(str::to_owned);
    }
    let children = ["nodes", "floating_nodes"].into_iter().filter_map(|key| node[key].as_array()).flatten();
    children.into_iter().find_map(|child| workspace_of(child, window, within))
}

/// Tiled windows are at the bottom, then floating ones, then anything fullscreen.
fn collect(node: &Value, windows: &mut Vec<(u8, Window)>) {
    let kind = node["type"].as_str().unwrap_or_default();
    let children = || ["nodes", "floating_nodes"].into_iter().flat_map(|key| node[key].as_array()).flatten();
    if matches!(kind, "con" | "floating_con") && node["pid"].is_u64() {
        let layer = match (node["fullscreen_mode"].as_u64(), kind) {
            (Some(1..), _) => 2,
            (_, "floating_con") => 1,
            _ => 0,
        };
        windows.push((layer, window(node)));
    }
    for child in children() {
        let before = windows.len();
        collect(child, windows);
        // A split inside a floating container floats as well.
        if kind == "floating_con" {
            windows[before..].iter_mut().for_each(|(layer, _)| *layer = (*layer).max(1));
        }
    }
}

fn window(node: &Value) -> Window {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let app_id = match node["app_id"].as_str() {
        Some(app_id) => app_id.to_owned(),
        None => text(&node["window_properties"]["class"]),
    };
    let outer = rect(&node["rect"]);
    let inner = rect(&node["window_rect"]);
    let content = if inner.w > 0.0 { Rect { x: outer.x + inner.x, y: outer.y + inner.y, ..inner } } else { outer };
    let title_bar = rect(&node["deco_rect"]).h;
    Window {
        id: node["id"].to_string(),
        app_id,
        title: text(&node["name"]),
        pid: node["pid"].as_u64().map(|pid| pid as u32),
        content,
        outer: Rect::new(outer.x, outer.y - title_bar, outer.w, outer.h + title_bar),
        focused: node["focused"] == true,
        visible: node["visible"] == true,
        // Sway keeps quiet about these.
        popup: false,
    }
}

fn rect(value: &Value) -> Rect {
    let number = |key: &str| value[key].as_f64().unwrap_or_default();
    Rect::new(number("x"), number("y"), number("width"), number("height"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_tree_becomes_a_stack_of_windows() {
        let con = |kind: &str, app: &str, fullscreen: u8| {
            json!({"type": kind, "id": 5, "pid": 42, "app_id": app, "name": "Title", "focused": app == "tiled",
                "visible": true, "fullscreen_mode": fullscreen, "nodes": [], "floating_nodes": [],
                "rect": {"x": 10, "y": 40, "width": 200, "height": 100},
                "window_rect": {"x": 2, "y": 0, "width": 196, "height": 98},
                "deco_rect": {"x": 0, "y": 0, "width": 200, "height": 20}})
        };
        let mut x11 = con("con", "", 0);
        x11["app_id"] = Value::Null;
        x11["window_properties"] = json!({"class": "XTerm"});
        let group = json!({"type": "floating_con", "nodes": [con("con", "grouped", 0)], "floating_nodes": []});
        let tree = json!({"type": "root", "nodes": [{"type": "workspace",
            "nodes": [con("con", "full", 1), con("con", "tiled", 0), x11],
            "floating_nodes": [con("floating_con", "floating", 0), group]}]});
        let mut found = Vec::new();
        collect(&tree, &mut found);
        found.sort_by_key(|(layer, _)| *layer);
        let names: Vec<_> = found.iter().map(|(_, window)| window.app_id.as_str()).collect();
        assert_eq!(names, ["tiled", "XTerm", "floating", "grouped", "full"]);
        let tiled = &found[0].1;
        assert_eq!(tiled.content, Rect::new(12.0, 40.0, 196.0, 98.0));
        assert_eq!(tiled.outer, Rect::new(10.0, 20.0, 200.0, 120.0));
        assert!(tiled.focused && tiled.pid == Some(42));
    }
}
