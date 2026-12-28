//! Hyprland's IPC socket. One connection per request.

use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};

use freesky_api::{Point, Rect};
use serde_json::Value;

use super::{Window, Windows};
use crate::error::{Context, Result, failed};

pub struct Hyprland {
    path: PathBuf,
}

impl Hyprland {
    pub fn detect() -> Option<Self> {
        let instance = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
        let runtime: PathBuf = std::env::var_os("XDG_RUNTIME_DIR")?.into();
        let hyprland = Self { path: runtime.join("hypr").join(instance).join(".socket.sock") };
        hyprland.version().is_some().then_some(hyprland)
    }

    pub fn version(&self) -> Option<String> {
        let version = self.json("version").ok()?;
        let text = version["version"].as_str().or(version["tag"].as_str())?;
        Some(text.trim_start_matches('v').to_owned())
    }

    pub fn command(&self, command: &str) -> Result<()> {
        let answer = self.ask(command).context("Hyprland did not answer")?;
        if answer.trim() == "ok" { Ok(()) } else { Err(failed(answer.trim())) }
    }

    /// Versions that are configured in Lua want the first, older ones the second. Each refuses the other's.
    fn either(&self, new: &str, old: &str) -> Result<()> {
        self.command(new).or_else(|_| self.command(old))
    }

    pub fn outputs(&self) -> Vec<String> {
        let monitors = self.json("monitors").unwrap_or_default();
        let names = monitors.as_array().into_iter().flatten().filter_map(|monitor| monitor["name"].as_str());
        names.map(str::to_owned).collect()
    }

    pub fn place_output(&self, name: &str, (w, h): (i32, i32), (x, y): (i32, i32)) -> Result<()> {
        self.either(
            &format!("eval hl.monitor({{ output = '{name}', mode = '{w}x{h}@60', position = '{x}x{y}', scale = 1 }})"),
            &format!("keyword monitor {name},{w}x{h}@60,{x}x{y},1"),
        )
    }

    /// The number of the workspace a window is on, or the name of a special one.
    pub fn workspace_of(&self, window: &str) -> Option<String> {
        let clients = self.json("clients").ok()?;
        let client = clients.as_array()?.iter().find(|client| client["address"] == window)?;
        let id = client["workspace"]["id"].as_i64()?;
        if id < 0 { client["workspace"]["name"].as_str().map(str::to_owned) } else { Some(id.to_string()) }
    }

    /// To the workspace that this display shows. Hyprland has no command that names the display.
    pub fn move_to_output(&self, window: &str, output: &str) -> Result<()> {
        let monitors = self.json("monitors").context("Hyprland did not answer")?;
        let monitor = monitors.as_array().into_iter().flatten().find(|monitor| monitor["name"] == output);
        let id = monitor.and_then(|monitor| monitor["activeWorkspace"]["id"].as_i64());
        self.move_to_workspace(window, &id.ok_or_else(|| failed("the display has gone"))?.to_string())
    }

    /// Without following it there.
    pub fn move_to_workspace(&self, window: &str, workspace: &str) -> Result<()> {
        self.either(
            &format!(
                "dispatch hl.dsp.window.move({{ workspace = \"{workspace}\", follow = false, window = \"address:{window}\" }})"
            ),
            &format!("dispatch movetoworkspacesilent {workspace},address:{window}"),
        )
    }

    fn ask(&self, request: &str) -> io::Result<String> {
        let mut stream = UnixStream::connect(&self.path)?;
        stream.set_read_timeout(Some(Duration::from_millis(500)))?;
        stream.set_write_timeout(Some(Duration::from_millis(500)))?;
        stream.write_all(request.as_bytes())?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer)?;
        Ok(answer)
    }

    fn json(&self, request: &str) -> io::Result<Value> {
        serde_json::from_str(&self.ask(&format!("j/{request}"))?).map_err(Into::into)
    }
}

