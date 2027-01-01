//! Anthropic Messages API adapter (`POST {base}/messages`).

use std::{
    collections::{HashMap, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
};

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

const ANTHROPIC_VERSION: &str = "2023-06-01";
const MAX_PARAM_RETRIES: usize = 3;

pub(crate) struct AnthropicVision {
    client: reqwest::Client,
    base_url: String,
    model: String,
    key: Option<String>,
    speed: ModelSpeed,
    coordinates: CoordinateSpace,
    unsupported: UnsupportedParams,
}

impl AnthropicVision {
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
            speed,
            coordinates: coordinate_space_for(model),
            unsupported: UnsupportedParams::default(),
        })
    }

    fn supports_fast_mode(&self) -> bool {
        let lower = self.model.to_ascii_lowercase();
        lower.contains("opus-5") || lower.contains("fable-5") || lower.contains("mythos-5")
    }

    /// Also returns what [`build_messages`] does, for the reply to this request.
    fn build_body(&self, request: &ModelRequest) -> (Value, u64, Vec<(&'static str, &'static [&'static str])>) {
        let mut body = serde_json::Map::new();
        let mut sent_optional: Vec<(&'static str, &'static [&'static str])> = Vec::new();
        let allow_cache = !self.unsupported.is_rejected("cache_control");

        body.insert("model".into(), json!(self.model));
        let max_tokens = if request.max_output_tokens > 0 { request.max_output_tokens } else { 4096 };
        body.insert("max_tokens".into(), json!(max_tokens));
        body.insert("stream".into(), json!(true));

        if !self.unsupported.is_rejected("output_config") {
            body.insert("output_config".into(), json!({ "effort": "low" }));
            sent_optional.push(("output_config", &["output_config", "effort"]));
        }

        if self.speed == ModelSpeed::Fastest && self.supports_fast_mode() && !self.unsupported.is_rejected("speed") {
            body.insert("speed".into(), json!("fast"));
            sent_optional.push(("speed", &["speed"]));
        }

        if !request.system.is_empty() {
            if allow_cache {
                body.insert(
                    "system".into(),
                    json!([{
                        "type": "text",
                        "text": request.system,
                        "cache_control": { "type": "ephemeral" },
                    }]),
                );
            } else {
                body.insert("system".into(), json!(request.system));
            }
        }

        if !request.tools.is_empty() {
            let mut tools: Vec<Value> = request
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "input_schema": t.parameters,
                    })
                })
                .collect();
            // They come before the system prompt, whose mark covers them, too.
            if allow_cache
                && request.system.is_empty()
                && let Some(last) = tools.last_mut()
            {
                last["cache_control"] = json!({ "type": "ephemeral" });
            }
            body.insert("tools".into(), Value::Array(tools));
        }

        // Four marks are allowed: the system prompt, these two, and the end of the request.
        let steady = if allow_cache { request.steady } else { [0, 0] };
        let (mut messages, asked) = build_messages(request, steady);
        // With tools it is a step of a task, and the next one begins with all of this.
        if allow_cache
            && !request.tools.is_empty()
            && let Some(last) = messages.last_mut()
        {
            mark_last_cacheable_block(last["content"].as_array_mut().into_iter().flatten());
        }
        if allow_cache {
            sent_optional.push(("cache_control", &["cache_control"]));
        }
        body.insert("messages".into(), Value::Array(messages));

        (Value::Object(body), asked, sent_optional)
    }
}

fn mark_last_cacheable_block<'a>(blocks: impl DoubleEndedIterator<Item = &'a mut Value>) {
    // Thinking blocks cannot hold cache_control; walk back to the last cacheable block.
    if let Some(block) = blocks.rev().find(|block| !is_thinking(block)) {
        block["cache_control"] = json!({ "type": "ephemeral" });
    }
}

fn is_thinking(block: &Value) -> bool {
    matches!(block["type"].as_str(), Some("thinking" | "redacted_thinking"))
}

