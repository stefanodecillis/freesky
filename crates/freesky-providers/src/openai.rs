//! OpenAI Responses API adapter (`POST {base}/responses`).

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
        build_client, coordinate_space_for, data_url, map_http_error, map_reqwest_error, map_stream_error_payload,
        normalize_base_url, resolve_key, synthetic_call_id, validate_model_name,
    },
    params::UnsupportedParams,
    sse::SseParser,
};

const MAX_PARAM_RETRIES: usize = 3;

pub(crate) struct OpenaiVision {
    client: reqwest::Client,
    base_url: String,
    model: String,
    key: Option<String>,
    speed: ModelSpeed,
    coordinates: CoordinateSpace,
    /// A ChatGPT plan pays, and takes less than the plain API does.
    on_plan: bool,
    unsupported: UnsupportedParams,
}

/// Plans take tools only in a namespace.
const NAMESPACE: &str = "computer";

impl OpenaiVision {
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
            on_plan: provider.account.is_some(),
            unsupported: UnsupportedParams::default(),
        })
    }

    fn chosen_effort(&self) -> Option<(&'static str, &'static str)> {
        if self.unsupported.is_rejected("reasoning") {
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
        body.insert("store".into(), json!(false));
        body.insert("stream".into(), json!(true));

        if request.max_output_tokens > 0 && !self.on_plan {
            body.insert("max_output_tokens".into(), json!(request.max_output_tokens));
        }
        if !request.system.is_empty() {
            body.insert("instructions".into(), json!(request.system));
        }
        if !self.unsupported.is_rejected("include") {
            body.insert("include".into(), json!(["reasoning.encrypted_content"]));
            sent_optional.push(("include", &["include", "encrypted_content"]));
        }

        if let Some((effort, effort_key)) = self.chosen_effort() {
            body.insert("reasoning".into(), json!({ "effort": effort }));
            // Order matters: check value rejection before stripping the whole reasoning object.
            match effort_key {
                "effort_none" => {
                    sent_optional.push(("effort_none", &["'none'", "\"none\"", "reasoning.effort"]));
                }
                "effort_minimal" => {
                    sent_optional.push(("effort_minimal", &["'minimal'", "\"minimal\"", "reasoning.effort"]));
                }
                _ => {}
            }
            sent_optional.push(("reasoning", &["reasoning"]));
        }

        if self.speed == ModelSpeed::Fastest && !self.on_plan && !self.unsupported.is_rejected("service_tier") {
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
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters,
                    })
                })
                .collect();
            let tools = if self.on_plan {
                let what = "Sees and operates the user's computer.";
                vec![json!({"type": "namespace", "name": NAMESPACE, "description": what, "tools": tools})]
            } else {
                tools
            };
            body.insert("tools".into(), Value::Array(tools));
        }

        let mut input = build_input_items(&request.turns);
        if self.on_plan {
            for item in input.iter_mut().filter(|item| item["type"] == "function_call") {
                item["namespace"] = json!(NAMESPACE);
            }
        }
        body.insert("input".into(), Value::Array(input));
        (Value::Object(body), sent_optional)
    }

    fn record_400_rejection(&self, body: &str, sent_optional: &[(&'static str, &'static [&'static str])]) -> bool {
        let lower = body.to_ascii_lowercase();
        let mentions_effort = lower.contains("effort")
            || lower.contains("reasoning")
            || lower.contains("'none'")
            || lower.contains("\"none\"")
            || lower.contains("'minimal'")
            || lower.contains("\"minimal\"");
        // If an effort value was rejected (unsupported_value), downgrade effort without dropping reasoning yet.
        let value_rejected = mentions_effort
            && (lower.contains("unsupported_value")
                || lower.contains("invalid_value")
                || lower.contains("not supported")
                || lower.contains("invalid"));
        if value_rejected && !lower.contains("unsupported_parameter") {
            for &(key, _) in sent_optional {
                if key == "effort_none" || key == "effort_minimal" {
                    return self.unsupported.mark_rejected(key);
                }
            }
        }
        // Filter out effort_none/effort_minimal when checking generic parameter rejection so
        // an error naming "reasoning" as an unsupported parameter disables the whole field.
        let param_candidates: Vec<_> =
            sent_optional.iter().copied().filter(|(k, _)| !k.starts_with("effort_")).collect();
        self.unsupported.record_from_400(body, &param_candidates)
    }
}

fn build_input_items(turns: &[Turn]) -> Vec<Value> {
    let mut items = Vec::new();
    for turn in turns {
        match turn {
            Turn::User(parts) => {
                if !parts.is_empty() {
                    items.push(user_message_item(parts));
                }
            }
            Turn::Assistant { text, calls, provider_state } => {
                if let Some(state) = provider_state
                    && state.get("provider").and_then(Value::as_str) == Some("openai_responses")
                    && let Some(reasoning) = state.get("reasoning").and_then(Value::as_array)
                {
                    for item in reasoning {
                        items.push(item.clone());
                    }
                }
                if !text.is_empty() {
                    items.push(json!({
                        "type": "message",
                        "role": "assistant",
                        "content": [{ "type": "output_text", "text": text }],
                    }));
                }
                for call in calls {
                    let arguments = serde_json::to_string(&call.arguments).unwrap_or_else(|_| "{}".into());
                    items.push(json!({
                        "type": "function_call",
                        "call_id": call.id,
                        "name": call.name,
                        "arguments": arguments,
                    }));
                }
            }
            Turn::ToolResults { results, then } => {
                for res in results {
                    let output = if res.is_error { format!("Error: {}", res.text) } else { res.text.clone() };
                    items.push(json!({
                        "type": "function_call_output",
                        "call_id": res.call_id,
                        "output": output,
                    }));
                }
                if !then.is_empty() {
                    items.push(user_message_item(then));
                }
            }
        }
    }
    items
}

fn user_message_item(parts: &[Part]) -> Value {
    let content: Vec<Value> = parts
        .iter()
        .map(|part| match part {
            Part::Text(text) => json!({ "type": "input_text", "text": text }),
            Part::Image(img) => json!({ "type": "input_image", "image_url": data_url(img) }),
        })
        .collect();
    json!({
        "type": "message",
        "role": "user",
        "content": content,
    })
}

#[async_trait]
impl VisionModel for OpenaiVision {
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

        let url = format!("{}/responses", self.base_url);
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
                tracing::debug!(attempt = attempts, "retrying OpenAI Responses request without rejected parameter");
                continue;
            }

            return Err(map_http_error(status, &headers, &err_body, &self.model, self.key.as_deref()));
        };

        let state = ResponsesStreamState {
            bytes: Box::pin(response.bytes_stream()),
            parser: SseParser::new(),
            cancel,
            model: self.model.clone(),
            key: self.key.clone(),
            pending: VecDeque::new(),
            calls_by_index: HashMap::new(),
            index_by_item_id: HashMap::new(),
            emitted_call_ids: HashSet::new(),
            reasoning_items: Vec::new(),
            seen_reasoning_ids: HashSet::new(),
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
                            st.finished = true;
                            st.pending
                                .push_back(Err(ModelError::Protocol("stream ended before response completed".into())));
                        }
                    }
                }
            }
        });

        Ok(Box::pin(s))
    }
}

