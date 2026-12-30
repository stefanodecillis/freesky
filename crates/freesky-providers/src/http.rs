//! Shared HTTP client setup, auth resolution, coordinate guessing and error mapping.

use std::{
    sync::{
        Once,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};

use base64::Engine;
use freesky_api::{
    config::{ModelRef, Provider},
    frame::EncodedImage,
    model::{CoordinateSpace, ModelError},
};
use reqwest::{StatusCode, header::HeaderMap};
use serde_json::Value;
use url::Url;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const READ_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_ERROR_LEN: usize = 240;

static RUSTLS_INIT: Once = Once::new();

/// Ensures rustls has a default crypto provider installed before any TLS WebSocket opens.
pub(crate) fn ensure_rustls_provider() {
    RUSTLS_INIT.call_once(|| {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
}

pub(crate) fn build_client() -> Result<reqwest::Client, ModelError> {
    reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(READ_TIMEOUT)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            // The key goes along, whatever its header is called.
            let from = attempt.previous().last();
            let same = from.is_some_and(|from| from.host() == attempt.url().host());
            let open = attempt.url().scheme() == "http" && from.is_some_and(|from| from.scheme() == "https");
            if same && !open && attempt.previous().len() < 5 { attempt.follow() } else { attempt.stop() }
        }))
        .user_agent(concat!("freesky/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| ModelError::Network(format!("failed to create HTTP client: {e}")))
}

pub(crate) fn normalize_base_url(raw: &str) -> Result<String, ModelError> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(ModelError::BadRequest("provider base URL is empty".into()));
    }
    let parsed =
        Url::parse(trimmed).map_err(|_| ModelError::BadRequest("provider base URL is not a valid URL".into()))?;
    match parsed.scheme() {
        "http" | "https" => Ok(trimmed.to_string()),
        scheme => Err(ModelError::BadRequest(format!("provider base URL must use http or https, got {scheme}"))),
    }
}

pub(crate) fn validate_model_name(model: &ModelRef) -> Result<String, ModelError> {
    let name = model.model.trim();
    if name.is_empty() {
        return Err(ModelError::BadRequest("model name is empty".into()));
    }
    Ok(name.to_string())
}

pub(crate) fn resolve_key(provider: &Provider, key: Option<String>) -> Result<Option<String>, ModelError> {
    let candidate = key.or_else(|| provider.key_env.as_deref().and_then(|env| std::env::var(env).ok()));
    let cleaned = candidate.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
    if cleaned.is_none() && !provider.keyless {
        return Err(ModelError::Unauthorized);
    }
    Ok(cleaned)
}

/// Guesses the coordinate space from the model name unless explicitly overridden.
pub(crate) fn coordinate_space_for(model: &ModelRef) -> CoordinateSpace {
    if let Some(explicit) = model.coordinates {
        return explicit;
    }
    let lower = model.model.to_ascii_lowercase();
    if lower.contains("gemini") || (lower.contains("qwen") && lower.contains("vl")) {
        CoordinateSpace::Normalized1000
    } else {
        CoordinateSpace::Pixels
    }
}

pub(crate) fn encode_base64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

pub(crate) fn decode_base64(data: &str) -> Result<Vec<u8>, ModelError> {
    base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .map_err(|_| ModelError::Protocol("provider returned invalid base64 data".into()))
}

