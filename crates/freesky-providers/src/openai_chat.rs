//! OpenAI Chat Completions API adapter (`POST {base}/chat/completions`).
//!
//! Tolerates real-world OpenAI-compatible servers (Ollama, LM Studio, vLLM,
//! OpenRouter): images go in a following user message rather than tool messages,
//! tool calls may arrive fragmented or whole, arguments may be JSON objects,
//! and call IDs or usage may be absent.

use std::collections::{BTreeMap, VecDeque};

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
        build_client, coordinate_space_for, data_url, map_http_error, map_reqwest_error, map_stream_error_payload,
        normalize_base_url, resolve_key, synthetic_call_id, validate_model_name,
    },
    params::UnsupportedParams,
    sse::SseParser,
};

const MAX_PARAM_RETRIES: usize = 3;

pub(crate) struct OpenaiChatVision {
    client: reqwest::Client,
    base_url: String,
    model: String,
    key: Option<String>,
    keyless: bool,
    speed: ModelSpeed,
    coordinates: CoordinateSpace,
    unsupported: UnsupportedParams,
}

impl OpenaiChatVision {
    pub(crate) fn new(
        provider: &Provider,
        model: &ModelRef,
        key: Option<String>,
        speed: ModelSpeed,
    ) -> Result<Self, ModelError> {
        Ok(Self {
            client: build_client()?,
            base_url: normalize_base_url(&provider.base_url)?,
            model: validate_model_name(model)?,
            key: resolve_key(provider, key)?,
            keyless: provider.keyless,
            speed,
            coordinates: coordinate_space_for(model),
            unsupported: UnsupportedParams::default(),
        })
    }

    fn chosen_effort(&self) -> Option<(&'static str, &'static str)> {
        if self.unsupported.is_rejected("reasoning_effort") {
            return None;
        }
        let lower = self.model.to_ascii_lowercase();
        let rejects_none = lower.starts_with("o1")
            || lower.starts_with("o3")
            || lower.starts_with("o4")
            || lower.contains("astra")
            || lower.contains("sol");
        let rejects_minimal = lower.starts_with("o1")
            || lower.starts_with("o3")
            || lower.starts_with("o4")
            || lower.contains("6.1-sol")
            || lower.contains("6.3-astra");

        match self.speed {
            ModelSpeed::Default => {
                if !self.unsupported.is_rejected("effort_low") {
                    Some(("low", "effort_low"))
                } else {
                    None
                }
            }
            ModelSpeed::Fastest => {
                if !rejects_none && !self.unsupported.is_rejected("effort_none") {
                    Some(("none", "effort_none"))
                } else if !rejects_minimal && !self.unsupported.is_rejected("effort_minimal") {
                    Some(("minimal", "effort_minimal"))
                } else if !self.unsupported.is_rejected("effort_low") {
                    Some(("low", "effort_low"))
                } else {
                    None
                }
            }
        }
    }

    fn build_body(&self, request: &ModelRequest) -> (Value, Vec<(&'static str, &'static [&'static str])>) {
        let mut body = serde_json::Map::new();
        let mut sent_optional: Vec<(&'static str, &'static [&'static str])> = Vec::new();

        body.insert("model".into(), json!(self.model));
        body.insert("stream".into(), json!(true));

        if !self.unsupported.is_rejected("stream_options") {
            body.insert("stream_options".into(), json!({ "include_usage": true }));
            sent_optional.push(("stream_options", &["stream_options", "include_usage"]));
        }

        if request.max_output_tokens > 0 {
            if self.unsupported.is_rejected("max_tokens") {
                body.insert("max_completion_tokens".into(), json!(request.max_output_tokens));
            } else {
                body.insert("max_tokens".into(), json!(request.max_output_tokens));
                sent_optional.push(("max_tokens", &["max_tokens"]));
            }
        }

        if let Some((effort, effort_key)) = self.chosen_effort() {
            body.insert("reasoning_effort".into(), json!(effort));
            match effort_key {
                "effort_none" => sent_optional.push(("effort_none", &["'none'", "\"none\"", "reasoning_effort"])),
                "effort_minimal" => {
                    sent_optional.push(("effort_minimal", &["'minimal'", "\"minimal\"", "reasoning_effort"]));
                }
                _ => {}
            }
            sent_optional.push(("reasoning_effort", &["reasoning_effort"]));
        }

        // Keyless local servers (Ollama, LM Studio) do not have a priority service tier.
        if self.speed == ModelSpeed::Fastest && !self.keyless && !self.unsupported.is_rejected("service_tier") {
            body.insert("service_tier".into(), json!("priority"));
            sent_optional.push(("service_tier", &["service_tier", "priority"]));
        }

        if !request.tools.is_empty() {
            let tools: Vec<Value> = request
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": t.name,
                            "description": t.description,
                            "parameters": t.parameters,
                        }
                    })
                })
                .collect();
            body.insert("tools".into(), Value::Array(tools));
        }