struct PendingCall {
    call_id: String,
    name: String,
    args_buf: String,
    emitted: bool,
}

type ByteStream = std::pin::Pin<Box<dyn futures_util::Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Send>>;

struct ResponsesStreamState {
    bytes: ByteStream,
    parser: SseParser,
    cancel: CancellationToken,
    model: String,
    key: Option<String>,
    pending: VecDeque<Result<ModelEvent, ModelError>>,
    calls_by_index: HashMap<u64, PendingCall>,
    index_by_item_id: HashMap<String, u64>,
    emitted_call_ids: HashSet<String>,
    reasoning_items: Vec<Value>,
    seen_reasoning_ids: HashSet<String>,
    finished: bool,
}

impl ResponsesStreamState {
    fn handle_sse(&mut self, data: &str) {
        if self.finished {
            return;
        }
        let trimmed = data.trim();
        if trimmed.is_empty() || trimmed == "[DONE]" {
            return;
        }
        let val: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => {
                self.finished = true;
                self.pending.push_back(Err(ModelError::Protocol("malformed JSON in OpenAI Responses stream".into())));
                return;
            }
        };

        let event_type = val.get("type").and_then(Value::as_str).unwrap_or("");
        match event_type {
            "response.output_text.delta" | "response.refusal.delta" => {
                if let Some(delta) = val.get("delta").and_then(Value::as_str)
                    && !delta.is_empty()
                {
                    self.pending.push_back(Ok(ModelEvent::TextDelta(delta.to_string())));
                }
            }
            "response.output_item.added" => {
                if let Some(item) = val.get("item")
                    && item.get("type").and_then(Value::as_str) == Some("function_call")
                {
                    let idx =
                        val.get("output_index").and_then(Value::as_u64).unwrap_or(self.calls_by_index.len() as u64);
                    let call_id = item
                        .get("call_id")
                        .or_else(|| item.get("id"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let name = item.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                    if let Some(item_id) = item.get("id").and_then(Value::as_str) {
                        self.index_by_item_id.insert(item_id.to_string(), idx);
                    }
                    self.calls_by_index
                        .insert(idx, PendingCall { call_id, name, args_buf: String::new(), emitted: false });
                }
            }
            "response.function_call_arguments.delta" => {
                if let Some(delta) = val.get("delta").and_then(Value::as_str)
                    && let Some(idx) = self.resolve_index(&val)
                    && let Some(call) = self.calls_by_index.get_mut(&idx)
                {
                    call.args_buf.push_str(delta);
                }
            }
            "response.function_call_arguments.done" => {
                let idx = self.resolve_index(&val);
                let explicit_args = val.get("arguments");
                if let Some(idx) = idx
                    && let Some(call) = self.calls_by_index.get_mut(&idx)
                {
                    if call.emitted {
                        return;
                    }
                    if call.name.is_empty()
                        && let Some(name) = val.get("name").and_then(Value::as_str)
                    {
                        call.name = name.to_string();
                    }
                    if call.call_id.is_empty()
                        && let Some(cid) = val.get("call_id").or_else(|| val.get("item_id")).and_then(Value::as_str)
                    {
                        call.call_id = cid.to_string();
                    }
                    let parsed = parse_arguments(explicit_args, &call.args_buf);
                    match parsed {
                        Ok(arguments) => {
                            let id = if call.call_id.is_empty() { synthetic_call_id() } else { call.call_id.clone() };
                            let name = call.name.clone();
                            call.emitted = true;
                            self.emit_call(ToolCall { id, name, arguments });
                        }
                        Err(e) => {
                            self.finished = true;
                            self.pending.push_back(Err(e));
                        }
                    }
                } else if let Some(name) = val.get("name").and_then(Value::as_str) {
                    let id = val
                        .get("call_id")
                        .or_else(|| val.get("item_id"))
                        .and_then(Value::as_str)
                        .unwrap_or("call_0")
                        .to_string();
                    if !self.emitted_call_ids.contains(&id) {
                        match parse_arguments(explicit_args, "") {
                            Ok(arguments) => {
                                self.emit_call(ToolCall { id, name: name.to_string(), arguments });
                            }
                            Err(e) => {
                                self.finished = true;
                                self.pending.push_back(Err(e));
                            }
                        }
                    }
                }
            }
            "response.output_item.done" => {
                if let Some(item) = val.get("item") {
                    match item.get("type").and_then(Value::as_str) {
                        Some("function_call") => {
                            let idx = val.get("output_index").and_then(Value::as_u64);
                            self.emit_call_item(item, idx);
                        }
                        Some("reasoning") => {
                            self.capture_reasoning(item);
                        }
                        _ => {}
                    }
                }
            }
            "response.completed" | "response.incomplete" => {
                if let Some(resp) = val.get("response") {
                    if let Some(outputs) = resp.get("output").and_then(Value::as_array) {
                        for (i, item) in outputs.iter().enumerate() {
                            match item.get("type").and_then(Value::as_str) {
                                Some("reasoning") => self.capture_reasoning(item),
                                Some("function_call") => self.emit_call_item(item, Some(i as u64)),
                                _ => {}
                            }
                        }
                    }
                    if self.finished {
                        return;
                    }
                    self.push_state();
                    if let Some(usage) = resp.get("usage").and_then(parse_responses_usage) {
                        self.pending.push_back(Ok(ModelEvent::Usage(usage)));
                    }
                }
                self.finished = true;
                self.pending.push_back(Ok(ModelEvent::Done));
            }
            "response.failed" => {
                let err = val.pointer("/response/error").or_else(|| val.get("error"));
                let code = err.and_then(|e| e.get("code")).and_then(Value::as_str);
                let msg = err.and_then(|e| e.get("message")).and_then(Value::as_str).unwrap_or("response failed");
                self.finished = true;
                self.pending.push_back(Err(map_stream_error_payload(code, msg, &self.model, self.key.as_deref())));
            }
            "error" => {
                let err = val.get("error").unwrap_or(&val);
                let code = err.get("code").or_else(|| err.get("type")).and_then(Value::as_str);
                let msg = err.get("message").and_then(Value::as_str).unwrap_or("stream error");
                self.finished = true;
                self.pending.push_back(Err(map_stream_error_payload(code, msg, &self.model, self.key.as_deref())));
            }
            _ => {}
        }
    }

    fn emit_call(&mut self, call: ToolCall) {
        self.emitted_call_ids.insert(call.id.clone());
        // Before the call, so a reply cut short can still be continued.
        self.push_state();
        self.pending.push_back(Ok(ModelEvent::ToolCall(call)));
    }

    fn push_state(&mut self) {
        if !self.reasoning_items.is_empty() {
            let state = json!({ "provider": "openai_responses", "reasoning": self.reasoning_items });
            self.pending.push_back(Ok(ModelEvent::ProviderState(state)));
        }
    }

    fn resolve_index(&self, val: &Value) -> Option<u64> {
        if let Some(idx) = val.get("output_index").and_then(Value::as_u64) {
            return Some(idx);
        }
        if let Some(item_id) = val.get("item_id").and_then(Value::as_str) {
            return self.index_by_item_id.get(item_id).copied();
        }
        None
    }

    fn emit_call_item(&mut self, item: &Value, idx: Option<u64>) {
        if let Some(i) = idx
            && self.calls_by_index.get(&i).is_some_and(|c| c.emitted)
        {
            return;
        }
        let id = item
            .get("call_id")
            .or_else(|| item.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(synthetic_call_id);
        if self.emitted_call_ids.contains(&id) {
            return;
        }
        let name = item.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        if name.is_empty() {
            return;
        }
        let buffered = idx.and_then(|i| self.calls_by_index.get(&i)).map(|c| c.args_buf.as_str()).unwrap_or("");
        match parse_arguments(item.get("arguments"), buffered) {
            Ok(arguments) => {
                if let Some(i) = idx
                    && let Some(c) = self.calls_by_index.get_mut(&i)
                {
                    c.emitted = true;
                }
                self.emit_call(ToolCall { id, name, arguments });
            }
            Err(e) => {
                self.finished = true;
                self.pending.push_back(Err(e));
            }
        }
    }

    fn capture_reasoning(&mut self, item: &Value) {
        if let Some(id) = item.get("id").and_then(Value::as_str) {
            if self.seen_reasoning_ids.contains(id) {
                // Replace if the completed event carries encrypted_content that was missing earlier.
                if item.get("encrypted_content").is_some()
                    && let Some(slot) =
                        self.reasoning_items.iter_mut().find(|r| r.get("id").and_then(Value::as_str) == Some(id))
                {
                    *slot = sanitize_reasoning_item(item);
                }
                return;
            }
            self.seen_reasoning_ids.insert(id.to_string());
        }
        self.reasoning_items.push(sanitize_reasoning_item(item));
    }
}

fn sanitize_reasoning_item(item: &Value) -> Value {
    let mut cloned = item.clone();
    // Responses input rejects output-only status values on some proxies; strip it cleanly.
    if let Some(obj) = cloned.as_object_mut() {
        obj.remove("status");
    }
    cloned
}

/// Models write their calls themselves and now and then get one wrong. Another try helps.
pub(crate) fn unreadable_call() -> ModelError {
    ModelError::Server("a command from the model was not valid JSON".into())
}

fn parse_arguments(explicit: Option<&Value>, buffered: &str) -> Result<Value, ModelError> {
    if let Some(val) = explicit {
        if val.is_object() {
            return Ok(val.clone());
        }
        if let Some(s) = val.as_str() {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Ok(json!({}));
            }
            return serde_json::from_str(trimmed).map_err(|_| unreadable_call());
        }
    }
    let trimmed = buffered.trim();
    if trimmed.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(trimmed).map_err(|_| unreadable_call())
}

fn parse_responses_usage(u: &Value) -> Option<Usage> {
    let input = u.get("input_tokens").and_then(Value::as_u64)?;
    let output = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
    let cached = u.pointer("/input_tokens_details/cached_tokens").and_then(Value::as_u64).unwrap_or(0);
    Some(Usage { input_tokens: input, cached_input_tokens: cached, output_tokens: output })
}
