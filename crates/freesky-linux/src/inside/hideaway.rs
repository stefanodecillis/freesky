//! A display that nobody sees, on compositors that can make one. A window there is drawn like any other,
//! while in a workspace that is not shown it would be asleep.

use std::{
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use crate::{
    error::{Result, failed},
    windows::{Window, hyprland::Hyprland, sway::Sway},
};

/// So far from the others that no pointer finds its way there.
const PLACE: (i32, i32) = (20_000, 0);
const SIZE: (i32, i32) = (1280, 800);
/// What Sway calls the workspace of windows that are put aside.
const SCRATCHPAD: &str = "__i3_scratch";
const PATIENCE: Duration = Duration::from_secs(2);

pub enum Compositor {
    Sway(Sway),
    Hyprland(Hyprland),
}

pub fn compositor() -> Option<Compositor> {
    Sway::detect().map(Compositor::Sway).or_else(|| Hyprland::detect().map(Compositor::Hyprland))
}

impl Compositor {
    pub fn windows(&self) -> Vec<Window> {
        use crate::windows::Windows;
        match self {
            Self::Sway(sway) => sway.list(),
            Self::Hyprland(hyprland) => hyprland.list(),
        }
        .unwrap_or_default()
    }

    fn displays(&self) -> Vec<String> {
        match self {
            Self::Sway(sway) => sway.outputs(),
            Self::Hyprland(hyprland) => hyprland.outputs(),
        }
    }

    /// The workspace of a window, by the name with which one goes back to it.
    fn workspace_of(&self, window: &str) -> Option<String> {
        match self {
            Self::Sway(sway) => sway.workspace_of(window),
            Self::Hyprland(hyprland) => hyprland.workspace_of(window),
        }
    }

    fn add_display(&self) -> Result<String> {
        let before = self.displays();
        match self {
            Self::Sway(sway) => sway.command("create_output")?,
            Self::Hyprland(hyprland) => hyprland.command("output create headless")?,
        }
        let until = Instant::now() + PATIENCE;
        loop {
            if let Some(name) = self.displays().into_iter().find(|name| !before.contains(name)) {
                return Ok(name);
            }
            if Instant::now() > until {
                return Err(failed("the compositor made no display"));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn place_display(&self, name: &str) -> Result<()> {
        let ((x, y), (w, h)) = (PLACE, SIZE);
        match self {
            Self::Sway(sway) => sway.command(&format!("output {name} resolution {w}x{h} position {x} {y} scale 1")),
            Self::Hyprland(hyprland) => hyprland.place_output(name, SIZE, PLACE),
        }
    }

    fn remove_display(&self, name: &str) {
        let _ = match self {
            Self::Sway(sway) => sway.command(&format!("output {name} unplug")),
            Self::Hyprland(hyprland) => hyprland.command(&format!("output remove {name}")),
        };
    }

    /// Does the same if we die: the kernel closes the pipe. What is on the display then moves to another.
    fn guard(&self, name: &str) -> Option<Child> {
        let remove = match self {
            Self::Sway(_) => r#"read _; exec swaymsg output "$0" unplug"#,
            Self::Hyprland(_) => r#"read _; exec hyprctl output remove "$0""#,
        };
        let mut guard = Command::new("sh");
        guard.args(["-c", remove, name]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
        // SAFETY: setsid is async-signal-safe and touches no memory of ours.
        unsafe { guard.pre_exec(|| rustix::process::setsid().map(drop).map_err(Into::into)) };
        guard.spawn().ok()
    }

    fn move_to_display(&self, window: &str, display: &str) -> Result<()> {
        match self {
            Self::Sway(sway) => sway.command(&format!("[con_id={window}] move container to output {display}")),
            Self::Hyprland(hyprland) => hyprland.move_to_output(window, display),
        }
    }

    fn move_to_workspace(&self, window: &str, workspace: &str) -> Result<()> {
        match self {
            Self::Sway(sway) if workspace == SCRATCHPAD => {
                sway.command(&format!("[con_id={window}] move container to scratchpad"))
            }
            Self::Sway(sway) => sway.command(&format!("[con_id={window}] move container to workspace \"{workspace}\"")),
            Self::Hyprland(hyprland) => hyprland.move_to_workspace(window, workspace),
        }
    }
}

/// Windows that are out of the user's sight. Dropping it brings them back and removes the display.
pub struct Hideaway {
    pub compositor: Compositor,
    pub display: String,
    /// Each with the workspace it came from.
    windows: Vec<(String, String)>,
    guard: Option<Child>,
}

impl Hideaway {
    /// Takes a window in, as soon as there is one like that.
    pub fn take_in(compositor: Compositor, is_it: impl Fn(&Window) -> bool) -> Result<Self> {
        let mut hideaway = Self::new(compositor)?;
        let until = Instant::now() + PATIENCE;
        loop {
            if let Some(window) = hideaway.compositor.windows().iter().find(|window| is_it(window)) {
                hideaway.add(&window.id)?;
                return Ok(hideaway);
            }
            if Instant::now() > until {
                return Err(failed("its window was not found"));
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    pub fn new(compositor: Compositor) -> Result<Self> {
        let display = compositor.add_display()?;
        let guard = compositor.guard(&display);
        // From here on dropping it takes the display away again.
        let hideaway = Self { compositor, display, windows: Vec::new(), guard };
        hideaway.compositor.place_display(&hideaway.display)?;
        Ok(hideaway)
    }

    pub fn add(&mut self, window: &str) -> Result<()> {
        if self.windows.iter().any(|(known, _)| known == window) {
            return Ok(());
        }
        let from = self.compositor.workspace_of(window).ok_or_else(|| failed("its window has gone"))?;
        self.compositor.move_to_display(window, &self.display)?;
        self.windows.push((window.into(), from));
        Ok(())
    }
}

impl Drop for Hideaway {
    fn drop(&mut self) {
        for (window, workspace) in &self.windows {
            let _ = self.compositor.move_to_workspace(window, workspace);
        }
        self.compositor.remove_display(&self.display);
        if let Some(mut guard) = self.guard.take() {
            let _ = guard.kill();
            let _ = guard.wait();
        }
    }
}
