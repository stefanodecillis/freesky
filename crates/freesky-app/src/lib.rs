//! Joins the core and the model providers, which do not know each other.

use std::{path::PathBuf, sync::Arc};

use freesky_api::{
    Event,
    audio::AudioIo,
    config::{ModelRef, ModelSpeed, Provider},
    model::{LiveModel, ModelError, Transcriber, VisionModel},
    platform::{Platform, SecretStore},
};
use freesky_core::{Core, ModelFactory, Parts};
use tokio::sync::mpsc;

pub use freesky_core::CoreHandle;
pub use freesky_providers::{Preset, list_models, presets};

struct Models;

impl ModelFactory for Models {
    fn vision(
        &self,
        provider: &Provider,
        model: &ModelRef,
        key: Option<&str>,
        speed: ModelSpeed,
    ) -> Result<Arc<dyn VisionModel>, ModelError> {
        freesky_providers::vision(provider, model, key.map(String::from), speed)
    }

    fn live(&self, provider: &Provider, model: &ModelRef, key: Option<&str>) -> Result<Arc<dyn LiveModel>, ModelError> {
        freesky_providers::live(provider, model, key.map(String::from))
    }

    fn transcriber(
        &self,
        provider: &Provider,
        model: &ModelRef,
        key: Option<&str>,
    ) -> Result<Arc<dyn Transcriber>, ModelError> {
        freesky_providers::transcriber(provider, model, key.map(String::from))
    }
}

/// Must be called inside a tokio runtime. The core ends when every handle is dropped.
pub fn start(
    platform: Arc<dyn Platform>,
    audio: Arc<dyn AudioIo>,
    secrets: Arc<dyn SecretStore>,
    config_dir: PathBuf,
) -> (CoreHandle, mpsc::UnboundedReceiver<Event>) {
    Core::start(Parts { platform, audio, secrets, models: Arc::new(Models), config_dir })
}
