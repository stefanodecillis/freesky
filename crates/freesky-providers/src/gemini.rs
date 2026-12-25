//! Google Gemini `streamGenerateContent` adapter.

use std::collections::{HashMap, HashSet, VecDeque};

use async_trait::async_trait;
use freesky_api::{
    config::{ModelRef, ModelSpeed, Provider},
    model::{
        CoordinateSpace, ModelError, ModelEvent, ModelRequest, ModelStream, Part, ToolCall, Turn, Usage, VisionModel,
    },
};
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::{
    http::{
        build_client, coordinate_space_for, encode_base64, map_http_error, map_reqwest_error, map_stream_error_payload,
        normalize_base_url, resolve_key, synthetic_call_id, validate_model_name,
    },
    params::UnsupportedParams,
    sse::SseParser,
};

const MAX_PARAM_RETRIES: usize = 3;

pub(crate) struct GeminiVision {
    client: reqwest::Client,
    base_url: String,
    model: String,
    key: Option<String>,
    speed: ModelSpeed,
    coordinates: CoordinateSpace,
    unsupported: UnsupportedParams,
}

impl GeminiVision {
    pub(crate) fn new(
        provider: &Provider,
        model: &ModelRef,
        key: Option<String>,
        speed: ModelSpeed,
    ) -> Result<Self, ModelError> {
        let raw_model = validate_model_name(model)?;
        let stripped = raw_model.strip_prefix("models/").unwrap_or(&raw_model).to_string();
        Ok(Self {
            client: build_client()?,
            base_url: normalize_base_url(&provider.base_url)?,
            model: stripped,
            key: resolve_key(provider, key)?,
            speed,
            coordinates: coordinate_space_for(model),
            unsupported: UnsupportedParams::default(),
        })
    }

