//! Model provider adapters for FreeSky.
//!
//! Implements [`VisionModel`], [`LiveModel`] and [`Transcriber`] for the
//! OpenAI Responses, OpenAI Chat Completions, Anthropic Messages and Gemini APIs.

use std::sync::Arc;

use freesky_api::{
    config::{ApiStyle, ModelRef, ModelSpeed, Provider},
    model::{LiveModel, ModelError, Transcriber, VisionModel},
};

mod accounts;
mod anthropic;
mod gemini;
mod gemini_live;
mod http;
mod models;
mod openai;
mod openai_chat;
mod openai_live;
mod params;
mod presets;
mod sse;
mod transcriber;
mod ws;

pub use accounts::{OTHER_ACCOUNT, SignedIn, chatgpt, new_host, openrouter, sign_out, usable_key};
pub use models::{CHATGPT, best_for, find_server, known_models, list_models, service};
pub use presets::{Preset, presets};

pub fn vision(
    provider: &Provider,
    model: &ModelRef,
    key: Option<String>,
    speed: ModelSpeed,
) -> Result<Arc<dyn VisionModel>, ModelError> {
    let provider = &models::for_model(provider, &model.model);
    match provider.style {
        ApiStyle::Openai => Ok(Arc::new(openai::OpenaiVision::new(provider, model, key, speed)?)),
        ApiStyle::OpenaiChat | ApiStyle::Auto => {
            Ok(Arc::new(openai_chat::OpenaiChatVision::new(provider, model, key, speed)?))
        }
        ApiStyle::Anthropic => Ok(Arc::new(anthropic::AnthropicVision::new(provider, model, key, speed)?)),
        ApiStyle::Gemini => Ok(Arc::new(gemini::GeminiVision::new(provider, model, key, speed)?)),
    }
}

pub fn live(provider: &Provider, model: &ModelRef, key: Option<String>) -> Result<Arc<dyn LiveModel>, ModelError> {
    let provider = &models::for_model(provider, &model.model);
    if provider.account.is_some() {
        return Err(ModelError::BadRequest("a ChatGPT plan cannot be used for speech. Choose another provider".into()));
    }
    match provider.style {
        ApiStyle::Openai => Ok(Arc::new(openai_live::OpenaiLive::new(provider, model, key)?)),
        ApiStyle::Gemini => Ok(Arc::new(gemini_live::GeminiLive::new(provider, model, key)?)),
        ApiStyle::OpenaiChat | ApiStyle::Anthropic | ApiStyle::Auto => Err(ModelError::BadRequest(format!(
            "live voice sessions are only supported for OpenAI Realtime and Gemini Live, not {:?}",
            provider.style
        ))),
    }
}

pub fn transcriber(
    provider: &Provider,
    model: &ModelRef,
    key: Option<String>,
) -> Result<Arc<dyn Transcriber>, ModelError> {
    let provider = &models::for_model(provider, &model.model);
    if provider.account.is_some() {
        return Err(ModelError::BadRequest("a ChatGPT plan cannot be used for speech. Choose another provider".into()));
    }
    match provider.style {
        ApiStyle::Openai | ApiStyle::OpenaiChat | ApiStyle::Auto => {
            Ok(Arc::new(transcriber::OpenaiTranscriber::new(provider, model, key)?))
        }
        ApiStyle::Gemini => Ok(Arc::new(transcriber::GeminiTranscriber::new(provider, model, key)?)),
        ApiStyle::Anthropic => {
            Err(ModelError::BadRequest("Anthropic's models cannot listen. Choose OpenAI or Gemini for speech.".into()))
        }
    }
}
