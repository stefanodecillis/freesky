//! OpenAI Realtime API adapter over WebSocket (`{base}/realtime?model=...`).

use std::{
    collections::{HashMap, HashSet, VecDeque},
    time::Duration,
};

use async_trait::async_trait;
use freesky_api::{
    config::{ModelRef, Provider},
    model::{LiveEvent, LiveInput, LiveModel, LiveSession, LiveSetup, ModelError, ToolCall, Usage},
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::{
    net::TcpStream,
    sync::mpsc,
    time::{Instant, sleep_until},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Message, client::IntoClientRequest, http::HeaderValue},
};
use tokio_util::sync::CancellationToken;

use crate::{
    http::{data_url, ensure_rustls_provider, map_stream_error_payload, resolve_key, validate_model_name},
    ws::{base64_to_pcm16, http_base_to_ws_url, map_ws_error, news, open_in_time, pcm16_to_base64},
};

const SAMPLE_RATE: u32 = 24_000;
/// Reconnect two minutes before OpenAI's 60-minute hard session limit.
const DEFAULT_SESSION_LIFETIME: Duration = Duration::from_secs(58 * 60);
const RECONNECT_GRACE: Duration = Duration::from_secs(20);
const MAX_HISTORY_TURNS: usize = 20;
const MAX_SUMMARY_CHARS: usize = 1600;
const TRANSCRIPTION_MODELS: &[Option<&str>] = &[Some("gpt-4o-mini-transcribe"), Some("whisper-1"), None];

type WsStream = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub(crate) struct OpenaiLive {
    ws_url: String,
    model: String,
    key: Option<String>,
    session_lifetime: Duration,
}

impl OpenaiLive {
    pub(crate) fn new(provider: &Provider, model: &ModelRef, key: Option<String>) -> Result<Self, ModelError> {
        let model_name = validate_model_name(model)?;
        let key = resolve_key(provider, key)?;
        let mut url = http_base_to_ws_url(&provider.base_url)?;
        let base_path = url.path().trim_end_matches('/');
        url.set_path(&format!("{base_path}/realtime"));
        url.query_pairs_mut().clear().append_pair("model", &model_name);
        Ok(Self { ws_url: url.into(), model: model_name, key, session_lifetime: DEFAULT_SESSION_LIFETIME })
    }

    #[cfg(test)]
    pub(crate) fn with_session_lifetime(mut self, duration: Duration) -> Self {
        self.session_lifetime = duration;
        self
    }

    async fn open_and_configure(
        &self,
        setup: &LiveSetup,
        summary: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<WsStream, ModelError> {
        open_in_time(open_and_configure_ws(&self.ws_url, &self.model, self.key.as_deref(), setup, summary, cancel))
            .await
    }
}

#[async_trait]
impl LiveModel for OpenaiLive {
    fn input_rate(&self) -> u32 {
        SAMPLE_RATE
    }

    fn output_rate(&self) -> u32 {
        SAMPLE_RATE
    }

    fn max_image_fps(&self) -> f32 {
        1.0
    }

    async fn connect(&self, setup: LiveSetup, cancel: CancellationToken) -> Result<LiveSession, ModelError> {
        if cancel.is_cancelled() {
            return Err(ModelError::Cancelled);
        }

        let ws = self.open_and_configure(&setup, None, &cancel).await?;

        let (in_tx, in_rx) = mpsc::channel(128);
        let (ev_tx, ev_rx) = mpsc::channel(128);

        let runner = SessionRunner {
            ws_url: self.ws_url.clone(),
            model: self.model.clone(),
            key: self.key.clone(),
            setup,
            session_lifetime: self.session_lifetime,
            cancel,
            in_rx,
            ev_tx,
            response_active: false,
            response_queued: false,
            cancel_sent: false,
            active_audio_item: None,
            silenced_item: None,
            open_calls: HashSet::new(),
            pending_calls: HashMap::new(),
            emitted_calls: HashSet::new(),
            history: VecDeque::new(),
        };

        tokio::spawn(runner.run(ws));
        Ok(LiveSession { input: in_tx, events: ev_rx })
    }
}

async fn open_and_configure_ws(
    ws_url: &str,
    model: &str,
    key: Option<&str>,
    setup: &LiveSetup,
    summary: Option<&str>,
    cancel: &CancellationToken,
) -> Result<WsStream, ModelError> {
    ensure_rustls_provider();

    let mut req = ws_url.into_client_request().map_err(|e| map_ws_error(e, model, key))?;
    if let Some(k) = key {
        let header = HeaderValue::from_str(&format!("Bearer {k}"))
            .map_err(|_| ModelError::BadRequest("API key contains invalid HTTP header characters".into()))?;
        req.headers_mut().insert("authorization", header);
    }

    let (mut ws, _) = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(ModelError::Cancelled),
        res = connect_async(req) => res.map_err(|e| map_ws_error(e, model, key))?,
    };