/// Puts a cache mark where the first `steady` turns end, for each of the two counts. Also
/// returns a fingerprint of all that is asked, by which a reply is known to follow it.
fn build_messages(request: &ModelRequest, steady: [usize; 2]) -> (Vec<Value>, u64) {
    let mut messages: Vec<(String, Vec<Value>)> = Vec::new();
    let mut asked = DefaultHasher::new();
    request.system.hash(&mut asked);
    for tool in &request.tools {
        (&tool.name, &tool.description, &tool.parameters).hash(&mut asked);
    }

    for (n, turn) in request.turns.iter().enumerate() {
        let (role, mut blocks) = match turn {
            Turn::User(parts) => ("user", parts_to_blocks(parts)),
            Turn::Assistant { text, calls, provider_state } => {
                ("assistant", assistant_blocks(text, calls, provider_state.as_ref(), asked.finish()))
            }
            Turn::ToolResults { results, then } => {
                let mut blocks = Vec::new();
                for res in results {
                    let mut tr = serde_json::Map::new();
                    tr.insert("type".into(), json!("tool_result"));
                    tr.insert("tool_use_id".into(), json!(res.call_id));
                    tr.insert("content".into(), json!(res.text));
                    if res.is_error {
                        tr.insert("is_error".into(), json!(true));
                    }
                    blocks.push(Value::Object(tr));
                }
                blocks.extend(parts_to_blocks(then));
                ("user", blocks)
            }
        };

        if blocks.is_empty() {
            continue;
        }
        (role, &blocks).hash(&mut asked);
        if steady.contains(&(n + 1)) {
            mark_last_cacheable_block(blocks.iter_mut());
        }

        // Anthropic requires strictly alternating user/assistant messages.
        if let Some((last_role, last_blocks)) = messages.last_mut()
            && last_role == role
        {
            last_blocks.extend(blocks);
        } else {
            messages.push((role.to_string(), blocks));
        }
    }

    let messages = messages.into_iter().map(|(role, content)| json!({ "role": role, "content": content })).collect();
    (messages, asked.finish())
}

/// The saved reply is replayed as it came whenever it holds exactly the calls being replayed.
/// Signed thinking is refused if anything before it has changed since, such as an old picture
/// that has left or the system prompt. Then it stays out, and with it all thinking that follows.
fn assistant_blocks(text: &str, calls: &[ToolCall], provider_state: Option<&Value>, asked: u64) -> Vec<Value> {
    let saved = provider_state
        .filter(|state| state.get("provider").and_then(Value::as_str) == Some("anthropic"))
        .and_then(|state| state.get("blocks").and_then(Value::as_array));
    let kind = |block: &Value, kind: &str| block.get("type").and_then(Value::as_str) == Some(kind);
    if let Some(saved) = saved {
        let ids = saved.iter().filter(|b| kind(b, "tool_use")).map(|b| b.get("id").and_then(Value::as_str));
        if ids.eq(calls.iter().map(|call| Some(call.id.as_str()))) {
            let unchanged = provider_state.and_then(|state| state["asked"].as_u64()) == Some(asked);
            return saved.iter().filter(|block| unchanged || !is_thinking(block)).cloned().collect();
        }
    }
    let mut blocks = Vec::new();
    if !text.is_empty() {
        blocks.push(json!({ "type": "text", "text": text }));
    }
    blocks.extend(calls.iter().map(tool_use_block));
    blocks
}

fn tool_use_block(call: &ToolCall) -> Value {
    json!({ "type": "tool_use", "id": call.id, "name": call.name, "input": call.arguments })
}

fn parts_to_blocks(parts: &[Part]) -> Vec<Value> {
    parts
        .iter()
        .map(|part| match part {
            Part::Text(text) => json!({ "type": "text", "text": text }),
            Part::Image(img) => json!({
                "type": "image",
                "source": {
                    "type": "base64",
                    "media_type": img.mime,
                    "data": encode_base64(&img.data),
                }
            }),
        })
        .collect()
}

#[async_trait]
impl VisionModel for AnthropicVision {
    fn coordinate_space(&self) -> CoordinateSpace {
        self.coordinates
    }

    fn max_image_edge(&self) -> u32 {
        1568
    }

    async fn stream(&self, request: ModelRequest, cancel: CancellationToken) -> Result<ModelStream, ModelError> {
        if cancel.is_cancelled() {
            return Err(ModelError::Cancelled);
        }

        let url = format!("{}/messages", self.base_url);
        let mut attempts = 0;

        let (response, asked) = loop {
            let (body, asked, sent_optional) = self.build_body(&request);
            let mut req = self
                .client
                .post(&url)
                .header("anthropic-version", ANTHROPIC_VERSION)
                .header("accept", "text/event-stream")
                .json(&body);
            if let Some(key) = &self.key {
                req = req.header("x-api-key", key);
            }

            let resp = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(ModelError::Cancelled),
                res = req.send() => res.map_err(|e| map_reqwest_error(e, self.key.as_deref()))?,
            };

            let status = resp.status();
            if status.is_success() {
                break (resp, asked);
            }

            let headers = resp.headers().clone();
            let err_body = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(ModelError::Cancelled),
                res = resp.text() => res.unwrap_or_default(),
            };

