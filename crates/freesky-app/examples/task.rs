//! Gives the real agent one task on the real desktop, without a window, and prints
//! what happened as JSON lines. Used by `tests/tasks`.
//!
//!     task <config dir> [--approve] [--correct <seconds> <text>] [--limit <seconds>] <task>
//!
//! With `--listen` the task is spoken: the microphone is switched on instead, and it also has to hear
//! the answer to a question about a step.
//!
//! Typed text and pictures are left out of the output.

#[cfg(target_os = "linux")]
#[tokio::main]
async fn main() {
    use std::{sync::Arc, time::Duration};

    use freesky_api::{Action, Command, Event, SessionState, platform::APP_ID, protocol::Speaker};
    use freesky_linux::{Keyring, LinuxAudio, LinuxPlatform};
    use serde_json::json;
    use tokio::time::{Instant, sleep_until, timeout, timeout_at};

    let mut args = std::env::args().skip(1);
    let directory = args.next().expect("the config directory is missing");
    let (mut approve, mut listen, mut correction, mut limit, mut task) = (false, false, None, 60, None);
    while let Some(arg) = args.next() {
        let mut value = || args.next().expect("a value is missing");
        match arg.as_str() {
            "--approve" => approve = true,
            "--listen" => listen = true,
            "--limit" => limit = value().parse().expect("seconds"),
            "--correct" => correction = Some((value().parse::<f64>().expect("seconds"), value())),
            _ => task = Some(arg),
        }
    }

    let platform = Arc::new(LinuxPlatform::connect(APP_ID).await.unwrap_or_else(|error| panic!("{error}")));
    let begun = Instant::now();
    let say = |value: serde_json::Value| {
        println!("{}", json!({"ms": begun.elapsed().as_millis() as u64, "event": value}));
    };
    say(json!({"capabilities": freesky_api::platform::Platform::capabilities(&*platform)}));
    let (core, mut events) =
        freesky_app::start(platform, Arc::new(LinuxAudio::default()), Arc::new(Keyring), directory.into());
    core.send(Command::Activate);
    if listen {
        core.send(Command::SetMicrophone { on: true });
    } else {
        core.send(Command::Instruct { text: task.expect("the task is missing") });
    }

    let correct_at = begun + Duration::from_secs_f64(correction.as_ref().map_or(1e6, |c| c.0));
    let (mut worked, mut outcome) = (false, "time ran out");
    let _ = timeout(Duration::from_secs(limit), async {
        loop {
            let event = tokio::select! {
                () = sleep_until(correct_at), if correction.is_some() => {
                    let (_, text) = correction.take().expect("checked");
                    say(json!({"correction": text}));
                    core.send(Command::Instruct { text });
                    continue;
                }
                event = events.recv() => event.expect("the core ended"),
            };
            match event {
                Event::ActionStarted { action, summary, .. } => {
                    let action = match action {
                        Action::Type { text } => json!({"type": "type", "characters": text.chars().count()}),
                        other => json!(other),
                    };
                    say(json!({"action": action, "summary": summary}));
                }
                Event::ActionFinished { outcome, .. } => say(json!({"outcome": outcome})),
                Event::Message { speaker: Speaker::Agent, text, done: true, .. } => say(json!({"says": text})),
                Event::Message { speaker: Speaker::User, text, done: true, .. } if listen => {
                    say(json!({"heard": text}))
                }
                Event::Capturing { screen, microphone } => say(json!({"screen": screen, "microphone": microphone})),
                Event::ConfirmationNeeded { id, message, risk } => {
                    say(json!({"asks": message, "risk": risk}));
                    if !listen {
                        core.send(Command::Answer { id, approve });
                    }
                }
                Event::StayAwake { on } => say(json!({"awake": on})),
                Event::Question { text } => say(json!({"question": text})),
                Event::Transcribed { speech_ms, characters, took_ms } => {
                    say(json!({"written_ms": took_ms, "speech_ms": speech_ms, "characters": characters}));
                }
                Event::Problem { message, hint } => say(json!({"problem": message, "hint": hint})),
                Event::TaskFinished { summary, note, answer, usage } => {
                    say(json!({"finished": summary, "note": note, "answer": answer, "usage": usage}));
                    if correction.is_none() {
                        outcome = "finished";
                        return;
                    }
                }
                Event::State { state } => {
                    say(json!({"state": state}));
                    worked |= state == SessionState::Executing;
                    // Refused by the user, or waiting for an answer nobody will give.
                    if worked && state == SessionState::Listening && correction.is_none() {
                        // The microphone never stops reporting how loud it is.
                        let soon = Instant::now() + Duration::from_millis(300);
                        while let Ok(Some(event)) = timeout_at(soon, events.recv()).await {
                            if let Event::TaskFinished { summary, note, answer, usage } = event {
                                say(json!({"finished": summary, "note": note, "answer": answer, "usage": usage}));
                            }
                        }
                        outcome = "ended";
                        return;
                    }
                }
                _ => {}
            }
        }
    })
    .await;
    core.send(Command::Deactivate);
    say(json!({"end": outcome}));
    // Lets the desktop take back what was still held.
    tokio::time::sleep(Duration::from_millis(200)).await;
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("This example drives a Linux desktop.");
}