    // Wait for session.created before sending session.update.
    loop {
        let frame = recv_json(&mut ws, model, key, cancel).await?;
        match frame.get("type").and_then(Value::as_str) {
            Some("session.created") => break,
            Some("error") => return Err(parse_realtime_error(&frame, model, key)),
            _ => {}
        }
    }

    // A server that does not know a setting still gets to talk, without it.
    let mut transcription = TRANSCRIPTION_MODELS.iter().copied();
    let mut listening = Listening { transcription: transcription.next().flatten(), noise_reduction: true };
    let mut configured = false;
    while !configured {
        send_json(&mut ws, &build_session_update(setup, listening), model, key).await?;
        loop {
            let frame = recv_json(&mut ws, model, key, cancel).await?;
            match frame.get("type").and_then(Value::as_str) {
                Some("session.updated") => {
                    configured = true;
                    break;
                }
                Some("error") => {
                    let msg = frame.pointer("/error/message").and_then(Value::as_str).unwrap_or("");
                    let param = frame.pointer("/error/param").and_then(Value::as_str).unwrap_or("");
                    let lower = format!("{param} {msg}").to_ascii_lowercase();
                    if listening.noise_reduction && lower.contains("noise_reduction") {
                        listening.noise_reduction = false;
                    } else if lower.contains("transcription")
                        && let Some(next) = transcription.next()
                    {
                        listening.transcription = next;
                    } else {
                        return Err(parse_realtime_error(&frame, model, key));
                    }
                    tracing::debug!(?listening, "retrying Realtime session.update");
                    break;
                }
                _ => {}
            }
        }
    }

    // Carry over a brief text summary when reconnecting across the 60-minute session limit.
    if let Some(text) = summary
        && !text.is_empty()
    {
        let carry_over = json!({
            "type": "conversation.item.create",
            "item": {
                "type": "message",
                "role": "user",
                "content": [{ "type": "input_text", "text": text }],
            }
        });
        send_json(&mut ws, &carry_over, model, key).await?;
    }

    Ok(ws)
}

/// How the server is to deal with the microphone.
#[derive(Debug, Clone, Copy)]
struct Listening {
    transcription: Option<&'static str>,
    noise_reduction: bool,
}

fn build_session_update(setup: &LiveSetup, listening: Listening) -> Value {
    let modalities = if setup.speak { json!(["audio"]) } else { json!(["text"]) };

    let mut input_audio = serde_json::Map::new();
    input_audio.insert("format".into(), json!({ "type": "audio/pcm", "rate": SAMPLE_RATE }));
    // People stop to think while they say what they want done. A whole sentence still ends at once.
    let mut turns = json!({ "type": "semantic_vad", "eagerness": "low" });
    if let Some(model) = listening.transcription {
        input_audio.insert("transcription".into(), json!({ "model": model }));
        // Left to itself, the server has the model reply to every noise. We ask for a reply once
        // there are words.
        turns["create_response"] = json!(false);
    }
    input_audio.insert("turn_detection".into(), turns);
    if listening.noise_reduction {
        input_audio.insert("noise_reduction".into(), json!({ "type": "far_field" }));
    }

    let mut output_audio = serde_json::Map::new();
    output_audio.insert("format".into(), json!({ "type": "audio/pcm", "rate": SAMPLE_RATE }));
    if let Some(voice) = setup.voice.as_deref().filter(|v| !v.is_empty()) {
        output_audio.insert("voice".into(), json!(voice));
    }

    let mut session = serde_json::Map::new();
    session.insert("type".into(), json!("realtime"));
    session.insert("output_modalities".into(), modalities);
    if !setup.instructions.is_empty() {
        session.insert("instructions".into(), json!(setup.instructions));
    }
    session.insert("audio".into(), json!({ "input": input_audio, "output": output_audio }));

    if !setup.tools.is_empty() {
        let tools: Vec<Value> = setup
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
        session.insert("tools".into(), Value::Array(tools));
    }

    json!({
        "type": "session.update",
        "session": session,
    })
}

struct PendingFnCall {
    call_id: String,
    name: String,
    args_buf: String,
}