    fn build_thinking_config(&self) -> (Option<Value>, Vec<(&'static str, &'static [&'static str])>) {
        if self.unsupported.is_rejected("thinking_config") {
            return (None, Vec::new());
        }
        let lower = self.model.to_ascii_lowercase();
        let is_2_5 = lower.contains("2.5");
        let is_legacy_no_think = lower.contains("gemini-1.") || lower.contains("gemini-2.0");
        if is_legacy_no_think {
            return (None, Vec::new());
        }

        if is_2_5 {
            if self.unsupported.is_rejected("thinking_budget") {
                return (None, Vec::new());
            }
            let budget = match self.speed {
                ModelSpeed::Default => 1024,
                ModelSpeed::Fastest => 0,
            };
            return (
                Some(json!({ "thinkingBudget": budget })),
                vec![
                    ("thinking_budget", &["thinkingBudget", "thinking_budget"]),
                    ("thinking_config", &["thinkingConfig", "thinking_config", "thinking"]),
                ],
            );
        }

        if self.unsupported.is_rejected("thinking_level") {
            return (None, Vec::new());
        }
        let (level, level_key) = match self.speed {
            ModelSpeed::Default => ("LOW", "thinking_level_low"),
            ModelSpeed::Fastest => {
                if !self.unsupported.is_rejected("thinking_level_minimal") {
                    ("MINIMAL", "thinking_level_minimal")
                } else {
                    ("LOW", "thinking_level_low")
                }
            }
        };
        let mut sent: Vec<(&'static str, &'static [&'static str])> = Vec::new();
        if level_key == "thinking_level_minimal" {
            sent.push(("thinking_level_minimal", &["MINIMAL"]));
        }
        sent.push(("thinking_level", &["thinkingLevel", "thinking_level"]));
        sent.push(("thinking_config", &["thinkingConfig", "thinking_config", "thinking"]));
        (Some(json!({ "thinkingLevel": level })), sent)
    }

    fn build_body(&self, request: &ModelRequest) -> (Value, Vec<(&'static str, &'static [&'static str])>) {
        let mut body = serde_json::Map::new();
        let mut sent_optional = Vec::new();

        if !request.system.is_empty() {
            body.insert("systemInstruction".into(), json!({ "parts": [{ "text": request.system }] }));
        }

        let mut gen_cfg = serde_json::Map::new();
        if request.max_output_tokens > 0 {
            gen_cfg.insert("maxOutputTokens".into(), json!(request.max_output_tokens));
        }
        let (thinking_cfg, thinking_sent) = self.build_thinking_config();
        if let Some(cfg) = thinking_cfg {
            gen_cfg.insert("thinkingConfig".into(), cfg);
            sent_optional.extend(thinking_sent);
        }
        if !gen_cfg.is_empty() {
            body.insert("generationConfig".into(), Value::Object(gen_cfg));
        }

        if !request.tools.is_empty() {
            let decls: Vec<Value> = request
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters,
                    })
                })
                .collect();
            body.insert("tools".into(), json!([{ "functionDeclarations": decls }]));
        }

        body.insert("contents".into(), Value::Array(build_contents(&request.turns)));
        (Value::Object(body), sent_optional)
    }

    fn record_400_rejection(&self, body: &str, sent_optional: &[(&'static str, &'static [&'static str])]) -> bool {
        let lower = body.to_ascii_lowercase();
        if lower.contains("minimal")
            && sent_optional.iter().any(|(k, _)| *k == "thinking_level_minimal")
            && self.unsupported.mark_rejected("thinking_level_minimal")
        {
            return true;
        }
        let candidates: Vec<_> =
            sent_optional.iter().copied().filter(|(k, _)| *k != "thinking_level_minimal").collect();
        self.unsupported.record_from_400(body, &candidates)
    }
}

fn build_contents(turns: &[Turn]) -> Vec<Value> {
    let mut contents = Vec::new();
    let mut last_synthetic_ids: HashSet<String> = HashSet::new();

    for turn in turns {
        match turn {
            Turn::User(parts) => {
                last_synthetic_ids.clear();
                let gemini_parts = parts_to_gemini(parts);
                if !gemini_parts.is_empty() {
                    contents.push(json!({ "role": "user", "parts": gemini_parts }));
                }
            }
            Turn::Assistant { text, calls, provider_state } => {
                let mut parts = Vec::new();
                let mut call_sigs: HashMap<String, String> = HashMap::new();
                let mut text_sig: Option<String> = None;
                let mut trailing_sig: Option<String> = None;
                last_synthetic_ids.clear();

                if let Some(state) = provider_state
                    && state.get("provider").and_then(Value::as_str) == Some("gemini")
                {
                    if let Some(thoughts) = state.get("thought_parts").and_then(Value::as_array) {
                        parts.extend(thoughts.iter().cloned());
                    }
                    if let Some(s) = state.get("text_signature").and_then(Value::as_str) {
                        text_sig = Some(s.to_string());
                    }
                    if let Some(s) = state.get("trailing_signature").and_then(Value::as_str) {
                        trailing_sig = Some(s.to_string());
                    }
                    if let Some(map) = state.get("call_signatures").and_then(Value::as_object) {
                        for (k, v) in map {
                            if let Some(sig) = v.as_str() {
                                call_sigs.insert(k.clone(), sig.to_string());
                            }
                        }
                    }
                    if let Some(synths) = state.get("synthetic_ids").and_then(Value::as_array) {
                        for v in synths {
                            if let Some(id) = v.as_str() {
                                last_synthetic_ids.insert(id.to_string());
                            }
                        }
                    }
                }

                if !text.is_empty() {
                    let mut part = serde_json::Map::new();
                    part.insert("text".into(), json!(text));
                    if let Some(sig) = text_sig.take() {
                        part.insert("thoughtSignature".into(), json!(sig));
                    }
                    parts.push(Value::Object(part));
                }

                for call in calls {
                    let mut fc = serde_json::Map::new();
                    fc.insert("name".into(), json!(call.name));
                    fc.insert("args".into(), call.arguments.clone());
                    // Only echo call.id back to Gemini if Gemini itself supplied it.
                    if !last_synthetic_ids.contains(&call.id) {
                        fc.insert("id".into(), json!(call.id));
                    }
                    let mut part = serde_json::Map::new();
                    part.insert("functionCall".into(), Value::Object(fc));
                    if let Some(sig) = call_sigs.remove(&call.id) {
                        part.insert("thoughtSignature".into(), json!(sig));
                    }
                    parts.push(Value::Object(part));
                }

                if let Some(sig) = trailing_sig.or(text_sig) {
                    parts.push(json!({ "text": "", "thoughtSignature": sig }));
                }

                if !parts.is_empty() {
                    contents.push(json!({ "role": "model", "parts": parts }));
                }
            }
            Turn::ToolResults { results, then } => {
                let mut parts = Vec::new();
                for res in results {
                    let response =
                        if res.is_error { json!({ "error": res.text }) } else { json!({ "output": res.text }) };
                    let mut fr = serde_json::Map::new();
                    fr.insert("name".into(), json!(res.name));
                    fr.insert("response".into(), response);
                    if !last_synthetic_ids.contains(&res.call_id) {
                        fr.insert("id".into(), json!(res.call_id));
                    }
                    parts.push(json!({ "functionResponse": Value::Object(fr) }));
                }
                if !parts.is_empty() {
                    contents.push(json!({ "role": "user", "parts": parts }));
                }
                // In a message of its own: Gemini ignores text that shares one with a function
                // response (measured: a correction was followed 0 of 8 times, against 8 of 8).
                let then = parts_to_gemini(then);
                if !then.is_empty() {
                    contents.push(json!({ "role": "user", "parts": then }));
                }
                last_synthetic_ids.clear();
            }
        }
    }

    contents
}

fn parts_to_gemini(parts: &[Part]) -> Vec<Value> {
    parts
        .iter()
        .map(|part| match part {
            Part::Text(text) => json!({ "text": text }),
            Part::Image(img) => json!({
                "inlineData": {
                    "mimeType": img.mime,
                    "data": encode_base64(&img.data),
                }
            }),
        })
        .collect()
}

#[async_trait]
impl VisionModel for GeminiVision {
    fn coordinate_space(&self) -> CoordinateSpace {
        self.coordinates
    }

    fn max_image_edge(&self) -> u32 {
        2048
    }

    async fn stream(&self, request: ModelRequest, cancel: CancellationToken) -> Result<ModelStream, ModelError> {
        if cancel.is_cancelled() {
            return Err(ModelError::Cancelled);
        }

        let url = format!("{}/models/{}:streamGenerateContent?alt=sse", self.base_url, self.model);
        let mut attempts = 0;

        let response = loop {
            let (body, sent_optional) = self.build_body(&request);
            let mut req = self.client.post(&url).header("accept", "text/event-stream").json(&body);
            if let Some(key) = &self.key {
                req = req.header("x-goog-api-key", key);
            }

            let resp = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(ModelError::Cancelled),
                res = req.send() => res.map_err(|e| map_reqwest_error(e, self.key.as_deref()))?,
            };

            let status = resp.status();
            if status.is_success() {
                break resp;
            }

            let headers = resp.headers().clone();
            let err_body = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(ModelError::Cancelled),
                res = resp.text() => res.unwrap_or_default(),
            };

            if status == reqwest::StatusCode::BAD_REQUEST
                && attempts < MAX_PARAM_RETRIES
                && self.record_400_rejection(&err_body, &sent_optional)
            {
                attempts += 1;
                tracing::debug!(attempt = attempts, "retrying Gemini request without rejected parameter");
                continue;
            }

            return Err(map_http_error(status, &headers, &err_body, &self.model, self.key.as_deref()));
        };

        let state = GeminiStreamState {
            bytes: Box::pin(response.bytes_stream()),
            parser: SseParser::new(),
            cancel,
            model: self.model.clone(),
            key: self.key.clone(),
            pending: VecDeque::new(),
            thought_parts: Vec::new(),
            text_signature: None,
            trailing_signature: None,
            call_signatures: HashMap::new(),
            synthetic_ids: Vec::new(),
            usage: None,
            finish_reason: None,
            finished: false,
        };

        let s = stream::unfold(state, |mut st| async move {
            loop {
                if let Some(item) = st.pending.pop_front() {
                    return Some((item, st));
                }
                if st.finished {
                    return None;
                }

                let next_chunk = tokio::select! {
                    biased;
                    _ = st.cancel.cancelled() => {
                        st.finished = true;
                        return Some((Err(ModelError::Cancelled), st));
                    }
                    chunk = st.bytes.next() => chunk,
                };

                match next_chunk {
                    Some(Ok(chunk)) => match st.parser.push(&chunk) {
                        Ok(events) => {
                            for ev in events {
                                st.handle_sse(&ev.data);
                            }
                        }
                        Err(e) => {
                            st.finished = true;
                            return Some((Err(e), st));
                        }
                    },
                    Some(Err(e)) => {
                        st.finished = true;
                        return Some((Err(map_reqwest_error(e, st.key.as_deref())), st));
                    }
                    None => {
                        match st.parser.finish() {
                            Ok(Some(ev)) => st.handle_sse(&ev.data),
                            Ok(None) => {}
                            Err(e) => {
                                st.finished = true;
                                return Some((Err(e), st));
                            }
                        }
                        if !st.finished {
                            st.finalize();
                        }
                    }
                }
            }
        });

        Ok(Box::pin(s))
    }
}

type ByteStream = std::pin::Pin<Box<dyn futures_util::Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send>>;

struct GeminiStreamState {
    bytes: ByteStream,
    parser: SseParser,
    cancel: CancellationToken,
    model: String,
    key: Option<String>,
    pending: VecDeque<Result<ModelEvent, ModelError>>,
    thought_parts: Vec<Value>,
    text_signature: Option<String>,
    trailing_signature: Option<String>,
    call_signatures: HashMap<String, String>,
    synthetic_ids: Vec<String>,
    usage: Option<Usage>,
    finish_reason: Option<String>,
    finished: bool,
}

impl GeminiStreamState {
    fn handle_sse(&mut self, data: &str) {
        if self.finished {
            return;
        }
        let trimmed = data.trim();
        if trimmed.is_empty() {
            return;
        }
        let val: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => {
                self.finished = true;
                self.pending.push_back(Err(ModelError::Protocol("malformed JSON in Gemini stream".into())));
                return;
            }
        };

        if let Some(err) = val.get("error") {
            let code = err
                .get("status")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| err.get("code").and_then(Value::as_i64).map(|n| n.to_string()));
            let msg = err.get("message").and_then(Value::as_str).unwrap_or("Gemini stream error");
            self.finished = true;
            self.pending.push_back(Err(map_stream_error_payload(
                code.as_deref(),
                msg,
                &self.model,
                self.key.as_deref(),
            )));
            return;
        }

        if let Some(u) = val.get("usageMetadata").and_then(parse_gemini_usage) {
            self.usage = Some(u);
        }

        if let Some(reason) = val.pointer("/promptFeedback/blockReason").and_then(Value::as_str) {
            self.finished = true;
            self.pending.push_back(Err(ModelError::BadRequest(format!("Gemini blocked the request ({reason})"))));
            return;
        }

        let Some(candidates) = val.get("candidates").and_then(Value::as_array) else {
            return;
        };
        let Some(cand) = candidates.first() else {
            return;
        };

        if let Some(parts) = cand.pointer("/content/parts").and_then(Value::as_array) {
            for part in parts {
                let sig = part.get("thoughtSignature").and_then(Value::as_str).map(str::to_string);

                if part.get("thought").and_then(Value::as_bool) == Some(true) {
                    self.thought_parts.push(part.clone());
                    continue;
                }

                if let Some(fc) = part.get("functionCall") {
                    let name = fc.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                    let arguments = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                    let id = match fc.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                        Some(real_id) => real_id.to_string(),
                        None => {
                            let synth = synthetic_call_id();
                            self.synthetic_ids.push(synth.clone());
                            synth
                        }
                    };
                    if let Some(s) = sig {
                        self.call_signatures.insert(id.clone(), s);
                    }
                    // Before the call, so a reply cut short can still be continued.
                    self.push_state();
                    self.pending.push_back(Ok(ModelEvent::ToolCall(ToolCall { id, name, arguments })));
                    continue;
                }

                if let Some(text) = part.get("text").and_then(Value::as_str) {
                    if !text.is_empty() {
                        if let Some(s) = sig {
                            self.text_signature = Some(s);
                        }
                        self.pending.push_back(Ok(ModelEvent::TextDelta(text.to_string())));
                    } else if let Some(s) = sig {
                        self.trailing_signature = Some(s);
                    }
                    continue;
                }

                if let Some(s) = sig {
                    self.trailing_signature = Some(s);
                }
            }
        }

        if let Some(reason) = cand.get("finishReason").and_then(Value::as_str) {
            self.finish_reason = Some(reason.to_string());
        }
    }

