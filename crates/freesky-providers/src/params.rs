//! Session-scoped tracking of request parameters rejected by a provider or model.

use std::{
    collections::HashSet,
    sync::{Arc, RwLock},
};

use crate::http::extract_error_fields;

#[derive(Debug, Default, Clone)]
pub(crate) struct UnsupportedParams {
    rejected: Arc<RwLock<HashSet<&'static str>>>,
}

impl UnsupportedParams {
    pub(crate) fn is_rejected(&self, key: &'static str) -> bool {
        self.rejected.read().map(|set| set.contains(key)).unwrap_or(false)
    }

    /// Returns `true` if `key` was not previously marked rejected.
    pub(crate) fn mark_rejected(&self, key: &'static str) -> bool {
        self.rejected.write().map(|mut set| set.insert(key)).unwrap_or(false)
    }

    /// Inspects a 400 error body and marks any matching sent optional parameter as rejected.
    /// Returns `true` if at least one new parameter was added so the caller should retry.
    pub(crate) fn record_from_400(&self, body: &str, sent: &[(&'static str, &[&str])]) -> bool {
        let matched = detect_rejected_params(body, sent);
        let mut changed = false;
        for key in matched {
            if self.mark_rejected(key) {
                changed = true;
            }
        }
        changed
    }
}

pub(crate) fn detect_rejected_params(body: &str, sent: &[(&'static str, &[&str])]) -> Vec<&'static str> {
    let (code, param, message) = extract_error_fields(body);
    let msg_lower = message.as_deref().unwrap_or(body).to_ascii_lowercase();
    let param_lower = param.as_deref().unwrap_or("").to_ascii_lowercase();
    let code_lower = code.as_deref().unwrap_or("").to_ascii_lowercase();

    let looks_like_param_rejection = !param_lower.is_empty()
        || code_lower.contains("unsupported")
        || code_lower.contains("unknown")
        || code_lower.contains("invalid_argument")
        || msg_lower.contains("unsupported")
        || msg_lower.contains("not supported")
        || msg_lower.contains("unknown")
        || msg_lower.contains("unrecognized")
        || msg_lower.contains("extra inputs")
        || msg_lower.contains("not permitted")
        || msg_lower.contains("cannot find field")
        || msg_lower.contains("unexpected")
        || msg_lower.contains("not allowed")
        || msg_lower.contains("invalid value")
        || msg_lower.contains("not available")
        || msg_lower.contains("use 'max_completion_tokens'")
        || msg_lower.contains("use \"max_completion_tokens\"");

    if !looks_like_param_rejection {
        return Vec::new();
    }

    let mut hits = Vec::new();
    for &(key, aliases) in sent {
        let matched = aliases.iter().any(|alias| {
            let a = alias.to_ascii_lowercase();
            param_lower == a || param_lower.starts_with(&format!("{a}.")) || msg_lower.contains(&a)
        });
        if matched {
            hits.push(key);
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_openai_and_gemini_and_anthropic_param_rejections() {
        let tracker = UnsupportedParams::default();
        let body = r#"{"error":{"message":"Unsupported parameter: 'service_tier' is not supported","param":"service_tier","code":"unsupported_parameter"}}"#;
        assert!(tracker.record_from_400(body, &[("service_tier", &["service_tier"]), ("reasoning", &["reasoning"])]));
        assert!(tracker.is_rejected("service_tier"));
        assert!(!tracker.is_rejected("reasoning"));
        // Second time returns false so we never retry infinitely.
        assert!(!tracker.record_from_400(body, &[("service_tier", &["service_tier"])]));

        let gemini_body = r#"{"error":{"code":400,"message":"Invalid JSON payload received. Unknown name \"thinkingLevel\" at 'generation_config.thinking_config': Cannot find field.","status":"INVALID_ARGUMENT"}}"#;
        assert!(tracker.record_from_400(gemini_body, &[("thinking_level", &["thinkingLevel", "thinking_level"])]));
        assert!(tracker.is_rejected("thinking_level"));

        let anthropic_body = r#"{"type":"error","error":{"type":"invalid_request_error","message":"output_config: Extra inputs are not permitted"}}"#;
        assert!(tracker.record_from_400(anthropic_body, &[("output_config", &["output_config"])]));
        assert!(tracker.is_rejected("output_config"));
    }
}