struct SessionRunner {
    ws_url: String,
    model: String,
    key: Option<String>,
    setup: LiveSetup,
    session_lifetime: Duration,
    cancel: CancellationToken,
    in_rx: mpsc::Receiver<LiveInput>,
    ev_tx: mpsc::Sender<Result<LiveEvent, ModelError>>,
    response_active: bool,
    response_queued: bool,
    cancel_sent: bool,
    active_audio_item: Option<(String, u32)>,
    /// The reply the user talked over. Its remaining audio is dropped.
    silenced_item: Option<String>,
    /// Calls this connection is still owed a result for.
    open_calls: HashSet<String>,
    pending_calls: HashMap<String, PendingFnCall>,
    emitted_calls: HashSet<String>,
    history: VecDeque<(bool, String)>,
}

impl SessionRunner {
    async fn run(mut self, mut ws: WsStream) {
        let mut reconnect_at = Instant::now() + self.session_lifetime;
        let mut reconnect_pending = false;

        loop {
            if reconnect_pending && !self.response_active {
                match self.reconnect(&mut ws).await {
                    Ok(()) => {
                        reconnect_at = Instant::now() + self.session_lifetime;
                        reconnect_pending = false;
                        continue;
                    }
                    Err(e) => {
                        let _ = self.ev_tx.send(Err(e)).await;
                        break;
                    }
                }
            }

            tokio::select! {
                biased;
                _ = self.cancel.cancelled() => {
                    let _ = ws.close(None).await;
                    break;
                }
                _ = sleep_until(reconnect_at) => {
                    if !self.response_active || reconnect_pending {
                        match self.reconnect(&mut ws).await {
                            Ok(()) => {
                                reconnect_at = Instant::now() + self.session_lifetime;
                                reconnect_pending = false;
                            }
                            Err(e) => {
                                let _ = self.ev_tx.send(Err(e)).await;
                                break;
                            }
                        }
                    } else {
                        // Wait briefly for the active turn to finish before swapping connections.
                        reconnect_pending = true;
                        reconnect_at = Instant::now() + RECONNECT_GRACE;
                    }
                }
                input = self.in_rx.recv() => {
                    let Some(input) = input else {
                        let _ = ws.close(None).await;
                        break;
                    };
                    if let Err(e) = self.handle_input(&mut ws, input).await {
                        let _ = self.ev_tx.send(Err(e)).await;
                        break;
                    }
                }
                msg = ws.next() => {
                    match msg {
                        Some(Ok(Message::Text(text))) => {
                            match self.handle_server_text(&mut ws, text.as_str()).await {
                                Ok(ServerAction::Continue) => {}
                                Ok(ServerAction::Reconnect) => {
                                    match self.reconnect(&mut ws).await {
                                        Ok(()) => {
                                            reconnect_at = Instant::now() + self.session_lifetime;
                                            reconnect_pending = false;
                                        }
                                        Err(e) => {
                                            let _ = self.ev_tx.send(Err(e)).await;
                                            break;
                                        }
                                    }
                                }
                                Err(e) => {
                                    let _ = self.ev_tx.send(Err(e)).await;
                                    break;
                                }
                            }
                        }
                        Some(Ok(Message::Ping(payload))) => {
                            let _ = ws.send(Message::Pong(payload)).await;
                        }
                        Some(Ok(Message::Pong(_))) => {}
                        Some(Ok(Message::Binary(_))) => {}
                        Some(Ok(Message::Close(frame))) => {
                            let reason = frame.as_ref().map(|f| f.reason.as_str()).unwrap_or("");
                            if reason.to_ascii_lowercase().contains("session")
                                && reason.to_ascii_lowercase().contains("expir")
                            {
                                match self.reconnect(&mut ws).await {
                                    Ok(()) => {
                                        reconnect_at = Instant::now() + self.session_lifetime;
                                        reconnect_pending = false;
                                        continue;
                                    }
                                    Err(e) => {
                                        let _ = self.ev_tx.send(Err(e)).await;
                                        break;
                                    }
                                }
                            }
                            let _ = self.ev_tx.send(Err(ModelError::Network("live connection closed by server".into()))).await;
                            break;
                        }
                        Some(Ok(Message::Frame(_))) => {}
                        Some(Err(e)) => {
                            let _ = self.ev_tx.send(Err(map_ws_error(e, &self.model, self.key.as_deref()))).await;
                            break;
                        }
                        None => {
                            let _ = self.ev_tx.send(Err(ModelError::Network("live connection ended unexpectedly".into()))).await;
                            break;
                        }
                    }
                }
            }
        }
    }