        body.insert("messages".into(), Value::Array(build_messages(&request.system, &request.turns)));
        (Value::Object(body), sent_optional)
    }

    fn record_400_rejection(&self, body: &str, sent_optional: &[(&'static str, &'static [&'static str])]) -> bool {
        let lower = body.to_ascii_lowercase();
        let mentions_effort = lower.contains("reasoning_effort")
            || lower.contains("'none'")
            || lower.contains("\"none\"")
            || lower.contains("'minimal'")
            || lower.contains("\"minimal\"");
        let value_rejected = mentions_effort
            && !lower.contains("unsupported_parameter")
            && (lower.contains("unsupported_value")
                || lower.contains("invalid_value")
                || lower.contains("'none'")
                || lower.contains("\"none\"")
                || lower.contains("'minimal'")
                || lower.contains("\"minimal\""));
        if value_rejected {
            for &(key, _) in sent_optional {
                if key == "effort_none" || key == "effort_minimal" {
                    return self.unsupported.mark_rejected(key);
                }
            }
        }
        let param_candidates: Vec<_> =
            sent_optional.iter().copied().filter(|(k, _)| !k.starts_with("effort_")).collect();
        self.unsupported.record_from_400(body, &param_candidates)
    }
}

fn build_messages(system: &str, turns: &[Turn]) -> Vec<Value> {
    let mut messages = Vec::new();
    if !system.is_empty() {
        messages.push(json!({ "role": "system", "content": system }));
    }

    for turn in turns {
        match turn {
            Turn::User(parts) => {
                if !parts.is_empty() {
                    messages.push(user_message(parts));
                }
            }
            Turn::Assistant { text, calls, provider_state } => {
                let mut msg = serde_json::Map::new();
                msg.insert("role".into(), json!("assistant"));
                if text.is_empty() && !calls.is_empty() {
                    msg.insert("content".into(), Value::Null);
                } else {
                    msg.insert("content".into(), json!(text));
                }
                if !calls.is_empty() {
                    let tc: Vec<Value> = calls
                        .iter()
                        .map(|c| {
                            let arguments = serde_json::to_string(&c.arguments).unwrap_or_else(|_| "{}".into());
                            json!({
                                "id": c.id,
                                "type": "function",
                                "function": {
                                    "name": c.name,
                                    "arguments": arguments,
                                }
                            })
                        })
                        .collect();
                    msg.insert("tool_calls".into(), Value::Array(tc));
                }
                if let Some(state) = provider_state
                    && state.get("provider").and_then(Value::as_str) == Some("openai_chat")
                    && let Some(details) = state.get("reasoning_details")
                {
                    msg.insert("reasoning_details".into(), details.clone());
                }
                messages.push(Value::Object(msg));
            }
            Turn::ToolResults { results, then } => {
                for res in results {
                    let content = if res.is_error { format!("Error: {}", res.text) } else { res.text.clone() };
                    messages.push(json!({
                        "role": "tool",
                        "tool_call_id": res.call_id,
                        "content": content,
                    }));
                }
                // Many OpenAI-compatible servers reject images in role:"tool" messages,
                // so follow-up screen captures always travel in a user message.
                if !then.is_empty() {
                    messages.push(user_message(then));
                }
            }
        }
    }
    messages
}

fn user_message(parts: &[Part]) -> Value {
    if let [Part::Text(text)] = parts {
        return json!({ "role": "user", "content": text });
    }
    let content: Vec<Value> = parts
        .iter()
        .map(|part| match part {
            Part::Text(text) => json!({ "type": "text", "text": text }),
            Part::Image(img) => json!({
                "type": "image_url",
                "image_url": { "url": data_url(img) },
            }),
        })
        .collect();
    json!({ "role": "user", "content": content })
}

#[async_trait]
impl VisionModel for OpenaiChatVision {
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

        let url = format!("{}/chat/completions", self.base_url);
        let mut attempts = 0;

        let response = loop {
            let (body, sent_optional) = self.build_body(&request);
            let mut req = self.client.post(&url).header("accept", "text/event-stream").json(&body);
            if let Some(key) = &self.key {
                req = req.bearer_auth(key);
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
                tracing::debug!(attempt = attempts, "retrying OpenAI Chat request without rejected parameter");
                continue;
            }

            return Err(map_http_error(status, &headers, &err_body, &self.model, self.key.as_deref()));
        };

        let state = ChatStreamState {
            bytes: Box::pin(response.bytes_stream()),
            parser: SseParser::new(),
            cancel,
            model: self.model.clone(),
            key: self.key.clone(),
            pending: VecDeque::new(),
            calls: BTreeMap::new(),
            next_synthetic_index: 0,
            reasoning_details: Vec::new(),
            usage: None,
            saw_finish: false,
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
                            if st.saw_finish {
                                st.finalize_stream();
                            } else {
                                st.finished = true;
                                st.pending
                                    .push_back(Err(ModelError::Protocol("stream ended before completion".into())));
                            }
                        }
                    }
                }
            }
        });

        Ok(Box::pin(s))
    }
}