    /// Everything Gemini signed so far. Without it, replayed calls are refused.
    fn push_state(&mut self) {
        let mut state = serde_json::Map::new();
        if !self.thought_parts.is_empty() {
            state.insert("thought_parts".into(), json!(self.thought_parts));
        }
        if let Some(signature) = &self.text_signature {
            state.insert("text_signature".into(), json!(signature));
        }
        if let Some(signature) = &self.trailing_signature {
            state.insert("trailing_signature".into(), json!(signature));
        }
        if !self.call_signatures.is_empty() {
            state.insert("call_signatures".into(), json!(self.call_signatures));
        }
        if !self.synthetic_ids.is_empty() {
            state.insert("synthetic_ids".into(), json!(self.synthetic_ids));
        }
        if !state.is_empty() {
            state.insert("provider".into(), json!("gemini"));
            self.pending.push_back(Ok(ModelEvent::ProviderState(Value::Object(state))));
        }
    }

    fn finalize(&mut self) {
        self.finished = true;
        let failure = match self.finish_reason.as_deref() {
            Some("STOP" | "MAX_TOKENS") => None,
            Some("MALFORMED_FUNCTION_CALL") => {
                Some(ModelError::Protocol("the model produced a malformed function call".into()))
            }
            Some(reason) => Some(ModelError::BadRequest(format!("Gemini stopped the reply ({reason})"))),
            // The connection went away: what arrived is not the whole answer.
            None => Some(ModelError::Network("the reply was cut off".into())),
        };
        if let Some(error) = failure {
            self.pending.push_back(Err(error));
            return;
        }

        self.push_state();
        if let Some(usage) = self.usage.take() {
            self.pending.push_back(Ok(ModelEvent::Usage(usage)));
        }
        self.pending.push_back(Ok(ModelEvent::Done));
    }
}

fn parse_gemini_usage(u: &Value) -> Option<Usage> {
    let input = u.get("promptTokenCount").and_then(Value::as_u64)?;
    let cached = u.get("cachedContentTokenCount").and_then(Value::as_u64).unwrap_or(0);
    let cand = u.get("candidatesTokenCount").and_then(Value::as_u64).unwrap_or(0);
    let thoughts = u.get("thoughtsTokenCount").and_then(Value::as_u64).unwrap_or(0);
    Some(Usage { input_tokens: input, cached_input_tokens: cached, output_tokens: cand.saturating_add(thoughts) })
}