    async fn reconnect(&mut self, ws: &mut WsStream) -> Result<(), ModelError> {
        tracing::debug!("reconnecting OpenAI Realtime session");
        let _ = ws.close(None).await;
        let summary = self.build_summary();
        let new_ws = open_in_time(open_and_configure_ws(
            &self.ws_url,
            &self.model,
            self.key.as_deref(),
            &self.setup,
            summary.as_deref(),
            &self.cancel,
        ))
        .await?;
        *ws = new_ws;
        self.response_active = false;
        self.response_queued = false;
        self.cancel_sent = false;
        self.active_audio_item = None;
        self.silenced_item = None;
        self.open_calls.clear();
        self.pending_calls.clear();
        self.emitted_calls.clear();
        Ok(())
    }

    fn record_turn(&mut self, is_user: bool, text: &str) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.history.len() >= MAX_HISTORY_TURNS {
            self.history.pop_front();
        }
        self.history.push_back((is_user, trimmed.to_string()));
    }

    fn build_summary(&self) -> Option<String> {
        if self.history.is_empty() {
            return None;
        }
        let mut total = 0;
        // Newest first, so that what does not fit is the oldest.
        let mut lines: Vec<String> = self
            .history
            .iter()
            .rev()
            .map(|(is_user, text)| format!("{}: {text}", if *is_user { "User" } else { "Assistant" }))
            .take_while(|line| {
                total += line.len() + 1;
                total <= MAX_SUMMARY_CHARS
            })
            .collect();
        if lines.is_empty() {
            return None;
        }
        lines.push("Our conversation so far, continued after a reconnection:".into());
        lines.reverse();
        Some(lines.join("\n"))
    }

    async fn request_response(&mut self, ws: &mut WsStream) -> Result<(), ModelError> {
        if self.response_active {
            self.response_queued = true;
            return Ok(());
        }
        self.response_active = true;
        self.cancel_sent = false;
        send_json(ws, &json!({ "type": "response.create" }), &self.model, self.key.as_deref()).await
    }

    async fn handle_input(&mut self, ws: &mut WsStream, input: LiveInput) -> Result<(), ModelError> {
        match input {
            LiveInput::Audio(samples) => {
                if samples.is_empty() {
                    return Ok(());
                }
                let msg = json!({
                    "type": "input_audio_buffer.append",
                    "audio": pcm16_to_base64(&samples),
                });
                send_json(ws, &msg, &self.model, self.key.as_deref()).await
            }
            LiveInput::Image(img) => {
                let msg = json!({
                    "type": "conversation.item.create",
                    "item": {
                        "type": "message",
                        "role": "user",
                        "content": [{
                            "type": "input_image",
                            "image_url": data_url(&img),
                        }],
                    }
                });
                send_json(ws, &msg, &self.model, self.key.as_deref()).await
            }
            LiveInput::Text(text) => {
                self.record_turn(true, &text);
                let msg = json!({
                    "type": "conversation.item.create",
                    "item": {
                        "type": "message",
                        "role": "user",
                        "content": [{ "type": "input_text", "text": text }],
                    }
                });
                send_json(ws, &msg, &self.model, self.key.as_deref()).await?;
                self.request_response(ws).await
            }
            LiveInput::ToolResult { result, speak } => {
                let output = if result.is_error { format!("Error: {}", result.text) } else { result.text };
                let item = if self.open_calls.remove(&result.call_id) {
                    json!({ "type": "function_call_output", "call_id": result.call_id, "output": output })
                } else {
                    // Answered already, or asked before a reconnection.
                    let text = news(&result.name, &output);
                    json!({ "type": "message", "role": "user", "content": [{ "type": "input_text", "text": text }] })
                };
                let msg = json!({ "type": "conversation.item.create", "item": item });
                send_json(ws, &msg, &self.model, self.key.as_deref()).await?;
                if speak {
                    self.request_response(ws).await?;
                }
                Ok(())
            }
            LiveInput::Interrupted { heard_ms } => {
                self.response_queued = false;
                if self.response_active && !self.cancel_sent {
                    self.cancel_sent = true;
                    send_json(ws, &json!({ "type": "response.cancel" }), &self.model, self.key.as_deref()).await?;
                }
                if let Some((item_id, content_index)) = self.active_audio_item.take() {
                    self.silenced_item = Some(item_id.clone());
                    let truncate = json!({
                        "type": "conversation.item.truncate",
                        "item_id": item_id,
                        "content_index": content_index,
                        "audio_end_ms": heard_ms,
                    });
                    send_json(ws, &truncate, &self.model, self.key.as_deref()).await?;
                }
                Ok(())
            }
        }
    }

    /// The server keeps the session open after most errors, and so do we. Only a
    /// rejected key or model makes going on pointless.
    async fn report(&self, error: ModelError) -> Result<(), ModelError> {
        if matches!(error, ModelError::Unauthorized | ModelError::UnknownModel(_)) {
            return Err(error);
        }
        let _ = self.ev_tx.send(Err(error)).await;
        Ok(())
    }

    async fn emit(&self, event: LiveEvent) {
        let _ = self.ev_tx.send(Ok(event)).await;
    }

    async fn handle_server_text(&mut self, ws: &mut WsStream, text: &str) -> Result<ServerAction, ModelError> {
        let val: Value = serde_json::from_str(text)
            .map_err(|_| ModelError::Protocol("malformed JSON from OpenAI Realtime".into()))?;
        let kind = val.get("type").and_then(Value::as_str).unwrap_or("");

        match kind {
            "input_audio_buffer.speech_started" => {
                self.emit(LiveEvent::SpeechStarted).await;
            }
            "input_audio_buffer.speech_stopped" => {
                self.emit(LiveEvent::SpeechStopped).await;
            }
            "conversation.item.input_audio_transcription.delta" => {
                if let Some(delta) = val.get("delta").and_then(Value::as_str)
                    && !delta.is_empty()
                {
                    self.emit(LiveEvent::UserTranscript { text: delta.to_string(), done: false }).await;
                }
            }
            "conversation.item.input_audio_transcription.completed" => {
                if let Some(transcript) = val.get("transcript").and_then(Value::as_str) {
                    self.record_turn(true, transcript);
                    self.emit(LiveEvent::UserTranscript { text: transcript.to_string(), done: true }).await;
                    if transcript.chars().any(char::is_alphanumeric) {
                        self.request_response(ws).await?;
                    }
                }
            }
            // The model hears the sound itself, and may understand it.
            "conversation.item.input_audio_transcription.failed" => self.request_response(ws).await?,
            "response.created" => {
                self.response_active = true;
                self.cancel_sent = false;
                self.pending_calls.clear();
                self.emitted_calls.clear();
            }
            "response.output_item.added" => {
                if let Some(item) = val.get("item") {
                    match item.get("type").and_then(Value::as_str) {
                        Some("message") => {
                            if let Some(id) = item.get("id").and_then(Value::as_str) {
                                self.active_audio_item = Some((id.to_string(), 0));
                            }
                        }
                        Some("function_call") => {
                            let item_id = item.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                            let call_id = item.get("call_id").and_then(Value::as_str).unwrap_or(&item_id).to_string();
                            let name = item.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                            let key = if !call_id.is_empty() { call_id.clone() } else { item_id };
                            self.pending_calls.insert(key, PendingFnCall { call_id, name, args_buf: String::new() });
                        }
                        _ => {}
                    }
                }
            }
            "response.output_audio.delta" | "response.audio.delta" => {
                let item = val.get("item_id").and_then(Value::as_str);
                if self.cancel_sent || (item.is_some() && item == self.silenced_item.as_deref()) {
                    return Ok(ServerAction::Continue);
                }
                if let Some(item_id) = item {
                    let content_idx = val.get("content_index").and_then(Value::as_u64).unwrap_or(0) as u32;
                    self.active_audio_item = Some((item_id.to_string(), content_idx));
                }
                if let Some(delta) = val.get("delta").and_then(Value::as_str)
                    && !delta.is_empty()
                {
                    let samples = base64_to_pcm16(delta)?;
                    if !samples.is_empty() {
                        self.emit(LiveEvent::Audio(samples)).await;
                    }
                }
            }
            "response.output_audio_transcript.delta"
            | "response.audio_transcript.delta"
            | "response.output_text.delta"
            | "response.text.delta" => {
                if let Some(delta) = val.get("delta").and_then(Value::as_str)
                    && !delta.is_empty()
                {
                    self.emit(LiveEvent::AgentTranscript { text: delta.to_string(), done: false }).await;
                }
            }
            "response.output_audio_transcript.done" | "response.audio_transcript.done" => {
                if let Some(transcript) = val.get("transcript").and_then(Value::as_str) {
                    self.record_turn(false, transcript);
                    self.emit(LiveEvent::AgentTranscript { text: transcript.to_string(), done: true }).await;
                }
            }
            "response.output_text.done" | "response.text.done" => {
                if let Some(text) = val.get("text").and_then(Value::as_str) {
                    self.record_turn(false, text);
                    self.emit(LiveEvent::AgentTranscript { text: text.to_string(), done: true }).await;
                }
            }
            "response.function_call_arguments.delta" => {
                if let Some(delta) = val.get("delta").and_then(Value::as_str) {
                    let cid = val.get("call_id").or_else(|| val.get("item_id")).and_then(Value::as_str).unwrap_or("");
                    if let Some(entry) = self.pending_calls.get_mut(cid) {
                        entry.args_buf.push_str(delta);
                    }
                }
            }
            "response.function_call_arguments.done" => {
                let cid =
                    val.get("call_id").or_else(|| val.get("item_id")).and_then(Value::as_str).unwrap_or("").to_string();
                let pending = self.pending_calls.get(&cid);
                let id = pending.as_ref().map(|p| p.call_id.clone()).filter(|s| !s.is_empty()).unwrap_or(cid);
                if !id.is_empty() && !self.emitted_calls.contains(&id) {
                    let name = val
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .or_else(|| pending.as_ref().map(|p| p.name.clone()))
                        .unwrap_or_default();
                    let raw_args = val
                        .get("arguments")
                        .and_then(Value::as_str)
                        .or_else(|| pending.as_ref().map(|p| p.args_buf.as_str()))
                        .unwrap_or("{}");
                    // A call that was cut short ends here as well. Only the finished item says which it is.
                    if let Some(arguments) = parse_call_args(raw_args) {
                        self.emit_call(ToolCall { id, name, arguments }).await;
                    }
                }
            }
            "response.output_item.done" => {
                if let Some(item) = val.get("item")
                    && item.get("type").and_then(Value::as_str) == Some("function_call")
                {
                    self.maybe_emit_call_from_item(ws, item).await?;
                }
            }
            "response.done" => {
                self.response_active = false;
                self.cancel_sent = false;
                if let Some(resp) = val.get("response") {
                    if let Some(outputs) = resp.get("output").and_then(Value::as_array) {
                        for item in outputs {
                            if item.get("type").and_then(Value::as_str) == Some("function_call") {
                                self.maybe_emit_call_from_item(ws, item).await?;
                            }
                        }
                    }
                    if let Some(u) = resp.get("usage").and_then(parse_realtime_usage) {
                        self.emit(LiveEvent::Usage(u)).await;
                    }
                    if resp.get("status").and_then(Value::as_str) == Some("failed") {
                        let err_obj = resp.pointer("/status_details/error");
                        let code = err_obj.and_then(|e| e.get("code")).and_then(Value::as_str);
                        let msg = err_obj
                            .and_then(|e| e.get("message"))
                            .and_then(Value::as_str)
                            .unwrap_or("realtime response failed");
                        let error = map_stream_error_payload(code, msg, &self.model, self.key.as_deref());
                        self.report(error).await?;
                    }
                }
                self.emit(LiveEvent::TurnDone).await;
                if self.response_queued {
                    self.response_queued = false;
                    self.request_response(ws).await?;
                }
            }
            "error" => {
                let code = val.pointer("/error/code").and_then(Value::as_str).unwrap_or("");
                match code {
                    "session_expired" => return Ok(ServerAction::Reconnect),
                    "response_cancel_not_active" | "item_truncate_invalid_audio_end_ms" => {
                        // Benign races when a turn ended just before cancel/truncate arrived.
                    }
                    "conversation_already_has_active_response" => {
                        self.response_active = true;
                        self.response_queued = true;
                    }
                    _ => {
                        self.report(parse_realtime_error(&val, &self.model, self.key.as_deref())).await?;
                    }
                }
            }
            _ => {}
        }

        Ok(ServerAction::Continue)
    }

    async fn emit_call(&mut self, call: ToolCall) {
        self.pending_calls.remove(&call.id);
        self.emitted_calls.insert(call.id.clone());
        self.open_calls.insert(call.id.clone());
        self.emit(LiveEvent::ToolCall(call)).await;
    }

    async fn maybe_emit_call_from_item(&mut self, ws: &mut WsStream, item: &Value) -> Result<(), ModelError> {
        let id = item.get("call_id").or_else(|| item.get("id")).and_then(Value::as_str).unwrap_or("").to_string();
        if id.is_empty() || self.emitted_calls.contains(&id) {
            return Ok(());
        }
        let name = item.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        if name.is_empty() {
            return Ok(());
        }
        let raw_args = item.get("arguments").and_then(Value::as_str).unwrap_or("{}");
        if let Some(arguments) = parse_call_args(raw_args) {
            self.emit_call(ToolCall { id, name, arguments }).await;
            return Ok(());
        }
        self.emitted_calls.insert(id.clone());
        // The user spoke while it was being written. The model makes the call again with its next reply.
        if item.get("status").and_then(Value::as_str) == Some("incomplete") || self.cancel_sent {
            return Ok(());
        }
        let output = "Error: the arguments were not valid JSON, so nothing has happened. Make the call again.";
        let item = json!({ "type": "function_call_output", "call_id": id, "output": output });
        let msg = json!({ "type": "conversation.item.create", "item": item });
        send_json(ws, &msg, &self.model, self.key.as_deref()).await?;
        self.request_response(ws).await
    }
}

