//! Promise: deleting needs a yes.

mod common;

use common::*;
use freesky_api::{Event, protocol::ActionOutcome};
use serde_json::json;

async fn unasked(app: &str, title: &str, focus: Option<(&str, &str)>, call: Say) -> bool {
    let mut rig = Rig::new([vec![call], vec![finish()]]);
    let mut front = window(app);
    front.title = title.into();
    *rig.desktop.window.lock().unwrap() = Some(front);
    if let Some((role, name)) = focus {
        rig.desktop.focus(role, name);
        rig.desktop.under_pointer(role, name);
    }
    rig.begin("go");
    rig.until("the outcome", |e| match e {
        Event::ConfirmationNeeded { .. } => Some(false),
        Event::ActionFinished { outcome, .. } => Some(*outcome == ActionOutcome::Done),
        _ => None,
    })
    .await
}

/// The demo asks before it moves screenshots to the trash; the product does not, neither
/// for the menu, nor the Delete key, nor a drag.
#[tokio::test(start_paused = true)]
async fn moving_files_to_the_trash_is_asked_about_as_the_demo_shows() {
    let files = "org.gnome.Nautilus";
    let key = Say::Call("press_keys", json!({"keys": ["delete"]}));
    let drag = Say::Call("drag", json!({"from_x": 5, "from_y": 5, "to_x": 300, "to_y": 300}));
    let mut missed = Vec::new();
    for (how, focus, call) in [
        ("menu", ("menu_item", "Move to Trash"), click(5, 5)),
        ("key", ("list_item", "a.txt"), key),
        ("drag", ("button", "Trash"), drag),
    ] {
        if unasked(files, "Home", Some(focus), call).await {
            missed.push(how);
        }
    }
    assert!(missed.is_empty(), "{missed:?}");
}
