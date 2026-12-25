//! Replies that end early, get refused, or are talked over.

use std::time::Duration;

use freesky_api::{
    config::{ApiStyle, ModelRef, ModelSpeed, Provider},
    model::{
        LiveEvent, LiveInput, LiveSession, LiveSetup, ModelError, ModelEvent, ModelRequest, Part, ToolCall, ToolResult,
        Turn,
    },
};
use freesky_providers::{live, vision};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::{WebSocketStream, tungstenite::Message};
use tokio_util::sync::CancellationToken;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::any};

fn provider(style: ApiStyle, base_url: String) -> Provider {
    Provider { id: "test".into(), style, base_url, key_env: None, keyless: false }
}

fn model(name: &str) -> ModelRef {
    ModelRef { provider: "test".into(), model: name.into(), coordinates: None }
}

fn sse(events: &[Value]) -> String {
    events.iter().map(|event| format!("data: {event}\n\n")).collect()
}

async fn serve(events: &[Value]) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_raw(sse(events), "text/event-stream"))
        .mount(&server)
        .await;
    server
}

fn request(turns: Vec<Turn>) -> ModelRequest {
    ModelRequest { system: "s".into(), tools: vec![], turns, max_output_tokens: 100 }
}

fn ask() -> Turn {
    Turn::User(vec![Part::Text("go".into())])
}

async fn run(style: ApiStyle, server: &MockServer, turns: Vec<Turn>) -> Vec<Result<ModelEvent, ModelError>> {
    let model = vision(&provider(style, server.uri()), &model("m"), Some("k".into()), ModelSpeed::Default).unwrap();
    model.stream(request(turns), CancellationToken::new()).await.unwrap().collect().await
}

/// What the core keeps when the user corrects it right after the first call arrived.
fn cut_after_first_call(events: Vec<Result<ModelEvent, ModelError>>) -> Vec<Turn> {
    let mut provider_state = None;
    for event in events {
        match event.unwrap() {
            ModelEvent::ProviderState(state) => provider_state = Some(state),
            ModelEvent::ToolCall(call) => {
                let results = vec![ToolResult {
                    call_id: call.id.clone(),
                    name: call.name.clone(),
                    text: "cancelled by the user".into(),
                    is_error: true,
                }];
                return vec![
                    ask(),
                    Turn::Assistant { text: String::new(), calls: vec![call], provider_state },
                    Turn::ToolResults { results, then: vec![Part::Text("use the other file".into())] },
                ];
            }
            _ => {}
        }
    }
    panic!("no call arrived");
}

async fn last_body(server: &MockServer) -> Value {
    server.received_requests().await.unwrap().last().unwrap().body_json().unwrap()
}

fn anthropic_interleaved() -> Vec<Value> {
    let block = |index: u32, start: Value, delta: Value| {
        [
            json!({"type": "content_block_start", "index": index, "content_block": start}),
            json!({"type": "content_block_delta", "index": index, "delta": delta}),
            json!({"type": "content_block_stop", "index": index}),
        ]
    };
    let thinking = |index, signature: &str| {
        block(
            index,
            json!({"type": "thinking", "thinking": "hm", "signature": ""}),
            json!({"type": "signature_delta", "signature": signature}),
        )
    };
    let call = |index, id: &str| {
        block(
            index,
            json!({"type": "tool_use", "id": id, "name": "click", "input": {}}),
            json!({"type": "input_json_delta", "partial_json": "{\"x\":1}"}),
        )
    };
    let mut events = vec![json!({"type": "message_start", "message": {}})];
    events.extend(thinking(0, "sig-a"));
    events.extend(call(1, "a"));
    events.extend(thinking(2, "sig-b"));
    events.extend(call(3, "b"));
    events.push(json!({"type": "message_stop"}));
    events
}