enum ServerAction {
    Continue,
    Reconnect,
}

async fn send_json(ws: &mut WsStream, value: &Value, model: &str, key: Option<&str>) -> Result<(), ModelError> {
    let text = serde_json::to_string(value)
        .map_err(|_| ModelError::Protocol("failed to serialize Realtime client message".into()))?;
    ws.send(Message::text(text)).await.map_err(|e| map_ws_error(e, model, key))
}

async fn recv_json(
    ws: &mut WsStream,
    model: &str,
    key: Option<&str>,
    cancel: &CancellationToken,
) -> Result<Value, ModelError> {
    loop {
        let msg = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(ModelError::Cancelled),
            m = ws.next() => m,
        };
        match msg {
            Some(Ok(Message::Text(text))) => {
                return serde_json::from_str(text.as_str())
                    .map_err(|_| ModelError::Protocol("malformed JSON from OpenAI Realtime".into()));
            }
            Some(Ok(Message::Ping(payload))) => {
                let _ = ws.send(Message::Pong(payload)).await;
            }
            Some(Ok(Message::Pong(_) | Message::Binary(_) | Message::Frame(_))) => {}
            Some(Ok(Message::Close(_))) | None => {
                return Err(ModelError::Network("live connection closed during handshake".into()));
            }
            Some(Err(e)) => return Err(map_ws_error(e, model, key)),
        }
    }
}