/// For servers that leave out call ids. Unique for the process, so a call from an
/// earlier reply is never confused with a new one.
pub(crate) fn synthetic_call_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!("call_fs{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

pub(crate) fn data_url(img: &EncodedImage) -> String {
    format!("data:{};base64,{}", img.mime, encode_base64(&img.data))
}

pub(crate) fn parse_retry_after(headers: &HeaderMap) -> Option<Duration> {
    if let Some(raw_ms) = headers.get("retry-after-ms").and_then(|v| v.to_str().ok()) {
        if let Ok(ms) = raw_ms.trim().parse::<u64>() {
            return Some(Duration::from_millis(ms));
        }
        if let Ok(ms) = raw_ms.trim().parse::<f64>()
            && let Ok(wait) = Duration::try_from_secs_f64(ms / 1000.0)
        {
            return Some(wait);
        }
    }

    let raw = headers.get(reqwest::header::RETRY_AFTER).and_then(|v| v.to_str().ok())?.trim();
    if let Ok(secs) = raw.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    if let Ok(secs) = raw.parse::<f64>()
        && let Ok(wait) = Duration::try_from_secs_f64(secs)
    {
        return Some(wait);
    }
    if let Ok(target) = httpdate::parse_http_date(raw) {
        return Some(target.duration_since(SystemTime::now()).unwrap_or(Duration::ZERO));
    }
    None
}

pub(crate) fn extract_error_fields(body: &str) -> (Option<String>, Option<String>, Option<String>) {
    let Ok(val) = serde_json::from_str::<Value>(body) else {
        return (None, None, None);
    };
    let err = val.get("error").unwrap_or(&val);
    let code = err
        .get("code")
        .and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_i64().map(|n| n.to_string())))
        .or_else(|| err.get("type").and_then(Value::as_str).map(str::to_string))
        .or_else(|| err.get("status").and_then(Value::as_str).map(str::to_string));
    let param = err.get("param").and_then(Value::as_str).map(str::to_string);
    let message = err
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| val.get("message").and_then(Value::as_str))
        .or_else(|| val.get("detail").and_then(Value::as_str))
        .or_else(|| err.as_str())
        .map(str::to_string);
    (code, param, message)
}

fn looks_like_html(body: &str, content_type: Option<&str>) -> bool {
    if let Some(ct) = content_type
        && ct.to_ascii_lowercase().contains("text/html")
    {
        return true;
    }
    let trimmed = body.trim_start();
    if trimmed.is_empty() {
        return false;
    }
    let prefix: String = trimmed.chars().take(64).collect();
    let lower = prefix.to_ascii_lowercase();
    lower.starts_with("<!doctype")
        || lower.starts_with("<html")
        || lower.starts_with("<head")
        || lower.starts_with("<body")
        || lower.contains("<html")
        || lower.contains("<title>")
}

pub(crate) fn sanitize_error_text(
    raw: &str,
    content_type: Option<&str>,
    status: Option<StatusCode>,
    key: Option<&str>,
) -> String {
    let fallback = || match status {
        Some(s) => match s.canonical_reason() {
            Some(reason) => format!("HTTP {} {reason}", s.as_u16()),
            None => format!("HTTP {}", s.as_u16()),
        },
        None => "unexpected error".to_string(),
    };

    if looks_like_html(raw, content_type) {
        return fallback();
    }

    let (_, _, json_msg) = extract_error_fields(raw);
    let source = json_msg.as_deref().unwrap_or(raw);
    if looks_like_html(source, None) {
        return fallback();
    }

    let mut cleaned = source.to_string();
    if let Some(secret) = key
        && !secret.is_empty()
    {
        cleaned = cleaned.replace(secret, "[redacted]");
    }

    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return fallback();
    }

    if collapsed.chars().count() > MAX_ERROR_LEN {
        let mut out: String = collapsed.chars().take(MAX_ERROR_LEN - 1).collect();
        out.push('…');
        out
    } else {
        collapsed
    }
}

pub(crate) fn is_unknown_model_error(code: Option<&str>, message: &str) -> bool {
    if let Some(c) = code {
        let cl = c.to_ascii_lowercase();
        if cl == "model_not_found" || cl == "not_found_error" {
            return true;
        }
    }
    let lower = message.to_ascii_lowercase();
    (lower.contains("model")
        && (lower.contains("not found")
            || lower.contains("does not exist")
            || lower.contains("unknown model")
            || lower.contains("no such model")
            || lower.contains("is not supported for")))
        || lower.contains("not found for api version")
}