            if status == reqwest::StatusCode::BAD_REQUEST
                && attempts < MAX_PARAM_RETRIES
                && self.unsupported.record_from_400(&err_body, &sent_optional)
            {
                attempts += 1;
                tracing::debug!(attempt = attempts, "retrying Anthropic request without rejected parameter");
                continue;
            }

            return Err(map_http_error(status, &headers, &err_body, &self.model, self.key.as_deref()));
        };

        let state = AnthropicStreamState {
            bytes: Box::pin(response.bytes_stream()),
            parser: SseParser::new(),
            cancel,
            model: self.model.clone(),
            key: self.key.clone(),
            pending: VecDeque::new(),
            blocks: HashMap::new(),
            asked,
            reply: Vec::new(),
            refused: false,
            usage: Usage::default(),
            saw_usage: false,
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
                                st.handle_sse(ev.event.as_deref(), &ev.data);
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
                            Ok(Some(ev)) => st.handle_sse(ev.event.as_deref(), &ev.data),
                            Ok(None) => {}
                            Err(e) => {
                                st.finished = true;
                                return Some((Err(e), st));
                            }
                        }
                        if !st.finished {
                            st.finished = true;
                            st.pending
                                .push_back(Err(ModelError::Protocol("stream ended before message completed".into())));
                        }
                    }
                }
            }
        });

        Ok(Box::pin(s))
    }
}

enum ActiveBlock {
    Text(String),
    ToolUse { id: String, name: String, json_buf: String, initial_input: Option<Value> },
    Thinking { thinking: String, signature: String },
}

type ByteStream = std::pin::Pin<Box<dyn futures_util::Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send>>;

struct AnthropicStreamState {
    bytes: ByteStream,
    parser: SseParser,
    cancel: CancellationToken,
    model: String,
    key: Option<String>,
    pending: VecDeque<Result<ModelEvent, ModelError>>,
    blocks: HashMap<u64, ActiveBlock>,
    /// Fingerprint of what this is the reply to.
    asked: u64,
    /// The finished blocks of this reply, in order.
    reply: Vec<Value>,
    refused: bool,
    usage: Usage,
    saw_usage: bool,
    finished: bool,
}

