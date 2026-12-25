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

/// When the desktop does not say which window is active, text is judged as a command line.
/// "Su" begins sentences in Italian and Spanish, and is refused as an administrator command.
#[tokio::test(start_paused = true)]
async fn prose_is_not_a_command_line() {
    let mut alarms = Vec::new();
    for text in ["Su richiesta del cliente, allego il preventivo.", "Su pedido ha sido enviado.", "Mail me the report."]
    {
        let mut rig = Rig::new([vec![type_text(text)], vec![finish()]]);
        *rig.desktop.window.lock().unwrap() = None;
        rig.desktop.focus("text_area", "Document");
        alarms.extend(alarm(&mut rig).await.map(|message| (text, message)));
    }
    assert!(alarms.is_empty(), "{alarms:#?}");
}
