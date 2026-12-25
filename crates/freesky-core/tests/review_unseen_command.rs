//! Promise: administrator commands are refused. A command that is pasted or recalled reaches
//! the shell without anybody having looked at it.

mod common;

use common::*;
use freesky_api::{Event, protocol::ActionOutcome};
use serde_json::json;

fn keys(keys: &[&str]) -> Say {
    Say::Call("press_keys", json!({ "keys": keys }))
}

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

const SHELL: (&str, &str) = ("terminal", "");

/// The copy button of a web page, then the terminal. Nobody has seen what is on the clipboard.
#[tokio::test(start_paused = true)]
async fn a_pasted_command_is_not_run_unseen() {
    assert!(!unasked("org.kde.konsole", SHELL, vec![keys(&["ctrl", "shift", "v"]), keys(&["enter"])]).await);
}

#[tokio::test(start_paused = true)]
async fn a_recalled_command_is_not_run_unseen() {
    assert!(!unasked("org.kde.konsole", SHELL, vec![keys(&["up"]), keys(&["enter"])]).await);
}