impl AnthropicStreamState {
    fn handle_sse(&mut self, event: Option<&str>, data: &str) {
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
                self.pending.push_back(Err(ModelError::Protocol("malformed JSON in Anthropic stream".into())));
                return;
            }
        };

        let kind = val.get("type").and_then(Value::as_str).or(event).unwrap_or("");
        match kind {
            "ping" => {}
            "message_start" => {
                if let Some(u) = val.pointer("/message/usage") {
                    self.update_usage(u);
                }
            }
            "content_block_start" => {
                let idx = val.get("index").and_then(Value::as_u64).unwrap_or(0);
                let Some(cb) = val.get("content_block") else {
                    return;
                };
                match cb.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        let text = cb.get("text").and_then(Value::as_str).unwrap_or("").to_string();
                        if !text.is_empty() {
                            self.pending.push_back(Ok(ModelEvent::TextDelta(text.clone())));
                        }
                        self.blocks.insert(idx, ActiveBlock::Text(text));
                    }
                    Some("tool_use") => {
                        let id = cb.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                        let name = cb.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                        let initial_input =
                            cb.get("input").filter(|v| v.as_object().is_some_and(|m| !m.is_empty())).cloned();
                        self.blocks
                            .insert(idx, ActiveBlock::ToolUse { id, name, json_buf: String::new(), initial_input });
                    }
                    Some("thinking") => {
                        let thinking = cb.get("thinking").and_then(Value::as_str).unwrap_or("").to_string();
                        let signature = cb.get("signature").and_then(Value::as_str).unwrap_or("").to_string();
                        self.blocks.insert(idx, ActiveBlock::Thinking { thinking, signature });
                    }
                    Some("redacted_thinking") => {
                        if let Some(data) = cb.get("data").and_then(Value::as_str) {
                            self.reply.push(json!({
                                "type": "redacted_thinking",
                                "data": data,
                            }));
                        }
                    }
                    _ => {}
                }
            }
            "content_block_delta" => {
                let idx = val.get("index").and_then(Value::as_u64).unwrap_or(0);
                let Some(delta) = val.get("delta") else {
                    return;
                };
                match delta.get("type").and_then(Value::as_str) {
                    Some("text_delta") => {
                        if let Some(text) = delta.get("text").and_then(Value::as_str)
                            && !text.is_empty()
                        {
                            if let Some(ActiveBlock::Text(whole)) = self.blocks.get_mut(&idx) {
                                whole.push_str(text);
                            }
                            self.pending.push_back(Ok(ModelEvent::TextDelta(text.to_string())));
                        }
                    }
                    Some("input_json_delta") => {
                        if let Some(part) = delta.get("partial_json").and_then(Value::as_str)
                            && let Some(ActiveBlock::ToolUse { json_buf, .. }) = self.blocks.get_mut(&idx)
                        {
                            json_buf.push_str(part);
                        }
                    }
                    Some("thinking_delta") => {
                        if let Some(text) = delta.get("thinking").and_then(Value::as_str)
                            && let Some(ActiveBlock::Thinking { thinking, .. }) = self.blocks.get_mut(&idx)
                        {
                            thinking.push_str(text);
                        }
                    }
                    Some("signature_delta") => {
                        if let Some(sig) = delta.get("signature").and_then(Value::as_str)
                            && let Some(ActiveBlock::Thinking { signature, .. }) = self.blocks.get_mut(&idx)
                        {
                            signature.push_str(sig);
                        }
                    }
                    _ => {}
                }
            }
            "content_block_stop" => {
                let idx = val.get("index").and_then(Value::as_u64).unwrap_or(0);
                let Some(block) = self.blocks.remove(&idx) else {
                    return;
                };
                match block {
                    ActiveBlock::Text(text) => {
                        if !text.is_empty() {
                            self.reply.push(json!({ "type": "text", "text": text }));
                        }
                    }
                    ActiveBlock::ToolUse { id, name, json_buf, initial_input } => {
                        let trimmed = json_buf.trim();
                        let arguments = if !trimmed.is_empty() {
                            match serde_json::from_str::<Value>(trimmed) {
                                Ok(v) => v,
                                Err(_) => {
                                    self.finished = true;
                                    self.pending.push_back(Err(crate::openai::unreadable_call()));
                                    return;
                                }
                            }
                        } else if let Some(init) = initial_input {
                            init
                        } else {
                            json!({})
                        };
                        let id = if id.is_empty() { synthetic_call_id() } else { id };
                        let call = ToolCall { id, name, arguments };
                        self.reply.push(tool_use_block(&call));
                        // Before the call, so a reply cut short can still be continued.
                        self.push_state();
                        self.pending.push_back(Ok(ModelEvent::ToolCall(call)));
                    }
                    ActiveBlock::Thinking { thinking, signature } => {
                        if !signature.is_empty() {
                            self.reply.push(json!({
                                "type": "thinking",
                                "thinking": thinking,
                                "signature": signature,
                            }));
                        }
                    }
                }
            }
            "message_delta" => {
                self.refused |= val.pointer("/delta/stop_reason").and_then(Value::as_str) == Some("refusal");
                if let Some(u) = val.get("usage") {
                    self.update_usage(u);
                }
            }
            "message_stop" => {
                if !self.reply.is_empty() {
                    self.push_state();
                }
                if self.saw_usage {
                    self.pending.push_back(Ok(ModelEvent::Usage(self.usage)));
                }
                self.finished = true;
                self.pending.push_back(if self.refused {
                    Err(ModelError::BadRequest("the model declined to do this".into()))
                } else {
                    Ok(ModelEvent::Done)
                });
            }
            "error" => {
                let err = val.get("error").unwrap_or(&val);
                let code = err.get("type").and_then(Value::as_str);
                let msg = err.get("message").and_then(Value::as_str).unwrap_or("Anthropic stream error");
                self.finished = true;
                self.pending.push_back(Err(map_stream_error_payload(code, msg, &self.model, self.key.as_deref())));
            }
            _ => {}
        }
    }

    fn push_state(&mut self) {
        let state = json!({ "provider": "anthropic", "asked": self.asked, "blocks": self.reply });
        self.pending.push_back(Ok(ModelEvent::ProviderState(state)));
    }

    fn update_usage(&mut self, u: &Value) {
        self.saw_usage = true;
        let has_input = u.get("input_tokens").is_some()
            || u.get("cache_creation_input_tokens").is_some()
            || u.get("cache_read_input_tokens").is_some();
        if has_input {
            let uncached = u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0);
            let created = u.get("cache_creation_input_tokens").and_then(Value::as_u64).unwrap_or(0);
            let read = u.get("cache_read_input_tokens").and_then(Value::as_u64).unwrap_or(0);
            // Report total input tokens consistently with OpenAI and Gemini.
            self.usage.input_tokens = uncached.saturating_add(created).saturating_add(read);
            self.usage.cached_input_tokens = read;
        }
        if let Some(out) = u.get("output_tokens").and_then(Value::as_u64) {
            self.usage.output_tokens = out;
        }
    }
}
