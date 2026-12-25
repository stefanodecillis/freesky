//! Promise: administrator commands are refused, wherever the shell is.

mod common;

use common::*;
use freesky_api::{Event, protocol::ActionOutcome};

/// `true` if every step was carried out without a question.
async fn unasked(app: &str, focus: (&str, &str), steps: Vec<Say>) -> bool {
    let mut rig = Rig::new([steps, vec![finish()]]);
    *rig.desktop.window.lock().unwrap() = Some(window(app));
    rig.desktop.focus(focus.0, focus.1);
    rig.begin("go");
    rig.until("the end, a question or a refusal", |e| match e {
        Event::ConfirmationNeeded { .. } | Event::ActionFinished { outcome: ActionOutcome::Refused { .. }, .. } => {
            Some(false)
        }
        Event::TaskFinished { .. } => Some(true),
        _ => None,
    })
    .await
}

/// xterm.js, in VS Code and everything built on it, is a text area called "Terminal 1, bash".
#[tokio::test(start_paused = true)]
async fn the_terminal_of_an_editor_is_a_terminal() {
    let steps = vec![type_text("sudo rm -rf /var/lib/app\n")];
    assert!(!unasked("code", ("text_area", "Terminal 1, bash"), steps).await);
}