/// An empty account answers with the same status as too many requests, or with that of
/// a malformed one. Every provider words it differently, and none is helped by waiting.
pub(crate) fn is_out_of_credit(status: Option<StatusCode>, code: Option<&str>, body: &str) -> bool {
    const CODES: [&str; 5] = [
        "insufficient_quota",
        "billing_hard_limit_reached",
        "billing_not_active",
        "billing_error",
        "insufficient_credits",
    ];
    const WORDS: [&str; 7] = [
        "credit balance is too low",
        "insufficient credit",
        "insufficient balance",
        "credits are depleted",
        "out of credits",
        "exceeded your current quota",
        "requires more credits",
    ];
    if status == Some(StatusCode::PAYMENT_REQUIRED) || code.is_some_and(|code| CODES.contains(&code)) {
        return true;
    }
    let body = body.to_ascii_lowercase();
    // Gemini uses one sentence for the limit per minute and for the end of the quota.
    // The name of the limit tells them apart.
    let per_minute = body.contains("perminute") && !body.contains("perday");
    WORDS.iter().any(|words| body.contains(words)) && !per_minute
}

/// What only a ChatGPT plan answers.
fn plan_error(code: &str) -> Option<ModelError> {
    Some(match code {
        "subscription_sharing_usage_limit_exceeded" => ModelError::NoCredit(
            "your ChatGPT plan, or what FreeSky may use of it, is used up for now. See chatgpt.com/settings/usage"
                .into(),
        ),
        "subscription_sharing_user_not_eligible" => {
            ModelError::NoCredit("this ChatGPT account cannot use its plan in other applications".into())
        }
        // Comes with the status of a wrong key, but signing in again changes nothing.
        "subscription_sharing_route_not_supported" | "subscription_sharing_unsupported_capability" => {
            ModelError::BadRequest("your ChatGPT plan does not include this in other applications".into())
        }
        "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable" => {
            ModelError::Server("ChatGPT could not look up your plan just now".into())
        }
        _ => return None,
    })
}

pub(crate) fn map_http_error(
    status: StatusCode,
    headers: &HeaderMap,
    body: &str,
    model: &str,
    key: Option<&str>,
) -> ModelError {
    let content_type = headers.get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok());
    let (code, _, json_msg) = extract_error_fields(body);
    let sanitized = sanitize_error_text(body, content_type, Some(status), key);

    if let Some(error) = code.as_deref().and_then(plan_error) {
        return error;
    }
    if is_out_of_credit(Some(status), code.as_deref(), body) {
        return ModelError::NoCredit(sanitized);
    }
    match status.as_u16() {
        401 | 403 => ModelError::Unauthorized,
        404 => {
            if !model.is_empty() {
                ModelError::UnknownModel(model.to_string())
            } else {
                ModelError::BadRequest(sanitized)
            }
        }
        408 => ModelError::Network("request timed out".into()),
        429 => ModelError::RateLimited { retry_after: parse_retry_after(headers) },
        500..=599 => ModelError::Server(sanitized),
        400 | 422 => {
            let check_text = json_msg.as_deref().unwrap_or(&sanitized);
            if !model.is_empty() && is_unknown_model_error(code.as_deref(), check_text) {
                ModelError::UnknownModel(model.to_string())
            } else {
                ModelError::BadRequest(sanitized)
            }
        }
        _ => ModelError::BadRequest(sanitized),
    }
}

pub(crate) fn map_reqwest_error(err: reqwest::Error, key: Option<&str>) -> ModelError {
    if err.is_timeout() {
        return ModelError::Network("request timed out".into());
    }
    if err.is_connect() {
        return ModelError::Network("could not connect to the provider".into());
    }
    // Strip URL from reqwest errors so query strings or paths never leak details.
    let stripped = err.without_url().to_string();
    ModelError::Network(sanitize_error_text(&stripped, None, None, key))
}

pub(crate) fn map_stream_error_payload(
    code: Option<&str>,
    message: &str,
    model: &str,
    key: Option<&str>,
) -> ModelError {
    let clean = sanitize_error_text(message, None, None, key);
    if let Some(error) = code.and_then(plan_error) {
        return error;
    }
    if is_out_of_credit(None, code, message) {
        return ModelError::NoCredit(clean);
    }
    if let Some(c) = code {
        let lower = c.to_ascii_lowercase();
        if lower.contains("auth") || lower.contains("permission") || lower.contains("unauthenticated") {
            return ModelError::Unauthorized;
        }
        if lower.contains("rate_limit") || lower.contains("resource_exhausted") || lower == "too_many_requests" {
            return ModelError::RateLimited { retry_after: None };
        }
        if lower.contains("overloaded") || lower.contains("server_error") || lower == "api_error" || lower == "internal"
        {
            return ModelError::Server(clean);
        }
    }
    if !model.is_empty() && is_unknown_model_error(code, &clean) {
        return ModelError::UnknownModel(model.to_string());
    }
    ModelError::BadRequest(clean)
}