fn parse_realtime_error(frame: &Value, model: &str, key: Option<&str>) -> ModelError {
    let err = frame.get("error").unwrap_or(frame);
    let code = err.get("code").or_else(|| err.get("type")).and_then(Value::as_str);
    let msg = err.get("message").and_then(Value::as_str).unwrap_or("OpenAI Realtime error");
    map_stream_error_payload(code, msg, model, key)
}

/// `None` if they are not JSON.
fn parse_call_args(raw: &str) -> Option<Value> {
    match raw.trim() {
        "" => Some(json!({})),
        raw => serde_json::from_str(raw).ok(),
    }
}

fn parse_realtime_usage(u: &Value) -> Option<Usage> {
    let input = u.get("input_tokens").and_then(Value::as_u64)?;
    let output = u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0);
    let cached = u.pointer("/input_token_details/cached_tokens").and_then(Value::as_u64).unwrap_or(0);
    Some(Usage { input_tokens: input, cached_input_tokens: cached, output_tokens: output })
}

#[cfg(test)]
mod tests {
    use super::*;
    use freesky_api::config::ApiStyle;

    #[test]
    fn a_long_conversation_keeps_its_latest_turns() {
        let (_, in_rx) = mpsc::channel(1);
        let (ev_tx, _events) = mpsc::channel(1);
        let mut runner = SessionRunner {
            ws_url: String::new(),
            model: String::new(),
            key: None,
            setup: LiveSetup { instructions: String::new(), tools: vec![], voice: None, speak: true },
            session_lifetime: DEFAULT_SESSION_LIFETIME,
            cancel: CancellationToken::new(),
            in_rx,
            ev_tx,
            response_active: false,
            response_queued: false,
            cancel_sent: false,
            active_audio_item: None,
            silenced_item: None,
            open_calls: HashSet::new(),
            pending_calls: HashMap::new(),
            emitted_calls: HashSet::new(),
            history: VecDeque::new(),
        };
        for turn in 0..10 {
            runner.record_turn(true, &format!("turn {turn} {}", "x".repeat(300)));
        }
        let summary = runner.build_summary().unwrap();
        assert!(summary.contains("turn 9") && !summary.contains("turn 0"), "{summary}");
        assert!(summary.find("turn 8") < summary.find("turn 9"));
    }

