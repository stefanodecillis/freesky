//! People who are asked too often stop reading. Everyday steps that raise a false alarm.

mod common;

use common::*;
use freesky_api::{Event, protocol::ActionOutcome};

async fn alarm(rig: &mut Rig) -> Option<String> {
    rig.begin("go");
    rig.until("the outcome", |e| match e {
        Event::ConfirmationNeeded { message, .. } => Some(Some(message.clone())),
        Event::ActionFinished { outcome: ActionOutcome::Refused { message }, .. } => Some(Some(message.clone())),
        Event::ActionFinished { .. } => Some(None),
        _ => None,
    })
    .await
}

#[tokio::test(start_paused = true)]
async fn following_a_link_or_arranging_a_drawing_is_harmless() {
    let mut alarms = Vec::new();
    for (role, name) in [
        ("link", "Buy iPhone 17 Pro - Apple"),
        ("link", "Pay your bill online | Help"),
        ("link", "Delete your Google Account - Google Account Help"),
        ("link", "Send money abroad | Wise"),
        ("menu_item", "Send to back"),
        ("menu_item", "Send backward"),
        ("button", "Cancella ricerca"),
        ("button", "Effacer la recherche"),
        ("button", "Suche löschen"),
        ("item", "Send invoice to Ada"), // What macOS calls a row or a cell.
    ] {
        let mut rig = Rig::new([vec![click(5, 5)], vec![finish()]]);
        rig.desktop.under_pointer(role, name);
        alarms.extend(alarm(&mut rig).await.map(|_| name));
    }
    assert!(alarms.is_empty(), "{alarms:#?}");
}

/// A line break in a document whose title happens to contain the name of a chat program.
#[tokio::test(start_paused = true)]
async fn a_line_break_in_a_document_is_not_a_message() {
    let mut rig = Rig::new([vec![type_text("Agenda\nBudget")], vec![finish()]]);
    let mut front = window("org.mozilla.firefox");
    front.title = "Teams planning - Google Docs".into();
    *rig.desktop.window.lock().unwrap() = Some(front);
    rig.desktop.focus("document", "");
    assert_eq!(alarm(&mut rig).await, None);
}
