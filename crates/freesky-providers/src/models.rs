//! Lists available models for each provider style.

use freesky_api::{
    config::{ApiStyle, Provider},
    model::ModelError,
};
use serde_json::Value;
use url::Url;

use crate::http::{build_client, map_http_error, map_reqwest_error, normalize_base_url, resolve_key};

const ANTHROPIC_VERSION: &str = "2023-06-01";
const MAX_PAGES: usize = 10;

pub async fn list_models(provider: &Provider, key: Option<String>) -> Result<Vec<String>, ModelError> {
    let client = build_client()?;
    let base_url = normalize_base_url(&provider.base_url)?;
    let key = resolve_key(provider, key)?;

    let mut ids = match provider.style {
        ApiStyle::Openai | ApiStyle::OpenaiChat => list_openai_models(&client, &base_url, key.as_deref()).await?,
        ApiStyle::Anthropic => list_anthropic_models(&client, &base_url, key.as_deref()).await?,
        ApiStyle::Gemini => list_gemini_models(&client, &base_url, key.as_deref()).await?,
    };

    ids.sort();
    ids.dedup();
    Ok(ids)
}

async fn list_openai_models(
    client: &reqwest::Client,
    base_url: &str,
    key: Option<&str>,
) -> Result<Vec<String>, ModelError> {
    let url = format!("{base_url}/models");
    let mut req = client.get(&url);
    if let Some(k) = key {
        req = req.bearer_auth(k);
    }
    let resp = req.send().await.map_err(|e| map_reqwest_error(e, key))?;
    let status = resp.status();
    let headers = resp.headers().clone();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(map_http_error(status, &headers, &body, "", key));
    }
    let val: Value = serde_json::from_str(&body)
        .map_err(|_| ModelError::Protocol("provider returned invalid JSON for model list".into()))?;

    let mut out = Vec::new();
    if let Some(arr) = val.get("data").and_then(Value::as_array) {
        for item in arr {
            if let Some(id) = item.get("id").and_then(Value::as_str)
                && !id.is_empty()
            {
                out.push(id.to_string());
            }
        }
    } else if let Some(arr) = val.get("models").and_then(Value::as_array) {
        for item in arr {
            if let Some(id) = item.get("name").or_else(|| item.get("id")).and_then(Value::as_str)
                && !id.is_empty()
            {
                out.push(id.to_string());
            }
        }
    }
    Ok(out)
}

async fn list_anthropic_models(
    client: &reqwest::Client,
    base_url: &str,
    key: Option<&str>,
) -> Result<Vec<String>, ModelError> {
    let mut out = Vec::new();
    let mut after_id: Option<String> = None;

    let base_endpoint = format!("{base_url}/models");
    for _ in 0..MAX_PAGES {
        let mut url =
            Url::parse(&base_endpoint).map_err(|_| ModelError::BadRequest("invalid Anthropic models URL".into()))?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("limit", "100");
            if let Some(after) = &after_id {
                pairs.append_pair("after_id", after);
            }
        }
        let mut req = client.get(url).header("anthropic-version", ANTHROPIC_VERSION);
        if let Some(k) = key {
            req = req.header("x-api-key", k);
        }
        let resp = req.send().await.map_err(|e| map_reqwest_error(e, key))?;
        let status = resp.status();
        let headers = resp.headers().clone();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(map_http_error(status, &headers, &body, "", key));
        }
        let val: Value = serde_json::from_str(&body)
            .map_err(|_| ModelError::Protocol("Anthropic returned invalid JSON for model list".into()))?;
        if let Some(arr) = val.get("data").and_then(Value::as_array) {
            for item in arr {
                if let Some(id) = item.get("id").and_then(Value::as_str)
                    && !id.is_empty()
                {
                    out.push(id.to_string());
                }
            }
        }
        let has_more = val.get("has_more").and_then(Value::as_bool).unwrap_or(false);
        let last_id = val.get("last_id").and_then(Value::as_str).map(str::to_string);
        if has_more && last_id.is_some() {
            after_id = last_id;
        } else {
            break;
        }
    }
    Ok(out)
}

async fn list_gemini_models(
    client: &reqwest::Client,
    base_url: &str,
    key: Option<&str>,
) -> Result<Vec<String>, ModelError> {
    let mut out = Vec::new();
    let mut page_token: Option<String> = None;

    let base_endpoint = format!("{base_url}/models");
    for _ in 0..MAX_PAGES {
        let mut url =
            Url::parse(&base_endpoint).map_err(|_| ModelError::BadRequest("invalid Gemini models URL".into()))?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("pageSize", "100");
            if let Some(token) = &page_token {
                pairs.append_pair("pageToken", token);
            }
        }
        let mut req = client.get(url);
        if let Some(k) = key {
            req = req.header("x-goog-api-key", k);
        }
        let resp = req.send().await.map_err(|e| map_reqwest_error(e, key))?;
        let status = resp.status();
        let headers = resp.headers().clone();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(map_http_error(status, &headers, &body, "", key));
        }
        let val: Value = serde_json::from_str(&body)
            .map_err(|_| ModelError::Protocol("Gemini returned invalid JSON for model list".into()))?;
        if let Some(arr) = val.get("models").and_then(Value::as_array) {
            for item in arr {
                if let Some(name) = item.get("name").and_then(Value::as_str) {
                    let clean = name.strip_prefix("models/").unwrap_or(name);
                    if !clean.is_empty() {
                        out.push(clean.to_string());
                    }
                }
            }
        }
        match val.get("nextPageToken").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            Some(tok) => page_token = Some(tok.to_string()),
            None => break,
        }
    }
    Ok(out)
}
