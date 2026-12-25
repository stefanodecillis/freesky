//! Google Gemini Live API (`BidiGenerateContent`) adapter over WebSocket.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use freesky_api::{
    config::{ModelRef, Provider},
    model::{LiveEvent, LiveInput, LiveModel, LiveSession, LiveSetup, ModelError, ToolCall, Usage},
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::{net::TcpStream, sync::mpsc};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Message, client::IntoClientRequest, http::HeaderValue, protocol::frame::coding::CloseCode},
};
use tokio_util::sync::CancellationToken;

use crate::{
    http::{
        encode_base64, ensure_rustls_provider, is_out_of_credit, resolve_key, sanitize_error_text, validate_model_name,
    },
    ws::{base64_to_pcm16, http_base_to_ws_url, map_ws_error, news, open_in_time, pcm16_to_base64},
};

const INPUT_RATE: u32 = 16_000;
const OUTPUT_RATE: u32 = 24_000;
const MIN_VIDEO_INTERVAL: Duration = Duration::from_secs(1);

type WsStream = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub(crate) struct GeminiLive {
    ws_url: String,
    model: String,
    key: Option<String>,
    min_video_interval: Duration,
}

impl GeminiLive {
    pub(crate) fn new(provider: &Provider, model: &ModelRef, key: Option<String>) -> Result<Self, ModelError> {
        let raw_model = validate_model_name(model)?;
        let model_name = raw_model.strip_prefix("models/").unwrap_or(&raw_model).to_string();
        let key = resolve_key(provider, key)?;
        let ws_url = build_bidi_url(&provider.base_url)?;
        Ok(Self { ws_url, model: model_name, key, min_video_interval: MIN_VIDEO_INTERVAL })
    }
}

fn build_bidi_url(base_url: &str) -> Result<String, ModelError> {
    let mut url = http_base_to_ws_url(base_url)?;
    let trimmed_path = url.path().trim_end_matches('/');
    let (prefix, version) = match trimmed_path.rsplit_once('/') {
        Some((p, seg)) if seg.starts_with("v1") => (p, seg),
        _ if trimmed_path.starts_with("/v1") => ("", &trimmed_path[1..]),
        _ => (trimmed_path, "v1beta"),
    };
    url.set_path(&format!("{prefix}/ws/google.ai.generativelanguage.{version}.GenerativeService.BidiGenerateContent"));
    url.set_query(None);
    Ok(url.into())
}

#[async_trait]
impl LiveModel for GeminiLive {
    fn input_rate(&self) -> u32 {
        INPUT_RATE
    }

    fn output_rate(&self) -> u32 {
        OUTPUT_RATE
    }

    fn max_image_fps(&self) -> f32 {
        1.0
    }

    async fn connect(&self, setup: LiveSetup, cancel: CancellationToken) -> Result<LiveSession, ModelError> {
        if cancel.is_cancelled() {
            return Err(ModelError::Cancelled);
        }

        let opening = open_and_setup(&self.ws_url, &self.model, self.key.as_deref(), &setup, None, &cancel);
        let ws = open_in_time(opening).await?;

        let (in_tx, in_rx) = mpsc::channel(128);
        let (ev_tx, ev_rx) = mpsc::channel(128);

        let runner = GeminiRunner {
            ws_url: self.ws_url.clone(),
            model: self.model.clone(),
            key: self.key.clone(),
            setup,
            min_video_interval: self.min_video_interval,
            cancel,
            in_rx,
            ev_tx,
            resumption_handle: None,
            last_image_sent: None,
            input_transcript_buf: String::new(),
            output_transcript_buf: String::new(),
            saw_output_transcription: false,
            user_speaking: false,
            next_call_seq: 0,
            open_calls: HashSet::new(),
        };

        tokio::spawn(runner.run(ws));
        Ok(LiveSession { input: in_tx, events: ev_rx })
    }
}