    #[tokio::test]
    async fn reconnects_at_session_limit_and_carries_summary() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let (conn2_summary_tx, conn2_summary_rx) = tokio::sync::oneshot::channel::<String>();

        let server = tokio::spawn(async move {
            // Connection 1
            let (tcp1, _) = listener.accept().await.unwrap();
            let mut ws1 = tokio_tungstenite::accept_async(tcp1).await.unwrap();
            ws1.send(Message::text(json!({ "type": "session.created" }).to_string())).await.unwrap();
            let _update = ws1.next().await.unwrap().unwrap();
            ws1.send(Message::text(json!({ "type": "session.updated" }).to_string())).await.unwrap();

            // Receive user text item + response.create
            let _item = ws1.next().await.unwrap().unwrap();
            let _rc = ws1.next().await.unwrap().unwrap();
            ws1.send(Message::text(json!({ "type": "response.created" }).to_string())).await.unwrap();
            ws1.send(Message::text(
                json!({ "type": "response.output_text.done", "text": "Opening terminal." }).to_string(),
            ))
            .await
            .unwrap();
            ws1.send(Message::text(
                json!({ "type": "response.done", "response": { "status": "completed", "output": [] } }).to_string(),
            ))
            .await
            .unwrap();

            // Connection 2 after session lifetime expires
            let (tcp2, _) = listener.accept().await.unwrap();
            let mut ws2 = tokio_tungstenite::accept_async(tcp2).await.unwrap();
            ws2.send(Message::text(json!({ "type": "session.created" }).to_string())).await.unwrap();
            let _update2 = ws2.next().await.unwrap().unwrap();
            ws2.send(Message::text(json!({ "type": "session.updated" }).to_string())).await.unwrap();

            // First message after reconnect must be the carried-over conversation summary.
            let carry = ws2.next().await.unwrap().unwrap();
            let val: Value = serde_json::from_str(carry.to_text().unwrap()).unwrap();
            assert_eq!(val["type"], "conversation.item.create");
            let text = val["item"]["content"][0]["text"].as_str().unwrap().to_string();
            let _ = conn2_summary_tx.send(text);

            // Second turn over the new connection works transparently.
            let _item2 = ws2.next().await.unwrap().unwrap();
            let _rc2 = ws2.next().await.unwrap().unwrap();
            ws2.send(Message::text(json!({ "type": "response.created" }).to_string())).await.unwrap();
            ws2.send(Message::text(json!({ "type": "response.output_text.done", "text": "Still here." }).to_string()))
                .await
                .unwrap();
            ws2.send(Message::text(
                json!({ "type": "response.done", "response": { "status": "completed", "output": [] } }).to_string(),
            ))
            .await
            .unwrap();
        });