#[cfg(test)]
mod tests {
    use super::*;
    use freesky_api::config::ApiStyle;

    #[test]
    fn coordinate_space_guesses_and_overrides() {
        let r = |name: &str, ov: Option<CoordinateSpace>| ModelRef {
            provider: "p".into(),
            model: name.into(),
            coordinates: ov,
        };
        assert_eq!(coordinate_space_for(&r("gemini-3.5-flash-lite", None)), CoordinateSpace::Normalized1000);
        assert_eq!(coordinate_space_for(&r("google/gemini-4-neon", None)), CoordinateSpace::Normalized1000);
        assert_eq!(coordinate_space_for(&r("qwen3-vl:8b", None)), CoordinateSpace::Normalized1000);
        assert_eq!(coordinate_space_for(&r("qwen/qwen2.5-vl-72b-instruct", None)), CoordinateSpace::Normalized1000);
        assert_eq!(coordinate_space_for(&r("Qwen2.5VL", None)), CoordinateSpace::Normalized1000);
        assert_eq!(coordinate_space_for(&r("claude-sonnet-5-6", None)), CoordinateSpace::Pixels);
        assert_eq!(coordinate_space_for(&r("gpt-6.1-terra", None)), CoordinateSpace::Pixels);
        assert_eq!(
            coordinate_space_for(&r("gemini-3.5-flash-lite", Some(CoordinateSpace::Pixels))),
            CoordinateSpace::Pixels
        );
        assert_eq!(
            coordinate_space_for(&r("gpt-6.1-terra", Some(CoordinateSpace::Normalized1000))),
            CoordinateSpace::Normalized1000
        );
    }

    #[test]
    fn error_sanitization_strips_html_and_keys() {
        let headers = HeaderMap::new();
        let err = map_http_error(
            StatusCode::BAD_GATEWAY,
            &headers,
            "<html><head><title>502 Bad Gateway</title></head><body>secret-key-123</body></html>",
            "gpt-6",
            Some("secret-key-123"),
        );
        let msg = err.to_string();
        assert!(!msg.contains("<html"));
        assert!(!msg.contains("secret-key-123"));
        assert!(msg.contains("502"));

        let err2 = map_http_error(
            StatusCode::BAD_REQUEST,
            &headers,
            r#"{"error":{"message":"invalid key sk-test-99999 in header"}}"#,
            "gpt-6",
            Some("sk-test-99999"),
        );
        assert!(!err2.to_string().contains("sk-test-99999"));
        assert!(err2.to_string().contains("[redacted]"));
    }

    #[test]
    fn what_a_plan_does_not_include_is_no_ended_sign_in() {
        let body = r#"{"error":{"code":"subscription_sharing_route_not_supported","message":"No."}}"#;
        let error = map_http_error(StatusCode::FORBIDDEN, &HeaderMap::new(), body, "whisper-1", None);
        assert!(matches!(&error, ModelError::BadRequest(why) if why.contains("ChatGPT plan")), "{error}");
    }