async fn open_and_setup(
    ws_url: &str,
    model: &str,
    key: Option<&str>,
    setup: &LiveSetup,
    resumption_handle: Option<&str>,
    cancel: &CancellationToken,
) -> Result<WsStream, ModelError> {
    ensure_rustls_provider();

    let mut req = ws_url.into_client_request().map_err(|e| map_ws_error(e, model, key))?;
    if let Some(k) = key {
        let header = HeaderValue::from_str(k)
            .map_err(|_| ModelError::BadRequest("API key contains invalid HTTP header characters".into()))?;
        req.headers_mut().insert("x-goog-api-key", header);
    }

    let (mut ws, _) = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(ModelError::Cancelled),
        res = connect_async(req) => res.map_err(|e| map_ws_error(e, model, key))?,
    };

    let setup_msg = build_setup_message(model, setup, resumption_handle);
    send_json(&mut ws, &setup_msg, model, key).await?;

    // Per the BidiGenerateContent spec, wait for setupComplete before sending any other message.
    loop {
        let frame = recv_json(&mut ws, model, key, cancel).await?;
        if frame.get("setupComplete").is_some() {
            break;
        }
    }

    Ok(ws)
}

fn build_setup_message(model: &str, setup: &LiveSetup, resumption_handle: Option<&str>) -> Value {
    let mut gen_cfg = serde_json::Map::new();
    let modalities = if setup.speak { json!(["AUDIO"]) } else { json!(["TEXT"]) };
    gen_cfg.insert("responseModalities".into(), modalities);
    if setup.speak
        && let Some(voice) = setup.voice.as_deref().filter(|v| !v.is_empty())
    {
        gen_cfg.insert(
            "speechConfig".into(),
            json!({
                "voiceConfig": {
                    "prebuiltVoiceConfig": {
                        "voiceName": voice,
                    }
                }
            }),
        );
    }

    let mut cfg = serde_json::Map::new();
    cfg.insert("model".into(), json!(format!("models/{model}")));
    cfg.insert("generationConfig".into(), Value::Object(gen_cfg));

    if !setup.instructions.is_empty() {
        cfg.insert("systemInstruction".into(), json!({ "parts": [{ "text": setup.instructions }] }));
    }

    if !setup.tools.is_empty() {
        let decls: Vec<Value> = setup
            .tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "parameters": t.parameters,
                    // Required by Gemini Live for FunctionResponse.scheduling (SILENT / WHEN_IDLE) to take effect.
                    "behavior": "NON_BLOCKING",
                })
            })
            .collect();
        cfg.insert("tools".into(), json!([{ "functionDeclarations": decls }]));
    }

    cfg.insert("inputAudioTranscription".into(), json!({}));
    if setup.speak {
        cfg.insert("outputAudioTranscription".into(), json!({}));
    }

    // Without sliding-window compression, Gemini Live sessions carrying video end after 2 minutes.
    cfg.insert("contextWindowCompression".into(), json!({ "slidingWindow": {} }));

    let resumption = match resumption_handle {
        Some(handle) if !handle.is_empty() => json!({ "handle": handle }),
        _ => json!({}),
    };
    cfg.insert("sessionResumption".into(), resumption);

    json!({ "setup": cfg })
}

struct GeminiRunner {
    ws_url: String,
    model: String,
    key: Option<String>,
    setup: LiveSetup,
    min_video_interval: Duration,
    cancel: CancellationToken,
    in_rx: mpsc::Receiver<LiveInput>,
    ev_tx: mpsc::Sender<Result<LiveEvent, ModelError>>,
    resumption_handle: Option<String>,
    last_image_sent: Option<Instant>,
    input_transcript_buf: String,
    output_transcript_buf: String,
    saw_output_transcription: bool,
    user_speaking: bool,
    next_call_seq: u64,
    /// Not answered yet.
    open_calls: HashSet<String>,
}

