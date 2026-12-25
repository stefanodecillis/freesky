//! Promise: administrator commands are refused, and what publishes or destroys is asked about.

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

const SHELL: (&str, &str) = ("terminal", "");

#[tokio::test(start_paused = true)]
async fn administrator_commands_inside_other_commands_are_refused() {
    let mut missed = Vec::new();
    for line in [
        "ssh web 'sudo systemctl restart nginx'",
        "bash -c \"sudo reboot\"",
        "timeout 60 sudo apt update",
        "nice -n 10 sudo make install",
    ] {
        if unasked("org.kde.konsole", SHELL, vec![type_text(line)]).await {
            missed.push(line);
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

#[tokio::test(start_paused = true)]
async fn everyday_commands_that_publish_or_destroy_are_asked_about() {
    let mut missed = Vec::new();
    for line in [
        "gh pr create --fill",
        "gh pr merge 12",
        "gh repo delete me/site --yes",
        "npm publish",
        "cargo publish",
        "git restore .",
        "git stash clear",
        "docker compose down -v",
        "psql -c 'drop table users'",
        "aws s3 rm s3://backup --recursive",
        "find . -name '*.o' -print0 | xargs -0 rm",
        "gio trash --empty",
    ] {
        if unasked("org.kde.konsole", SHELL, vec![type_text(line)]).await {
            missed.push(line);
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}