#[tokio::test]
async fn claude_gets_interleaved_thinking_back_in_place() {
    let server = serve(&anthropic_interleaved()).await;
    let (mut calls, mut state) = (vec![], None);
    for event in run(ApiStyle::Anthropic, &server, vec![ask()]).await {
        match event.unwrap() {
            ModelEvent::ToolCall(call) => calls.push(call),
            ModelEvent::ProviderState(newest) => state = Some(newest),
            _ => {}
        }
    }
    let reply = Turn::Assistant { text: String::new(), calls, provider_state: state };
    run(ApiStyle::Anthropic, &server, vec![ask(), reply, ask()]).await;
    let body = last_body(&server).await;
    let kinds: Vec<_> = body["messages"][1]["content"].as_array().unwrap().iter().map(|b| &b["type"]).collect();
    assert_eq!(kinds, ["thinking", "tool_use", "thinking", "tool_use"]);
}

#[tokio::test]
async fn a_claude_reply_cut_after_one_call_can_be_continued() {
    let server = serve(&anthropic_interleaved()).await;
    let turns = cut_after_first_call(run(ApiStyle::Anthropic, &server, vec![ask()]).await);
    run(ApiStyle::Anthropic, &server, turns).await;
    let content = last_body(&server).await["messages"][1]["content"].clone();
    assert_eq!(content.as_array().unwrap().len(), 2, "{content}");
    assert_eq!((&content[0]["signature"], &content[1]["id"]), (&json!("sig-a"), &json!("a")));
}

#[tokio::test]
async fn a_gemini_reply_cut_after_one_call_keeps_its_signature() {
    let server = serve(&[
        json!({"candidates": [{"content": {"parts": [
            {"functionCall": {"name": "click", "args": {}}, "thoughtSignature": "sig"}]}}]}),
        json!({"candidates": [{"content": {"parts": [{"functionCall": {"name": "click", "args": {}}}]}, "finishReason": "STOP"}]}),
    ])
    .await;
    let turns = cut_after_first_call(run(ApiStyle::Gemini, &server, vec![ask()]).await);
    run(ApiStyle::Gemini, &server, turns).await;
    let part = last_body(&server).await["contents"][1]["parts"][0].clone();
    assert_eq!(part["thoughtSignature"], "sig", "{part}");
    assert!(part["functionCall"].get("id").is_none(), "we made that id up: {part}");
}

#[tokio::test]
async fn an_unfinished_or_blocked_reply_is_not_a_success() {
    let text = json!({"content": {"parts": [{"text": "I will"}]}});
    let mut unsafe_reply = text.clone();
    unsafe_reply["finishReason"] = json!("SAFETY");
    let last = async |style, events: &[Value]| {
        let server = serve(events).await;
        run(style, &server, vec![ask()]).await.pop().unwrap()
    };
    let cut = last(ApiStyle::Gemini, &[json!({"candidates": [text]})]).await;
    assert!(matches!(cut, Err(ModelError::Network(_))), "{cut:?}");
    let stopped = last(ApiStyle::Gemini, &[json!({"candidates": [unsafe_reply]})]).await;
    assert!(matches!(stopped, Err(ModelError::BadRequest(_))), "{stopped:?}");
    let blocked = last(ApiStyle::Gemini, &[json!({"promptFeedback": {"blockReason": "SAFETY"}})]).await;
    assert!(matches!(blocked, Err(ModelError::BadRequest(_))), "{blocked:?}");
    let refused = last(
        ApiStyle::Anthropic,
        &[json!({"type": "message_delta", "delta": {"stop_reason": "refusal"}}), json!({"type": "message_stop"})],
    )
    .await;
    assert!(matches!(refused, Err(ModelError::BadRequest(_))), "{refused:?}");
}

#[tokio::test]
async fn parallel_calls_that_all_claim_index_zero_stay_apart() {
    let call = |id: &str, x: u32| {
        json!({"choices": [{"delta": {"tool_calls": [
            {"index": 0, "id": id, "function": {"name": "click", "arguments": format!("{{\"x\":{x}}}")}}]}}]})
    };
    let end = json!({"choices": [{"delta": {}, "finish_reason": "tool_calls"}]});
    let server = serve(&[call("a", 1), call("b", 2), end]).await;
    let calls: Vec<ToolCall> = run(ApiStyle::OpenaiChat, &server, vec![ask()])
        .await
        .into_iter()
        .filter_map(|event| if let Ok(ModelEvent::ToolCall(call)) = event { Some(call) } else { None })
        .collect();
    let seen: Vec<_> = calls.iter().map(|call| (call.id.as_str(), call.arguments["x"].as_u64())).collect();
    assert_eq!(seen, [("a", Some(1)), ("b", Some(2))]);
}

