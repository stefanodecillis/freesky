//! Speech-to-text transcription over OpenAI-compatible `/audio/transcriptions`.

use async_trait::async_trait;
use freesky_api::{
    config::{ModelRef, Provider},
    model::{ModelError, Transcriber},
};
use reqwest::multipart::{Form, Part};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::http::{
    build_client, map_http_error, map_reqwest_error, normalize_base_url, resolve_key, validate_model_name,
};

pub(crate) struct OpenaiTranscriber {
    client: reqwest::Client,
    base_url: String,
    model: String,
    key: Option<String>,
}

impl OpenaiTranscriber {
    pub(crate) fn new(provider: &Provider, model: &ModelRef, key: Option<String>) -> Result<Self, ModelError> {
        Ok(Self {
            client: build_client()?,
            base_url: normalize_base_url(&provider.base_url)?,
            model: validate_model_name(model)?,
            key: resolve_key(provider, key)?,
        })
    }
}

#[async_trait]
impl Transcriber for OpenaiTranscriber {
    async fn transcribe(&self, rate: u32, samples: Vec<i16>, cancel: CancellationToken) -> Result<String, ModelError> {
        if cancel.is_cancelled() {
            return Err(ModelError::Cancelled);
        }
        if rate == 0 {
            return Err(ModelError::BadRequest("audio sample rate must be greater than zero".into()));
        }
        if samples.is_empty() {
            return Ok(String::new());
        }

        let wav = encode_pcm16_wav(rate, &samples);
        let file_part = Part::bytes(wav)
            .file_name("audio.wav")
            .mime_str("audio/wav")
            .map_err(|_| ModelError::Protocol("failed to build multipart audio payload".into()))?;
        let form =
            Form::new().part("file", file_part).text("model", self.model.clone()).text("response_format", "json");

        let url = format!("{}/audio/transcriptions", self.base_url);
        let mut req = self.client.post(&url).multipart(form);
        if let Some(key) = &self.key {
            req = req.bearer_auth(key);
        }

        let resp = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(ModelError::Cancelled),
            res = req.send() => res.map_err(|e| map_reqwest_error(e, self.key.as_deref()))?,
        };

        let status = resp.status();
        let headers = resp.headers().clone();
        let body = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(ModelError::Cancelled),
            res = resp.text() => res.map_err(|e| map_reqwest_error(e, self.key.as_deref()))?,
        };

        if !status.is_success() {
            return Err(map_http_error(status, &headers, &body, &self.model, self.key.as_deref()));
        }

        if let Ok(val) = serde_json::from_str::<Value>(&body) {
            if let Some(text) = val.get("text").and_then(Value::as_str) {
                return Ok(text.to_string());
            }
            return Err(ModelError::Protocol("transcription response missing text field".into()));
        }
        Ok(body.trim().to_string())
    }
}

/// Encodes mono 16-bit signed PCM into an in-memory RIFF/WAVE buffer.
pub(crate) fn encode_pcm16_wav(rate: u32, samples: &[i16]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let byte_rate = rate.saturating_mul(2);
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&36u32.saturating_add(data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_mono_pcm16_wav_header() {
        let wav = encode_pcm16_wav(16_000, &[0, 1000, -1000]);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 6);
        assert_eq!(wav.len(), 50);
    }
}
