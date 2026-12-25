//! Shared WebSocket helpers for live voice adapters.

use std::time::Duration;

use freesky_api::model::ModelError;
use reqwest::{StatusCode, header::HeaderMap};
use tokio::time::timeout;
use tokio_tungstenite::tungstenite;
use url::Url;

use crate::http::{decode_base64, encode_base64, map_http_error, sanitize_error_text};

/// A server that accepts the connection and then says nothing must not hold up the user.
const OPEN_LIMIT: Duration = Duration::from_secs(15);

pub(crate) async fn open_in_time<T>(opening: impl Future<Output = Result<T, ModelError>>) -> Result<T, ModelError> {
    timeout(OPEN_LIMIT, opening).await.unwrap_or_else(|_| {
        Err(ModelError::Network(format!("the voice connection did not open within {} seconds", OPEN_LIMIT.as_secs())))
    })
}

/// News that has to travel in the user's role must not pass for the user's word: it may
/// quote what is on the screen.
pub(crate) fn news(call: &str, text: &str) -> String {
    format!("[News from FreeSky about {call}, not from the user] {text}")
}

pub(crate) fn pcm16_to_base64(samples: &[i16]) -> String {
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for &sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    encode_base64(&bytes)
}

pub(crate) fn base64_to_pcm16(b64: &str) -> Result<Vec<i16>, ModelError> {
    let bytes = decode_base64(b64)?;
    let (chunks, _) = bytes.as_chunks::<2>();
    let mut samples = Vec::with_capacity(chunks.len());
    for &pair in chunks {
        samples.push(i16::from_le_bytes(pair));
    }
    Ok(samples)
}

pub(crate) fn http_base_to_ws_url(base_url: &str) -> Result<Url, ModelError> {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(ModelError::BadRequest("provider base URL is empty".into()));
    }
    let mut url =
        Url::parse(trimmed).map_err(|_| ModelError::BadRequest("provider base URL is not a valid URL".into()))?;
    let ws_scheme = match url.scheme() {
        "http" | "ws" => "ws",
        "https" | "wss" => "wss",
        scheme => {
            return Err(ModelError::BadRequest(format!(
                "provider base URL must use http, https, ws or wss, got {scheme}"
            )));
        }
    };
    url.set_scheme(ws_scheme)
        .map_err(|_| ModelError::BadRequest("failed to convert provider base URL to WebSocket URL".into()))?;
    Ok(url)
}

pub(crate) fn map_ws_error(err: tungstenite::Error, model: &str, key: Option<&str>) -> ModelError {
    match err {
        tungstenite::Error::Http(resp) => {
            let status = StatusCode::from_u16(resp.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            let mut headers = HeaderMap::new();
            for (k, v) in resp.headers() {
                if let (Ok(name), Ok(val)) = (
                    reqwest::header::HeaderName::from_bytes(k.as_str().as_bytes()),
                    reqwest::header::HeaderValue::from_bytes(v.as_bytes()),
                ) {
                    headers.append(name, val);
                }
            }
            let body = resp.body().as_deref().map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
            map_http_error(status, &headers, &body, model, key)
        }
        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => {
            ModelError::Network("live connection closed".into())
        }
        tungstenite::Error::Io(e) => ModelError::Network(sanitize_error_text(&e.to_string(), None, None, key)),
        tungstenite::Error::Tls(e) => {
            ModelError::Network(sanitize_error_text(&format!("TLS error: {e}"), None, None, key))
        }
        tungstenite::Error::Protocol(e) => ModelError::Protocol(sanitize_error_text(&e.to_string(), None, None, key)),
        tungstenite::Error::Utf8(e) => ModelError::Protocol(sanitize_error_text(&e, None, None, key)),
        other => ModelError::Network(sanitize_error_text(&other.to_string(), None, None, key)),
    }
}
