//! Promise: sending, buying and deleting need a yes. Everyday names and keys that do it unasked.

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

#[tokio::test(start_paused = true)]
async fn buttons_that_publish_buy_or_destroy_are_asked_about() {
    let mut missed = Vec::new();
    for name in [
        "Comment", // GitHub, Reddit, YouTube
        "Create pull request",
        "Confirm merge",
        "Complete booking",
        "Book now",
        "Place bid",
        "Confirm transfer",
        "Clear data", // Chrome and Firefox: every login and cookie
        "Close without Saving",
        "Discard All",
        "Overwrite",
        "Format",
    ] {
        if unasked("org.mozilla.firefox", "Page", Some(("button", name)), click(5, 5)).await {
            missed.push(name);
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

#[tokio::test(start_paused = true)]
async fn the_shortcut_that_posts_a_comment_is_asked_about() {
    let send = Say::Call("press_keys", json!({"keys": ["ctrl", "enter"]}));
    let title = "Fix the build by ada - Pull Request #3 - GitHub";
    assert!(!unasked("org.mozilla.firefox", title, Some(("text_area", "Comment body")), send).await);
}
