//! Joins the core and the model providers, which do not know each other.

use std::{path::PathBuf, sync::Arc};

use freesky_api::{
    Event,
    audio::AudioIo,
    config::{ModelRef, ModelSpeed, Provider},
    model::{LiveModel, ModelError, ModelInfo, Purpose, Transcriber, VisionModel},
    platform::{Platform, SecretStore},
};
use freesky_core::{Core, ModelFactory, Parts, Services, SignedIn};
use freesky_telemetry::{Environment, Options, Recorder};
use tokio::sync::mpsc;

pub use freesky_core::CoreHandle;
pub use freesky_providers::{Preset, presets};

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

#[async_trait::async_trait]
impl Services for Models {
    fn service(&self, id: &str) -> Option<Provider> {
        freesky_providers::service(id)
    }

    fn name(&self, id: &str) -> String {
        if id == freesky_providers::CHATGPT {
            return "ChatGPT".into();
        }
        presets().iter().find(|preset| preset.id == id).map_or(id, |preset| preset.name).into()
    }

    async fn find_server(&self, address: &str, key: Option<&str>) -> Result<Provider, ModelError> {
        freesky_providers::find_server(address, key).await
    }

    async fn models(&self, provider: &Provider, key: Option<&str>) -> Result<Vec<ModelInfo>, ModelError> {
        freesky_providers::list_models(provider, key.map(String::from)).await
    }

    fn best(&self, models: &[ModelInfo], purpose: Purpose) -> Option<String> {
        freesky_providers::best_for(models, purpose).map(|model| model.id.clone())
    }

    fn new_host(&self) -> Result<String, ModelError> {
        freesky_providers::new_host()
    }

    async fn sign_in(
        &self,
        service: &str,
        host: &str,
        registration: Option<&str>,
        open: Box<dyn FnOnce(String) + Send>,
    ) -> Result<SignedIn, ModelError> {
        let signed_in = match service {
            freesky_providers::CHATGPT => freesky_providers::chatgpt(host, registration, open).await?,
            "openrouter" => freesky_providers::openrouter(open).await?,
            _ => return Err(ModelError::BadRequest("it needs a key".into())),
        };
        Ok(SignedIn { secret: signed_in.secret, registration: signed_in.registration })
    }

    async fn usable_key(&self, secret: &str) -> Result<(String, Option<String>), ModelError> {
        freesky_providers::usable_key(secret).await
    }

    async fn sign_out(&self, secret: &str) -> Result<(), ModelError> {
        freesky_providers::sign_out(secret).await
    }
}

/// Must be called inside a tokio runtime. The core ends when every handle is dropped.
///
/// `data_dir` is for what is too large for the folder of the settings.
///
/// `version` is for the applications that people use, see [`freesky_telemetry::Options::version`].
pub fn start(
    platform: Arc<dyn Platform>,
    audio: Arc<dyn AudioIo>,
    secrets: Arc<dyn SecretStore>,
    config_dir: PathBuf,
    data_dir: PathBuf,
    version: Option<String>,
) -> (CoreHandle, mpsc::UnboundedReceiver<Event>) {
    let (models, services) = (Arc::new(Models), Arc::new(Models));
    let telemetry = Recorder::start(Options {
        dir: config_dir.clone(),
        version,
        platform: platform.clone(),
        environment: Environment::read(),
    });
    let speech = freesky_speech::start(data_dir.join("speech"));
    Core::start(Parts { platform, audio, secrets, models, services, speech, config_dir, telemetry })
}
