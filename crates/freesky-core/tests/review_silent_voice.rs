//! Promise: a slow or broken provider leaves the user with a clear message.

mod common;

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use common::*;
use freesky_api::{
    Command, Event,
    config::{ModelRef, ModelSpeed, Provider},
    model::*,
};
use freesky_core::{Core, ModelFactory, Parts};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

struct Deaf;

#[async_trait]
impl LiveModel for Deaf {
    fn input_rate(&self) -> u32 {
        16_000
    }
    fn output_rate(&self) -> u32 {
        24_000
    }
    fn max_image_fps(&self) -> f32 {
        0.0
    }
    /// The server took the connection and says nothing, as in `recv_json` of both adapters.
    async fn connect(&self, _: LiveSetup, _: CancellationToken) -> Result<LiveSession, ModelError> {
        std::future::pending().await
    }
}

impl ModelFactory for Deaf {
    fn vision(
        &self,
        _: &Provider,
        _: &ModelRef,
        _: Option<&str>,
        _: ModelSpeed,
    ) -> Result<Arc<dyn VisionModel>, ModelError> {
        Err(ModelError::Cancelled)
    }
    fn live(&self, _: &Provider, _: &ModelRef, _: Option<&str>) -> Result<Arc<dyn LiveModel>, ModelError> {
        Ok(Arc::new(Deaf))
    }
    fn transcriber(&self, _: &Provider, _: &ModelRef, _: Option<&str>) -> Result<Arc<dyn Transcriber>, ModelError> {
        Err(ModelError::Cancelled)
    }
}

#[tokio::test(start_paused = true)]
async fn a_conversation_that_never_opens_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = config();
    config.live = Some(ModelRef { provider: "mock".into(), model: "ears".into(), coordinates: None });
    std::fs::write(dir.path().join("config.toml"), toml::to_string(&config).unwrap()).unwrap();
    let (core, mut events) = Core::start(Parts {
        platform: Desktop::new(),
        audio: Arc::new(Audio::default()),
        secrets: Arc::new(Secrets::default()),
        models: Arc::new(Deaf),
        config_dir: dir.path().into(),
    });
    core.send(Command::Activate);
    core.send(Command::SetMicrophone { on: true });
    let told = timeout(Duration::from_secs(600), async {
        while let Some(event) = events.recv().await {
            if matches!(event, Event::Problem { .. }) {
                return;
            }
        }
    });
    assert!(told.await.is_ok(), "ten minutes with the microphone on and nobody listening, and not a word");
}