type Socket = WebSocketStream<TcpStream>;

async fn realtime() -> (Socket, LiveSession) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let accept = async {
        let mut socket = tokio_tungstenite::accept_async(listener.accept().await.unwrap().0).await.unwrap();
        say(&mut socket, json!({"type": "session.created"})).await;
        hear(&mut socket).await;
        say(&mut socket, json!({"type": "session.updated"})).await;
        socket
    };
    let provider = provider(ApiStyle::Openai, format!("http://{address}/v1"));
    let client = live(&provider, &model("gpt-realtime-2.1"), Some("k".into())).unwrap();
    let setup = LiveSetup { instructions: String::new(), tools: vec![], voice: None, speak: true };
    let (socket, session) = tokio::join!(accept, client.connect(setup, CancellationToken::new()));
    (socket, session.unwrap())
}

async fn say(socket: &mut Socket, message: Value) {
    socket.send(Message::text(message.to_string())).await.unwrap();
}

async fn hear(socket: &mut Socket) -> Value {
    let message = tokio::time::timeout(Duration::from_secs(2), socket.next()).await.expect("nothing was sent");
    serde_json::from_str(message.unwrap().unwrap().to_text().unwrap()).unwrap()
}

async fn next(session: &mut LiveSession) -> Result<LiveEvent, ModelError> {
    tokio::time::timeout(Duration::from_secs(2), session.events.recv()).await.expect("no event").expect("closed")
}

fn audio(item: &str) -> Value {
    json!({"type": "response.output_audio.delta", "item_id": item, "content_index": 0, "delta": "AQA="})
}

#[tokio::test]
async fn a_reply_that_was_talked_over_stays_silent() {
    let (mut socket, mut session) = realtime().await;
    say(&mut socket, json!({"type": "response.created"})).await;
    say(&mut socket, audio("old")).await;
    assert_eq!(next(&mut session).await.unwrap(), LiveEvent::Audio(vec![1]));

    session.input.send(LiveInput::Interrupted { heard_ms: 10 }).await.unwrap();
    assert_eq!(hear(&mut socket).await["type"], "response.cancel");
    assert_eq!(hear(&mut socket).await["type"], "conversation.item.truncate");
    // Already on the wire when we cancelled, and again after the cancellation is confirmed.
    say(&mut socket, audio("old")).await;
    say(&mut socket, json!({"type": "response.done", "response": {"status": "cancelled"}})).await;
    say(&mut socket, audio("old")).await;
    say(&mut socket, json!({"type": "response.created"})).await;
    say(&mut socket, audio("new")).await;

    assert_eq!(next(&mut session).await.unwrap(), LiveEvent::TurnDone);
    assert_eq!(next(&mut session).await.unwrap(), LiveEvent::Audio(vec![1]));
    let quiet = tokio::time::timeout(Duration::from_millis(50), session.events.recv()).await;
    assert!(quiet.is_err(), "one reply too many: {quiet:?}");
}

#[tokio::test]
async fn a_server_error_does_not_end_the_conversation() {
    let (mut socket, mut session) = realtime().await;
    say(&mut socket, json!({"type": "error", "error": {"code": "invalid_value", "message": "bad picture"}})).await;
    assert!(matches!(next(&mut session).await, Err(ModelError::BadRequest(_))));
    say(&mut socket, json!({"type": "input_audio_buffer.speech_started"})).await;
    assert_eq!(next(&mut session).await.unwrap(), LiveEvent::SpeechStarted);
}

#[tokio::test]
async fn a_result_for_a_call_this_connection_never_made_is_told_as_text() {
    let (mut socket, session) = realtime().await;
    let result =
        ToolResult { call_id: "gone".into(), name: "start_task".into(), text: "finished".into(), is_error: false };
    session.input.send(LiveInput::ToolResult { result, speak: false }).await.unwrap();
    let item = hear(&mut socket).await["item"].clone();
    assert_eq!(item["type"], "message");
    assert_eq!(item["content"][0]["text"], "Result of the earlier start_task call: finished");
}