struct ChatToolCall {
    id: String,
    name: String,
    args_buf: String,
    args_object: Option<Value>,
    emitted: bool,
}

type ByteStream = std::pin::Pin<Box<dyn futures_util::Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send>>;

struct ChatStreamState {
    bytes: ByteStream,
    parser: SseParser,
    cancel: CancellationToken,
    model: String,
    key: Option<String>,
    pending: VecDeque<Result<ModelEvent, ModelError>>,
    calls: BTreeMap<u64, ChatToolCall>,
    next_synthetic_index: u64,
    reasoning_details: Vec<Value>,
    usage: Option<Usage>,
    saw_finish: bool,
    finished: bool,
}

impl ChatStreamState {
    fn handle_sse(&mut self, data: &str) {
        if self.finished {
            return;
        }
        let trimmed = data.trim();
        if trimmed.is_empty() {
            return;
        }
        if trimmed == "[DONE]" {
            self.finalize_stream();
            return;
        }

        let val: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => {
                self.finished = true;
                self.pending.push_back(Err(ModelError::Protocol("malformed JSON in Chat Completions stream".into())));
                return;
            }
        };

        if let Some(err) = val.get("error") {
            let code = err
                .get("code")
                .and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_i64().map(|n| n.to_string())))
                .or_else(|| err.get("type").and_then(Value::as_str).map(str::to_string));
            let msg = err.get("message").and_then(Value::as_str).unwrap_or("stream error");
            self.finished = true;
            self.pending.push_back(Err(map_stream_error_payload(
                code.as_deref(),
                msg,
                &self.model,
                self.key.as_deref(),
            )));
            return;
        }

        if let Some(usage) = val.get("usage").and_then(parse_chat_usage) {
            self.usage = Some(usage);
        }

        let Some(choices) = val.get("choices").and_then(Value::as_array) else {
            return;
        };
        let Some(choice) = choices.first() else {
            return;
        };

        // Some local servers put whole tool_calls under `message` instead of `delta`.
        let delta = choice.get("delta").or_else(|| choice.get("message"));
        if let Some(delta) = delta {
            if let Some(content) = delta.get("content").and_then(Value::as_str)
                && !content.is_empty()
            {
                self.pending.push_back(Ok(ModelEvent::TextDelta(content.to_string())));
            }
            if let Some(details) = delta.get("reasoning_details").and_then(Value::as_array) {
                self.reasoning_details.extend(details.iter().cloned());
            }
            if let Some(tool_calls) = delta.get("tool_calls").and_then(Value::as_array) {
                for tc in tool_calls {
                    self.ingest_tool_call_delta(tc);
                    if self.finished {
                        return;
                    }
                }
            }
        }

        if choice.get("finish_reason").and_then(Value::as_str).is_some() {
            self.saw_finish = true;
            self.flush_pending_calls();
        }
    }

    fn ingest_tool_call_delta(&mut self, tc: &Value) {
        let id_delta = tc.get("id").and_then(Value::as_str).unwrap_or("");
        let func = tc.get("function");
        let name_delta = func.and_then(|f| f.get("name")).and_then(Value::as_str).unwrap_or("");

        let numbered = tc.get("index").and_then(Value::as_u64).filter(|i| {
            // Some Ollama versions number every call 0. A new id then means a new call.
            let taken = |c: &ChatToolCall| !id_delta.is_empty() && !c.id.is_empty() && c.id != id_delta;
            !self.calls.get(i).is_some_and(taken)
        });
        let idx = if let Some(i) = numbered {
            self.next_synthetic_index = self.next_synthetic_index.max(i + 1);
            i
        } else if !id_delta.is_empty() {
            if let Some((&existing, _)) = self.calls.iter().find(|(_, c)| c.id == id_delta) {
                existing
            } else {
                let i = self.next_synthetic_index;
                self.next_synthetic_index += 1;
                i
            }
        } else if !name_delta.is_empty() || self.calls.is_empty() {
            let i = self.next_synthetic_index;
            self.next_synthetic_index += 1;
            i
        } else {
            *self.calls.keys().next_back().unwrap_or(&0)
        };

        // Starting a later tool call implies all earlier calls are complete.
        let earlier: Vec<u64> = self.calls.keys().copied().filter(|&k| k < idx).collect();
        for prev in earlier {
            self.flush_call(prev);
            if self.finished {
                return;
            }
        }

        let entry = self.calls.entry(idx).or_insert_with(|| ChatToolCall {
            id: String::new(),
            name: String::new(),
            args_buf: String::new(),
            args_object: None,
            emitted: false,
        });

        if !id_delta.is_empty() && entry.id.is_empty() {
            entry.id = id_delta.to_string();
        }
        if !name_delta.is_empty() {
            entry.name.push_str(name_delta);
        }

        if let Some(args) = func.and_then(|f| f.get("arguments")) {
            if args.is_object() {
                entry.args_object = Some(args.clone());
            } else if let Some(s) = args.as_str() {
                entry.args_buf.push_str(s);
            }
        }

        self.try_emit_early(idx);
    }

    /// Emits a tool call the instant its JSON object is complete so execution overlaps streaming.
    fn try_emit_early(&mut self, idx: u64) {
        let Some(call) = self.calls.get_mut(&idx) else {
            return;
        };
        if call.emitted || call.name.is_empty() {
            return;
        }
        let arguments = if let Some(obj) = call.args_object.take() {
            Some(obj)
        } else if is_complete_json_object(&call.args_buf) {
            match serde_json::from_str::<Value>(call.args_buf.trim()) {
                Ok(v) if v.is_object() => Some(v),
                _ => None,
            }
        } else {
            None
        };

        if let Some(arguments) = arguments {
            let id = if call.id.is_empty() { synthetic_call_id() } else { call.id.clone() };
            let name = call.name.clone();
            call.emitted = true;
            self.emit_call(ToolCall { id, name, arguments });
        }
    }

    fn flush_call(&mut self, idx: u64) {
        let Some(call) = self.calls.get_mut(&idx) else {
            return;
        };
        if call.emitted {
            return;
        }
        let arguments = if let Some(obj) = call.args_object.take() {
            obj
        } else {
            let trimmed = call.args_buf.trim();
            if trimmed.is_empty() {
                json!({})
            } else {
                match serde_json::from_str::<Value>(trimmed) {
                    Ok(v) => v,
                    Err(_) => {
                        self.finished = true;
                        self.pending.push_back(Err(ModelError::Protocol("invalid JSON in tool call arguments".into())));
                        return;
                    }
                }
            }
        };
        let id = if call.id.is_empty() { synthetic_call_id() } else { call.id.clone() };
        let name = call.name.clone();
        call.emitted = true;
        if !name.is_empty() {
            self.emit_call(ToolCall { id, name, arguments });
        }
    }

    fn emit_call(&mut self, call: ToolCall) {
        // Before the call, so a reply cut short can still be continued.
        self.push_state();
        self.pending.push_back(Ok(ModelEvent::ToolCall(call)));
    }

    fn push_state(&mut self) {
        if !self.reasoning_details.is_empty() {
            let state = json!({ "provider": "openai_chat", "reasoning_details": self.reasoning_details });
            self.pending.push_back(Ok(ModelEvent::ProviderState(state)));
        }
    }

    fn flush_pending_calls(&mut self) {
        let keys: Vec<u64> = self.calls.keys().copied().collect();
        for idx in keys {
            self.flush_call(idx);
            if self.finished {
                return;
            }
        }
    }

    fn finalize_stream(&mut self) {
        if self.finished {
            return;
        }
        self.flush_pending_calls();
        if self.finished {
            return;
        }
        self.push_state();
        if let Some(usage) = self.usage.take() {
            self.pending.push_back(Ok(ModelEvent::Usage(usage)));
        }
        self.finished = true;
        self.pending.push_back(Ok(ModelEvent::Done));
    }
}

fn is_complete_json_object(s: &str) -> bool {
    let trimmed = s.trim();
    if !trimmed.starts_with('{') || !trimmed.ends_with('}') {
        return false;
    }
    let mut depth: i32 = 0;
    let mut in_string = false;
    let mut escaped = false;
    for (i, ch) in trimmed.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return i + ch.len_utf8() == trimmed.len();
                }
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    false
}

fn parse_chat_usage(u: &Value) -> Option<Usage> {
    let input = u.get("prompt_tokens").and_then(Value::as_u64)?;
    let output = u.get("completion_tokens").and_then(Value::as_u64).unwrap_or(0);
    let cached = u.pointer("/prompt_tokens_details/cached_tokens").and_then(Value::as_u64).unwrap_or(0);
    Some(Usage { input_tokens: input, cached_input_tokens: cached, output_tokens: output })
}