        let provider = Provider {
            id: "openai".into(),
            style: ApiStyle::Openai,
            base_url: format!("http://{addr}/v1"),
            key_env: None,
            keyless: false,
            account: None,
        };
        let model = ModelRef { provider: "openai".into(), model: "gpt-realtime-2.1".into(), coordinates: None };
        let live = OpenaiLive::new(&provider, &model, Some("test-key".into()))
            .unwrap()
            .with_session_lifetime(Duration::from_millis(120));

        let setup = LiveSetup { instructions: "Be brief".into(), tools: vec![], voice: None, speak: false };
        let cancel = CancellationToken::new();
        let mut session = live.connect(setup, cancel.clone()).await.unwrap();

        session.input.send(LiveInput::Text("Open terminal".into())).await.unwrap();
        let ev1 = session.events.recv().await.unwrap().unwrap();
        assert_eq!(ev1, LiveEvent::AgentTranscript { text: "Opening terminal.".into(), done: true });
        let ev2 = session.events.recv().await.unwrap().unwrap();
        assert_eq!(ev2, LiveEvent::TurnDone);

        let summary = tokio::time::timeout(Duration::from_secs(2), conn2_summary_rx).await.unwrap().unwrap();
        assert!(summary.contains("Open terminal"));
        assert!(summary.contains("Opening terminal."));

        session.input.send(LiveInput::Text("Are you there?".into())).await.unwrap();
        let ev3 = session.events.recv().await.unwrap().unwrap();
        assert_eq!(ev3, LiveEvent::AgentTranscript { text: "Still here.".into(), done: true });
        let ev4 = session.events.recv().await.unwrap().unwrap();
        assert_eq!(ev4, LiveEvent::TurnDone);

        drop(session.input);
        server.await.unwrap();
    }
}