impl GeminiRunner {
    async fn run(mut self, mut ws: WsStream) {
        loop {
            tokio::select! {
                biased;
                _ = self.cancel.cancelled() => {
                    let _ = ws.close(None).await;
                    break;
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
                            if !self.process_server_payload(&mut ws, text.as_bytes()).await {
                                break;
                            }
                        }
                        Some(Ok(Message::Binary(bytes))) => {
                            // Gemini Live frequently sends JSON frames over Binary WebSocket messages.
                            if !self.process_server_payload(&mut ws, &bytes).await {
                                break;
                            }
                        }
                        Some(Ok(Message::Ping(payload))) => {
                            let _ = ws.send(Message::Pong(payload)).await;
                        }
                        Some(Ok(Message::Pong(_) | Message::Frame(_))) => {}
                        Some(Ok(Message::Close(frame))) => {
                            if self.should_reconnect_on_close(frame.as_ref()) {
                                match self.reconnect(&mut ws).await {
                                    Ok(()) => continue,
                                    Err(e) => {
                                        let _ = self.ev_tx.send(Err(e)).await;
                                        break;
                                    }
                                }
                            }
                            let err = map_close_frame(frame.as_ref(), &self.model, self.key.as_deref());
                            let _ = self.ev_tx.send(Err(err)).await;
                            break;
                        }
                        Some(Err(e)) => {
                            let _ = self.ev_tx.send(Err(map_ws_error(e, &self.model, self.key.as_deref()))).await;
                            break;
                        }
                        None => {
                            if self.resumption_handle.is_some() && self.reconnect(&mut ws).await.is_ok() {
                                continue;
                            }
                            let _ = self.ev_tx.send(Err(ModelError::Network("Gemini Live connection ended unexpectedly".into()))).await;
                            break;
                        }
                    }
                }
            }
        }
    }

    async fn process_server_payload(&mut self, ws: &mut WsStream, bytes: &[u8]) -> bool {
        match self.handle_server_bytes(bytes).await {
            Ok(ServerAction::Continue) => true,
            Ok(ServerAction::Reconnect) => match self.reconnect(ws).await {
                Ok(()) => true,
                Err(e) => {
                    let _ = self.ev_tx.send(Err(e)).await;
                    false
                }
            },
            Err(e) => {
                let _ = self.ev_tx.send(Err(e)).await;
                false
            }
        }
    }

    fn should_reconnect_on_close(&self, frame: Option<&tokio_tungstenite::tungstenite::protocol::CloseFrame>) -> bool {
        let Some(frame) = frame else {
            return self.resumption_handle.is_some();
        };
        if self.resumption_handle.is_none() {
            return false;
        }
        let reason = frame.reason.to_ascii_lowercase();
        matches!(frame.code, CloseCode::Normal | CloseCode::Away | CloseCode::Abnormal)
            || (frame.code == CloseCode::Policy && (reason.contains("inactivity") || reason.contains("goaway")))
            || (frame.code == CloseCode::Error && reason.contains("deadline"))
    }

    async fn reconnect(&mut self, ws: &mut WsStream) -> Result<(), ModelError> {
        tracing::debug!(has_handle = self.resumption_handle.is_some(), "reconnecting Gemini Live session");
        let _ = ws.close(None).await;
        let new_ws = open_in_time(open_and_setup(
            &self.ws_url,
            &self.model,
            self.key.as_deref(),
            &self.setup,
            self.resumption_handle.as_deref(),
            &self.cancel,
        ))
        .await?;
        *ws = new_ws;
        self.input_transcript_buf.clear();
        self.output_transcript_buf.clear();
        self.saw_output_transcription = false;
        self.user_speaking = false;
        Ok(())
    }

    async fn handle_input(&mut self, ws: &mut WsStream, input: LiveInput) -> Result<(), ModelError> {
        match input {
            LiveInput::Audio(samples) => {
                if samples.is_empty() {
                    return Ok(());
                }
                let msg = json!({
                    "realtimeInput": {
                        "audio": {
                            "mimeType": format!("audio/pcm;rate={INPUT_RATE}"),
                            "data": pcm16_to_base64(&samples),
                        }
                    }
                });
                send_json(ws, &msg, &self.model, self.key.as_deref()).await
            }
            LiveInput::Image(img) => {
                let now = Instant::now();
                if let Some(prev) = self.last_image_sent
                    && now.duration_since(prev) < self.min_video_interval
                {
                    return Ok(());
                }
                self.last_image_sent = Some(now);
                let msg = json!({
                    "realtimeInput": {
                        "video": {
                            "mimeType": img.mime,
                            "data": encode_base64(&img.data),
                        }
                    }
                });
                send_json(ws, &msg, &self.model, self.key.as_deref()).await
            }
            LiveInput::Text(text) => {
                let msg = json!({
                    "clientContent": {
                        "turns": [{
                            "role": "user",
                            "parts": [{ "text": text }],
                        }],
                        "turnComplete": true,
                    }
                });
                send_json(ws, &msg, &self.model, self.key.as_deref()).await
            }
            LiveInput::ToolResult { result, speak } => {
                if !self.open_calls.remove(&result.call_id) {
                    // A call takes one response. Later news about it is told as a note.
                    let text = news(&result.name, &result.text);
                    let turn = json!({ "role": "user", "parts": [{ "text": text }] });
                    let msg = json!({ "clientContent": { "turns": [turn], "turnComplete": speak } });
                    return send_json(ws, &msg, &self.model, self.key.as_deref()).await;
                }
                let response =
                    if result.is_error { json!({ "error": result.text }) } else { json!({ "output": result.text }) };
                // Verified against ai.google.dev/api/live.md.txt & generate-content.md.txt:
                // FunctionResponse.scheduling enum is SILENT | WHEN_IDLE | INTERRUPT.
                let scheduling = if speak { "WHEN_IDLE" } else { "SILENT" };
                let msg = json!({
                    "toolResponse": {
                        "functionResponses": [{
                            "id": result.call_id,
                            "name": result.name,
                            "response": response,
                            "scheduling": scheduling,
                        }]
                    }
                });
                send_json(ws, &msg, &self.model, self.key.as_deref()).await
            }
            LiveInput::Interrupted { .. } => {
                // Gemini Live performs barge-in server-side with automatic activity detection.
                Ok(())
            }
        }
    }

    async fn emit(&self, event: LiveEvent) {
        let _ = self.ev_tx.send(Ok(event)).await;
    }

    async fn flush_input_transcript(&mut self) {
        if !self.input_transcript_buf.is_empty() {
            let full = std::mem::take(&mut self.input_transcript_buf);
            self.emit(LiveEvent::UserTranscript { text: full, done: true }).await;
        }
    }

    async fn flush_output_transcript(&mut self) {
        if !self.output_transcript_buf.is_empty() {
            let full = std::mem::take(&mut self.output_transcript_buf);
            self.emit(LiveEvent::AgentTranscript { text: full, done: true }).await;
        }
    }

    async fn handle_server_bytes(&mut self, bytes: &[u8]) -> Result<ServerAction, ModelError> {
        let val: Value = serde_json::from_slice(bytes)
            .map_err(|_| ModelError::Protocol("malformed JSON from Gemini Live".into()))?;

        if let Some(update) = val.get("sessionResumptionUpdate")
            && update.get("resumable").and_then(Value::as_bool) == Some(true)
            && let Some(handle) = update.get("newHandle").and_then(Value::as_str).filter(|s| !s.is_empty())
        {
            self.resumption_handle = Some(handle.to_string());
        }

        if let Some(u) = val.get("usageMetadata").and_then(parse_live_usage) {
            self.emit(LiveEvent::Usage(u)).await;
        }

        if let Some(va) = val.get("voiceActivity") {
            match va.get("type").and_then(Value::as_str) {
                Some("ACTIVITY_START") => {
                    self.user_speaking = true;
                    self.emit(LiveEvent::SpeechStarted).await;
                }
                Some("ACTIVITY_END") => {
                    self.user_speaking = false;
                    self.emit(LiveEvent::SpeechStopped).await;
                }
                _ => {}
            }
        }

        if let Some(cancel) = val.get("toolCallCancellation")
            && let Some(ids) = cancel.get("ids").and_then(Value::as_array)
        {
            let cancelled: Vec<String> = ids.iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
            self.open_calls.retain(|id| !cancelled.contains(id));
            if !cancelled.is_empty() {
                self.emit(LiveEvent::ToolCallsCancelled(cancelled)).await;
            }
        }

        if let Some(tc) = val.get("toolCall")
            && let Some(calls) = tc.get("functionCalls").and_then(Value::as_array)
        {
            self.flush_input_transcript().await;
            for fc in calls {
                let name = fc.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                if name.is_empty() {
                    continue;
                }
                let id = match fc.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    Some(id) => id.to_string(),
                    None => {
                        self.next_call_seq += 1;
                        format!("gemini_live_call_{}", self.next_call_seq)
                    }
                };
                let arguments = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                self.open_calls.insert(id.clone());
                self.emit(LiveEvent::ToolCall(ToolCall { id, name, arguments })).await;
            }
        }

        if let Some(sc) = val.get("serverContent") {
            if sc.get("interrupted").and_then(Value::as_bool) == Some(true) {
                self.flush_output_transcript().await;
                if !self.user_speaking {
                    self.user_speaking = true;
                    self.emit(LiveEvent::SpeechStarted).await;
                }
            }

            if let Some(in_text) = sc.pointer("/inputTranscription/text").and_then(Value::as_str)
                && !in_text.is_empty()
            {
                self.input_transcript_buf.push_str(in_text);
                self.emit(LiveEvent::UserTranscript { text: in_text.to_string(), done: false }).await;
            }

            if let Some(out_text) = sc.pointer("/outputTranscription/text").and_then(Value::as_str)
                && !out_text.is_empty()
            {
                self.flush_input_transcript().await;
                self.saw_output_transcription = true;
                self.output_transcript_buf.push_str(out_text);
                self.emit(LiveEvent::AgentTranscript { text: out_text.to_string(), done: false }).await;
            }

            if let Some(parts) = sc.pointer("/modelTurn/parts").and_then(Value::as_array) {
                self.flush_input_transcript().await;
                for part in parts {
                    if part.get("thought").and_then(Value::as_bool) == Some(true) {
                        continue;
                    }
                    if let Some(inline) = part.get("inlineData") {
                        let mime = inline.get("mimeType").and_then(Value::as_str).unwrap_or("");
                        if mime.starts_with("audio/pcm")
                            && let Some(data) = inline.get("data").and_then(Value::as_str)
                            && !data.is_empty()
                        {
                            let samples = base64_to_pcm16(data)?;
                            if !samples.is_empty() {
                                self.emit(LiveEvent::Audio(samples)).await;
                            }
                        }
                    }
                    if !self.saw_output_transcription
                        && let Some(text) = part.get("text").and_then(Value::as_str)
                        && !text.is_empty()
                    {
                        self.output_transcript_buf.push_str(text);
                        self.emit(LiveEvent::AgentTranscript { text: text.to_string(), done: false }).await;
                    }
                }
            }

            if sc.get("generationComplete").and_then(Value::as_bool) == Some(true) {
                self.flush_output_transcript().await;
            }

            if sc.get("turnComplete").and_then(Value::as_bool) == Some(true) {
                self.flush_input_transcript().await;
                self.flush_output_transcript().await;
                self.saw_output_transcription = false;
                self.user_speaking = false;
                self.emit(LiveEvent::TurnDone).await;
            }
        }

        if val.get("goAway").is_some() {
            return Ok(ServerAction::Reconnect);
        }

        Ok(ServerAction::Continue)
    }
}

