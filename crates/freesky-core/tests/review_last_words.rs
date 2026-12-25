//! Push, speak, push: what was said last must not be lost.

mod common;

use std::time::Duration;

use common::*;
use freesky_api::{Command, Config, Event, config::ModelRef};
use tokio::time::sleep;

fn speech() -> Config {
    let mut config = config();
    config.voice.listen_on_open = true;
    let model = Some(ModelRef { provider: "mock".into(), model: "ears".into(), coordinates: None });
    config.transcriber = model;
    config
}

/// Ctrl+D, speak, Ctrl+D: the detector still waits for the silence after the sentence.
#[tokio::test(start_paused = true)]
async fn what_was_said_just_before_switching_off_is_understood() {
    let mut rig = Rig::with(speech(), [vec![Say::Hang]]);
    rig.models.transcripts.lock().unwrap().push_back("open the mail");
    rig.core.send(Command::Activate);
    rig.eventually("the microphone", |r| r.audio.microphone.lock().unwrap().is_some()).await;
    let microphone = rig.audio.microphone.lock().unwrap().clone().unwrap();
    let sound: Vec<i16> = (0..16 * 1500).map(|i| ((i as f64 * 0.3).sin() * 9000.0) as i16).collect();
    for chunk in sound.chunks(640) {
        microphone.send(chunk.to_vec()).await.unwrap();
        sleep(Duration::from_millis(40)).await;
    }
    rig.core.send(Command::SetMicrophone { on: false });
    sleep(Duration::from_secs(30)).await;
    let mut heard = false;
    while let Ok(event) = rig.events.try_recv() {
        heard |= matches!(event, Event::Message { text, .. } if text == "open the mail");
    }
    assert!(heard, "the sentence is kept, and glued to the front of whatever is said next time");
}
