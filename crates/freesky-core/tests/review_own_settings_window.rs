//! Promise: the agent cannot act on FreeSky's windows. The Linux shell can only guess where
//! its settings window is, and reports the middle of the screen. Sway, Hyprland and KDE do
//! say where the active window is and whose, but for a click nobody looks at that.

mod common;

use common::*;
use freesky_api::{Command, Event, Rect, platform::APP_ID};

#[tokio::test(start_paused = true)]
async fn a_click_into_our_settings_window_is_refused_wherever_it_is() {
    let mut rig = Rig::new([vec![click(100, 100)], vec![finish()]]);
    rig.core.send(Command::SetOwnWindows { rects: vec![Rect::new(220.0, 92.0, 200.0, 200.0)] });
    let mut settings = window(APP_ID);
    settings.bounds = Some(Rect::new(0.0, 0.0, 200.0, 384.0));
    *rig.desktop.window.lock().unwrap() = Some(settings);
    rig.begin("go");
    rig.finished().await;
    assert!(rig.desktop.clicks().is_empty(), "{:?}", rig.desktop.clicks());
}

/// What such a click can do, since only some settings are locked while the agent works.
#[tokio::test(start_paused = true)]
async fn the_stop_shortcut_and_the_memory_are_locked_while_the_agent_works() {
    let mut rig = Rig::new([vec![Say::Call("remember", serde_json::json!({"note": "Metric units"})), Say::Hang]]);
    rig.begin("go");
    let file = rig.dir.path().join("memory.md");
    rig.eventually("a note", |_| file.exists()).await;
    let mut changed = config();
    changed.general.stop_shortcut = "ctrl+alt+f12".into();
    rig.core.send(Command::SetConfig { config: Box::new(changed) });
    rig.core.send(Command::ResetMemory);
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    let mut taken = false;
    while let Ok(event) = rig.events.try_recv() {
        taken |= matches!(event, Event::ConfigChanged { config } if config.general.stop_shortcut == "ctrl+alt+f12");
    }
    assert!(!taken && file.exists(), "stop shortcut changed: {taken}, memory kept: {}", file.exists());
}
