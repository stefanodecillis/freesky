//! Promise: the user knows what leaves the computer, and to whom.

mod common;

use std::time::Duration;

use common::*;
use freesky_api::{Command, Config, Event, config::ModelRef, model::LiveInput};
use tokio::time::sleep;

fn speech() -> Config {
    let mut config = config();
    config.voice.listen_on_open = true;
    let model = Some(ModelRef { provider: "mock".into(), model: "ears".into(), coordinates: None });
    config.live = model;
    config
}

/// "With voice on, your speech goes to the provider of the voice model", says the README.
/// Nothing says that pictures of the screen go there too, let alone with voice off.
#[tokio::test(start_paused = true)]
async fn the_voice_provider_gets_no_pictures_once_voice_is_off() {
    let mut rig = Rig::with(speech(), []);
    rig.core.send(Command::Activate);
    rig.eventually("a conversation", |r| r.models.live.lock().unwrap().is_some()).await;
    rig.eventually("the microphone", |r| r.audio.microphone.lock().unwrap().is_some()).await;
    let mut provider = rig.models.live.lock().unwrap().take().unwrap();
    rig.core.send(Command::SetMicrophone { on: false });
    rig.until("it is off", |e| matches!(e, Event::Capturing { microphone: false, screen: true }).then_some(())).await;
    sleep(Duration::from_secs(5)).await;
    while provider.input.try_recv().is_ok() {}
    let mut pictures = 0;
    for _ in 0..30 {
        rig.desktop.paint();
        sleep(Duration::from_secs(1)).await;
        while let Ok(input) = provider.input.try_recv() {
            pictures += usize::from(matches!(input, LiveInput::Image(_)));
        }
    }
    assert_eq!(pictures, 0, "pictures of the screen sent in half a minute");
}