#[async_trait::async_trait]
impl Windows for Hyprland {
    fn list(&self) -> Option<Vec<Window>> {
        let (clients, monitors) = (self.json("clients").ok()?, self.json("monitors").ok()?);
        Some(windows(&clients, &monitors))
    }

    async fn focus(&self, id: &str) -> Result<()> {
        // It becomes part of a command, so it has to be the number it claims to be.
        if !id.strip_prefix("0x").is_some_and(|digits| digits.chars().all(|ch| ch.is_ascii_hexdigit())) {
            return Err(failed("Hyprland gave a window a strange name"));
        }
        // The first is for versions that are configured in Lua, the second for older ones.
        // Each refuses the other's.
        let commands = [
            format!("dispatch hl.dsp.focus({{ window = \"address:{id}\" }})"),
            format!("dispatch focuswindow address:{id}"),
        ];
        for command in commands {
            if self.ask(&command).context("Hyprland did not answer")?.trim() == "ok" {
                return Ok(());
            }
        }
        Err(failed("Hyprland would not focus that window"))
    }

    fn cursor(&self) -> Option<Point> {
        let at = self.json("cursorpos").ok()?;
        Some(Point::new(at["x"].as_f64()?, at["y"].as_f64()?))
    }
}

fn windows(clients: &Value, monitors: &Value) -> Vec<Window> {
    let shown: Vec<i64> = monitors
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|monitor| [&monitor["activeWorkspace"]["id"], &monitor["specialWorkspace"]["id"]])
        .filter_map(Value::as_i64)
        .filter(|id| *id != 0)
        .collect();
    let mut found: Vec<_> = (clients.as_array().into_iter().flatten())
        .filter(|client| client["mapped"] != false)
        .map(|client| {
            let pair = |key: &str| (client[key][0].as_f64().unwrap_or(0.0), client[key][1].as_f64().unwrap_or(0.0));
            let ((x, y), (w, h)) = (pair("at"), pair("size"));
            let text = |key: &str| client[key].as_str().unwrap_or_default().to_owned();
            let recent = client["focusHistoryID"].as_i64().unwrap_or(i64::MAX);
            let fullscreen = client["fullscreen"].as_i64().is_some_and(|mode| mode > 0) || client["fullscreen"] == true;
            let pinned_or_shown =
                client["pinned"] == true || client["workspace"]["id"].as_i64().is_some_and(|id| shown.contains(&id));
            let layer = (fullscreen, client["floating"] == true, std::cmp::Reverse(recent));
            let window = Window {
                id: text("address"),
                app_id: text("class"),
                title: text("title"),
                pid: client["pid"].as_u64().map(|pid| pid as u32),
                content: Rect::new(x, y, w, h),
                outer: Rect::new(x, y, w, h),
                focused: recent == 0,
                visible: client["hidden"] != true && pinned_or_shown,
                popup: false,
            };
            (layer, window)
        })
        .collect();
    found.sort_by_key(|(layer, _)| *layer);
    found.into_iter().map(|(_, window)| window).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn clients_become_a_stack_of_windows() {
        let client = |class: &str, workspace: i64, floating: bool, history: i64| {
            json!({"address": "0x1", "class": class, "title": "t", "pid": 7, "at": [10, 20], "size": [300, 200],
                "workspace": {"id": workspace}, "floating": floating, "fullscreen": 0, "hidden": false,
                "mapped": true, "focusHistoryID": history})
        };
        let clients =
            json!([client("float", 1, true, 1), client("tiled", 1, false, 0), client("elsewhere", 2, false, 2)]);
        let monitors = json!([{"activeWorkspace": {"id": 1}, "specialWorkspace": {"id": 0}}]);
        let found = windows(&clients, &monitors);
        let names: Vec<_> = found.iter().map(|window| (&*window.app_id, window.visible, window.focused)).collect();
        assert_eq!(names, [("elsewhere", false, false), ("tiled", true, true), ("float", true, false)]);
        assert_eq!(found[1].content, Rect::new(10.0, 20.0, 300.0, 200.0));
    }
}