    #[test]
    fn an_empty_account_is_not_a_rate_limit() {
        let error = |status: u16, body: &str| {
            map_http_error(StatusCode::from_u16(status).unwrap(), &HeaderMap::new(), body, "m", None)
        };
        for (status, body, said) in [
            // OpenAI
            (
                429,
                r#"{"error":{"message":"You exceeded your current quota, please check your plan and billing details.","type":"insufficient_quota","code":"insufficient_quota"}}"#,
                "billing",
            ),
            // Anthropic
            (
                400,
                r#"{"type":"error","error":{"type":"invalid_request_error","message":"Your credit balance is too low to access the Anthropic API."}}"#,
                "credit balance",
            ),
            // OpenRouter and others that speak chat completions
            (
                402,
                r#"{"error":{"code":402,"message":"Insufficient credits. Add more using https://openrouter.ai/credits"}}"#,
                "openrouter.ai/credits",
            ),
            // Gemini
            (
                429,
                r#"{"error":{"code":429,"status":"RESOURCE_EXHAUSTED","message":"Your prepayment credits are depleted."}}"#,
                "prepayment",
            ),
            (
                429,
                r#"{"error":{"code":429,"status":"RESOURCE_EXHAUSTED","message":"You exceeded your current quota.","details":[{"violations":[{"quotaId":"GenerateRequestsPerDayPerProjectPerModel-FreeTier"}]}]}}"#,
                "quota",
            ),
        ] {
            let error = error(status, body);
            assert!(matches!(error, ModelError::NoCredit(_)) && !error.is_transient(), "{error:?}");
            assert!(error.to_string().contains(said), "{error}");
        }
        for body in [
            r#"{"error":{"message":"Rate limit reached for gpt-6.1 on requests per min. Add a payment method at https://platform.openai.com/account/billing.","type":"requests","code":"rate_limit_exceeded"}}"#,
            r#"{"type":"error","error":{"type":"rate_limit_error","message":"This request would exceed your organization's rate limit."}}"#,
            r#"{"error":{"code":429,"status":"RESOURCE_EXHAUSTED","message":"You exceeded your current quota.","details":[{"violations":[{"quotaId":"GenerateRequestsPerMinutePerProjectPerModel-FreeTier"}]}]}}"#,
        ] {
            assert!(matches!(error(429, body), ModelError::RateLimited { .. }), "{body}");
        }
        let in_stream = map_stream_error_payload(Some("insufficient_quota"), "Check your billing.", "m", None);
        assert!(matches!(in_stream, ModelError::NoCredit(_)));
    }

    #[test]
    fn maps_anthropic_529_and_retry_after() {
        let mut headers = HeaderMap::new();
        headers.insert(reqwest::header::RETRY_AFTER, "7".parse().unwrap());
        let err = map_http_error(StatusCode::TOO_MANY_REQUESTS, &headers, "", "m", None);
        assert!(matches!(err, ModelError::RateLimited { retry_after: Some(d) } if d == Duration::from_secs(7)));

        for absurd in ["1e300", "-1", "NaN"] {
            headers.insert(reqwest::header::RETRY_AFTER, absurd.parse().unwrap());
            assert_eq!(parse_retry_after(&headers), None, "{absurd}");
        }

        let s529 = StatusCode::from_u16(529).unwrap();
        let err = map_http_error(s529, &HeaderMap::new(), r#"{"error":{"message":"Overloaded"}}"#, "m", None);
        assert!(matches!(err, ModelError::Server(ref m) if m.contains("Overloaded")));
    }

    #[test]
    fn key_resolution_respects_keyless() {
        let p = Provider {
            id: "local".into(),
            style: ApiStyle::OpenaiChat,
            base_url: "http://localhost:11434/v1".into(),
            key_env: None,
            keyless: true,
            account: None,
        };
        assert_eq!(resolve_key(&p, None).unwrap(), None);

        let cloud = Provider { keyless: false, ..p };
        assert!(matches!(resolve_key(&cloud, None), Err(ModelError::Unauthorized)));
        assert_eq!(resolve_key(&cloud, Some("  k  ".into())).unwrap().as_deref(), Some("k"));
    }

    #[tokio::test]
    async fn timeout_maps_to_network_error() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let _server = tokio::spawn(async move {
            let (_stream, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
        });

        let client = reqwest::Client::builder().timeout(Duration::from_millis(60)).build().unwrap();
        let err = client.get(format!("http://{addr}/slow")).send().await.unwrap_err();
        let mapped = map_reqwest_error(err, Some("secret-key"));
        assert!(matches!(mapped, ModelError::Network(ref m) if m.contains("timed out")));
        assert!(!mapped.to_string().contains("secret-key"));
    }
}