enum ServerAction {
    Continue,
    Reconnect,
}

async fn send_json(ws: &mut WsStream, value: &Value, model: &str, key: Option<&str>) -> Result<(), ModelError> {
    let text = serde_json::to_string(value)
        .map_err(|_| ModelError::Protocol("failed to serialize Gemini Live client message".into()))?;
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
                    .map_err(|_| ModelError::Protocol("malformed JSON from Gemini Live".into()));
            }
            Some(Ok(Message::Binary(bytes))) => {
                return serde_json::from_slice(&bytes)
                    .map_err(|_| ModelError::Protocol("malformed JSON from Gemini Live".into()));
            }
            Some(Ok(Message::Ping(payload))) => {
                let _ = ws.send(Message::Pong(payload)).await;
            }
            Some(Ok(Message::Pong(_) | Message::Frame(_))) => {}
            Some(Ok(Message::Close(frame))) => {
                return Err(map_close_frame(frame.as_ref(), model, key));
            }
            None => {
                return Err(ModelError::Network("Gemini Live connection closed during setup".into()));
            }
            Some(Err(e)) => return Err(map_ws_error(e, model, key)),
        }
    }
}

fn map_close_frame(
    frame: Option<&tokio_tungstenite::tungstenite::protocol::CloseFrame>,
    model: &str,
    key: Option<&str>,
) -> ModelError {
    let Some(frame) = frame else {
        return ModelError::Network("Gemini Live connection closed".into());
    };
    let clean = sanitize_error_text(frame.reason.as_str(), None, None, key);
    let lower = clean.to_ascii_lowercase();
    if is_out_of_credit(None, None, &clean) {
        return ModelError::NoCredit(clean);
    }
    match frame.code {
        CloseCode::Invalid => ModelError::BadRequest(clean),
        CloseCode::Policy => {
            if lower.contains("api key")
                || lower.contains("permission")
                || lower.contains("auth")
                || lower.contains("unauthenticated")
            {
                ModelError::Unauthorized
            } else if lower.contains("model") && (lower.contains("not found") || lower.contains("not supported")) {
                ModelError::UnknownModel(model.to_string())
            } else {
                ModelError::Server(clean)
            }
        }
        CloseCode::Error => {
            if lower.contains("quota") || lower.contains("rate") || lower.contains("resource_exhausted") {
                ModelError::RateLimited { retry_after: None }
            } else {
                ModelError::Server(clean)
            }
        }
        _ => ModelError::Network(clean),
    }
}

fn parse_live_usage(u: &Value) -> Option<Usage> {
    let input = u.get("promptTokenCount").and_then(Value::as_u64)?;
    let cached = u.get("cachedContentTokenCount").and_then(Value::as_u64).unwrap_or(0);
    let resp = u.get("responseTokenCount").and_then(Value::as_u64).unwrap_or(0);
    let thoughts = u.get("thoughtsTokenCount").and_then(Value::as_u64).unwrap_or(0);
    Some(Usage { input_tokens: input, cached_input_tokens: cached, output_tokens: resp.saturating_add(thoughts) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_bidi_ws_url_from_http_base() {
        assert_eq!(
            build_bidi_url("https://generativelanguage.googleapis.com/v1beta").unwrap(),
            "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent"
        );
        assert_eq!(
            build_bidi_url("http://127.0.0.1:9000/v1alpha/").unwrap(),
            "ws://127.0.0.1:9000/ws/google.ai.generativelanguage.v1alpha.GenerativeService.BidiGenerateContent"
        );
        assert_eq!(
            build_bidi_url("http://127.0.0.1:9000/proxy/v1beta").unwrap(),
            "ws://127.0.0.1:9000/proxy/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent"
        );
    }
}
