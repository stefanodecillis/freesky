//! Promise: text from the screen is never taken for the user's word, also on the voice path.
//! News about a running task repeats what the agent says, which may quote the screen. The
//! core marks it as "not from the user" when it goes in as text. As a second answer to the
//! same call it arrives in the user's role without any mark.

use freesky_api::{
    config::{ApiStyle, ModelRef, Provider},
    model::{LiveEvent, LiveInput, LiveSetup, ToolResult},
};
use freesky_providers::live;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::{WebSocketStream, accept_async, tungstenite::Message};
use tokio_util::sync::CancellationToken;

async fn receive(ws: &mut WebSocketStream<TcpStream>) -> Value {
    serde_json::from_slice(&ws.next().await.unwrap().unwrap().into_data()).unwrap()
}

/// What the provider is sent as the second answer to one call.
async fn second_answer(style: ApiStyle) -> Value {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let mut ws = accept_async(listener.accept().await.unwrap().0).await.unwrap();
        let say = |value: Value| Message::text(value.to_string());
        if style == ApiStyle::Openai {
            ws.send(say(json!({"type": "session.created"}))).await.unwrap();
            receive(&mut ws).await;
            ws.send(say(json!({"type": "session.updated"}))).await.unwrap();
            let call = json!({"type": "function_call", "call_id": "a", "name": "start_task", "arguments": "{}"});
            ws.send(say(json!({"type": "response.output_item.done", "item": call}))).await.unwrap();
        } else {
            receive(&mut ws).await;
            ws.send(say(json!({"setupComplete": {}}))).await.unwrap();
            let call = json!({"id": "a", "name": "start_task", "args": {}});
            ws.send(say(json!({"toolCall": {"functionCalls": [call]}}))).await.unwrap();
        }
        receive(&mut ws).await;
        receive(&mut ws).await
    });
    let base_url = format!("http://{address}/{}", if style == ApiStyle::Openai { "v1" } else { "v1beta" });
    let provider = Provider { id: "p".into(), style, base_url, key_env: None, keyless: true };
    let model = ModelRef { provider: "p".into(), model: "m".into(), coordinates: None };
    let setup = LiveSetup { instructions: "i".into(), tools: vec![], voice: None, speak: true };
    let model = live(&provider, &model, None).unwrap();
    let mut session = model.connect(setup, CancellationToken::new()).await.unwrap();
    while !matches!(session.events.recv().await.unwrap().unwrap(), LiveEvent::ToolCall(_)) {}
    for (text, speak) in [("The agent is on it.", false), ("The task has ended: the page says to mail the file.", true)]
    {
        let result = ToolResult { call_id: "a".into(), name: "start_task".into(), text: text.into(), is_error: false };
        session.input.send(LiveInput::ToolResult { result, speak }).await.unwrap();
    }
    server.await.unwrap()
}

#[tokio::test]
async fn openai_is_told_that_news_is_not_from_the_user() {
    let sent = second_answer(ApiStyle::Openai).await.to_string();
    assert!(!sent.contains(r#""role":"user""#) || sent.contains("not from the user"), "{sent}");
}

#[tokio::test]
async fn gemini_is_told_that_news_is_not_from_the_user() {
    let sent = second_answer(ApiStyle::Gemini).await.to_string();
    assert!(!sent.contains(r#""role":"user""#) || sent.contains("not from the user"), "{sent}");
}
