use std::{sync::Arc, time::Duration};

use base64::Engine;
use freesky_api::{
    config::{ApiStyle, ModelRef, Provider},
    frame::EncodedImage,
    model::{LiveEvent, LiveInput, LiveSetup, ModelError, ToolCall, ToolResult, ToolSpec, Usage},
};
use freesky_providers::live;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::Mutex};
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::{
        Message,
        handshake::server::{Request, Response},
    },
};
use tokio_util::sync::CancellationToken;

fn test_jpeg() -> EncodedImage {
    EncodedImage { mime: "image/jpeg", width: 4, height: 4, data: Arc::from([0xff, 0xd8, 0xff, 0xd9]) }
}

fn live_setup(speak: bool) -> LiveSetup {
    LiveSetup {
        instructions: "Coordinate the desktop agent.".into(),
        tools: vec![ToolSpec {
            name: "instruct".into(),
            description: "Send a task to the desktop agent".into(),
            parameters: json!({
                "type": "object",
                "properties": { "task": { "type": "string" } },
                "required": ["task"]
            }),
        }],
        voice: Some("marin".into()),
        speak,
    }
}

async fn recv_client_json(ws: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>) -> Value {
    let msg = ws.next().await.expect("ws closed").expect("ws err");
    serde_json::from_str(msg.to_text().expect("expected text")).unwrap()
}

/// The server cuts a reply short when the user speaks, in the middle of a call if need be.
#[tokio::test]
async fn openai_realtime_survives_calls_that_were_cut_short_or_are_no_json() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let call = |id: &str, status: &str, arguments: &str| {
            json!({"id": format!("item_{id}"), "type": "function_call", "status": status, "call_id": id, "name": "instruct",
                   "arguments": arguments})
        };
        // How the server reports a call: its beginning, its arguments, the item, the whole reply.
        let reply = |id: &str, status: &str, arguments: &str| {
            let item = call(id, status, arguments);
            let whole = if status == "completed" { "completed" } else { "cancelled" };
            [
                json!({"type": "response.created", "response": {"id": format!("resp_{id}")}}),
                json!({"type": "response.output_item.added", "item": call(id, "in_progress", "")}),
                json!({"type": "response.function_call_arguments.delta", "call_id": id, "delta": arguments}),
                json!({"type": "response.function_call_arguments.done", "call_id": id, "arguments": arguments}),
                json!({"type": "response.output_item.done", "item": item}),
                json!({"type": "response.done", "response": {"id": format!("resp_{id}"), "status": whole, "output": [item]}}),
            ]
        };
        ws.send(Message::text(json!({"type": "session.created"}).to_string())).await.unwrap();
        recv_client_json(&mut ws).await;
        ws.send(Message::text(json!({"type": "session.updated"}).to_string())).await.unwrap();
        let script = [
            reply("cut", "incomplete", "{\"task\": \"open the calc"),
            reply("wrong", "completed", "{\"task\": open}"),
            reply("good", "completed", "{\"task\": \"open the calculator\"}"),
        ];
        for event in script.concat() {
            ws.send(Message::text(event.to_string())).await.unwrap();
        }
        let answer = recv_client_json(&mut ws).await;
        assert_eq!(
            (&answer["item"]["type"], &answer["item"]["call_id"]),
            (&json!("function_call_output"), &json!("wrong"))
        );
        assert!(answer["item"]["output"].as_str().unwrap().contains("not valid JSON"));
        assert_eq!(recv_client_json(&mut ws).await["type"], "response.create");
    });

    let provider = Provider {
        id: "p".into(),
        style: ApiStyle::Openai,
        base_url: format!("http://{addr}/v1"),
        key_env: None,
        keyless: false,
        account: None,
    };
    let model = ModelRef { provider: "p".into(), model: "gpt-realtime-2.1".into(), coordinates: None };
    let adapter = live(&provider, &model, Some("sk-test".into())).unwrap();
    let mut session = adapter.connect(live_setup(true), CancellationToken::new()).await.unwrap();
    let mut calls = Vec::new();
    for _ in 0..4 {
        match session.events.recv().await.unwrap().expect("a call that cannot be read is no reason to hang up") {
            LiveEvent::ToolCall(call) => calls.push((call.id, call.arguments)),
            LiveEvent::TurnDone => {}
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(calls, [("good".to_string(), json!({"task": "open the calculator"}))]);
    server.await.unwrap();
}

#[tokio::test]
async fn openai_realtime_full_protocol_queueing_silent_tool_and_interruption() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let captured_path = Arc::new(Mutex::new(String::new()));
    let captured_auth = Arc::new(Mutex::new(String::new()));
    let client_msgs = Arc::new(Mutex::new(Vec::<Value>::new()));

    let p_c = captured_path.clone();
    let a_c = captured_auth.clone();
    let m_c = client_msgs.clone();

    let server = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ws = accept_hdr_async(tcp, |req: &Request, resp: Response| {
            *p_c.try_lock().unwrap() = req.uri().to_string();
            if let Some(auth) = req.headers().get("authorization") {
                *a_c.try_lock().unwrap() = auth.to_str().unwrap().to_string();
            }
            Ok(resp)
        })
        .await
        .unwrap();

        ws.send(Message::text(json!({ "type": "session.created" }).to_string())).await.unwrap();
        let update = recv_client_json(&mut ws).await;
        m_c.lock().await.push(update);
        ws.send(Message::text(json!({ "type": "session.updated" }).to_string())).await.unwrap();

        // 1. Audio + Image input
        let audio_msg = recv_client_json(&mut ws).await;
        m_c.lock().await.push(audio_msg);
        let img_msg = recv_client_json(&mut ws).await;
        m_c.lock().await.push(img_msg);

        // Server simulates user speech + model tool call + active audio output.
        ws.send(Message::text(json!({ "type": "input_audio_buffer.speech_started" }).to_string())).await.unwrap();
        ws.send(Message::text(json!({ "type": "input_audio_buffer.speech_stopped" }).to_string())).await.unwrap();
        ws.send(Message::text(
            json!({ "type": "conversation.item.input_audio_transcription.completed", "transcript": "..." }).to_string(),
        ))
        .await
        .unwrap();
        let early = tokio::time::timeout(Duration::from_millis(80), ws.next()).await;
        assert!(early.is_err(), "a noise got a reply");
        ws.send(Message::text(
            json!({ "type": "conversation.item.input_audio_transcription.completed", "transcript": "open browser" })
                .to_string(),
        ))
        .await
        .unwrap();
        assert_eq!(recv_client_json(&mut ws).await["type"], "response.create");

        ws.send(Message::text(json!({ "type": "response.created" }).to_string())).await.unwrap();
        ws.send(Message::text(
            json!({
                "type": "response.output_item.added",
                "item": { "type": "function_call", "id": "item_fc", "call_id": "call_live_1", "name": "instruct" }
            })
            .to_string(),
        ))
        .await
        .unwrap();
        ws.send(Message::text(
            json!({
                "type": "response.function_call_arguments.done",
                "call_id": "call_live_1",
                "name": "instruct",
                "arguments": "{\"task\":\"open browser\"}"
            })
            .to_string(),
        ))
        .await
        .unwrap();

        // Also send audio delta while response is still ACTIVE.
        let pcm_bytes: Vec<u8> = [100i16, -200i16].iter().flat_map(|s| s.to_le_bytes()).collect();
        let b64 = base64::engine::general_purpose::STANDARD.encode(pcm_bytes);
        ws.send(Message::text(
            json!({
                "type": "response.output_audio.delta",
                "item_id": "item_audio_1",
                "content_index": 0,
                "delta": b64
            })
            .to_string(),
        ))
        .await
        .unwrap();

        // Client sends:
        //  (a) ToolResult with speak=false -> must NOT trigger response.create!
        //  (b) Text while response is still active -> item created, response.create QUEUED until response.done!
        let tool_out = recv_client_json(&mut ws).await;
        m_c.lock().await.push(tool_out);
        let queued_text = recv_client_json(&mut ws).await;
        m_c.lock().await.push(queued_text);

        // Verify NO response.create was sent before response.done.
        let early = tokio::time::timeout(Duration::from_millis(80), ws.next()).await;
        assert!(early.is_err(), "adapter sent response.create while response was still active!");

        // Complete turn 1 -> now queued response.create MUST arrive!
        ws.send(Message::text(
            json!({
                "type": "response.done",
                "response": {
                    "status": "completed",
                    "output": [],
                    "usage": { "input_tokens": 50, "input_token_details": { "cached_tokens": 10 }, "output_tokens": 20 }
                }
            })
            .to_string(),
        ))
        .await
        .unwrap();

        let queued_rc = recv_client_json(&mut ws).await;
        assert_eq!(queued_rc["type"], "response.create");
        m_c.lock().await.push(queued_rc);

        // Start turn 2 with audio so client can interrupt it.
        ws.send(Message::text(json!({ "type": "response.created" }).to_string())).await.unwrap();
        ws.send(Message::text(
            json!({
                "type": "response.output_audio.delta",
                "item_id": "item_audio_2",
                "content_index": 0,
                "delta": b64
            })
            .to_string(),
        ))
        .await
        .unwrap();

        // Expect response.cancel AND conversation.item.truncate!
        let cancel_msg = recv_client_json(&mut ws).await;
        let trunc_msg = recv_client_json(&mut ws).await;
        m_c.lock().await.push(cancel_msg);
        m_c.lock().await.push(trunc_msg);

        // Clean close when client drops input.
        let _ = ws.next().await;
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
    let adapter = live(&provider, &model, Some("rt-secret".into())).unwrap();
    assert_eq!(adapter.input_rate(), 24_000);
    assert_eq!(adapter.output_rate(), 24_000);
    assert_eq!(adapter.max_image_fps(), 1.0);

    let mut session = adapter.connect(live_setup(true), CancellationToken::new()).await.unwrap();

    session.input.send(LiveInput::Audio(vec![10, -10, 20, -20])).await.unwrap();
    session.input.send(LiveInput::Image(test_jpeg())).await.unwrap();

    assert_eq!(session.events.recv().await.unwrap().unwrap(), LiveEvent::SpeechStarted);
    assert_eq!(session.events.recv().await.unwrap().unwrap(), LiveEvent::SpeechStopped);
    assert!(matches!(session.events.recv().await, Some(Ok(LiveEvent::UserTranscript { text, .. })) if text == "..."));
    assert_eq!(
        session.events.recv().await.unwrap().unwrap(),
        LiveEvent::UserTranscript { text: "open browser".into(), done: true }
    );
    assert_eq!(
        session.events.recv().await.unwrap().unwrap(),
        LiveEvent::ToolCall(ToolCall {
            id: "call_live_1".into(),
            name: "instruct".into(),
            arguments: json!({"task": "open browser"}),
        })
    );
    assert_eq!(session.events.recv().await.unwrap().unwrap(), LiveEvent::Audio(vec![100, -200]));

    // Send silent tool result + queued text while turn 1 is still active.
    session
        .input
        .send(LiveInput::ToolResult {
            result: ToolResult {
                call_id: "call_live_1".into(),
                name: "instruct".into(),
                text: "started".into(),
                is_error: false,
            },
            speak: false,
        })
        .await
        .unwrap();
    session.input.send(LiveInput::Text("Also check mail".into())).await.unwrap();

    assert_eq!(
        session.events.recv().await.unwrap().unwrap(),
        LiveEvent::Usage(Usage { input_tokens: 50, cached_input_tokens: 10, output_tokens: 20 })
    );
    assert_eq!(session.events.recv().await.unwrap().unwrap(), LiveEvent::TurnDone);

    // Turn 2 audio arrives; interrupt after 450 ms heard.
    assert_eq!(session.events.recv().await.unwrap().unwrap(), LiveEvent::Audio(vec![100, -200]));
    session.input.send(LiveInput::Interrupted { heard_ms: 450 }).await.unwrap();
    drop(session.input);

    server.await.unwrap();

    assert_eq!(*captured_path.lock().await, "/v1/realtime?model=gpt-realtime-2.1");
    assert_eq!(*captured_auth.lock().await, "Bearer rt-secret");

    let msgs = client_msgs.lock().await;
    // session.update shape check
    let upd = &msgs[0];
    assert_eq!(upd["type"], "session.update");
    assert_eq!(upd["session"]["type"], "realtime");
    assert_eq!(upd["session"]["output_modalities"], json!(["audio"]));
    assert_eq!(upd["session"]["audio"]["input"]["format"], json!({ "type": "audio/pcm", "rate": 24000 }));
    assert_eq!(
        upd["session"]["audio"]["input"]["turn_detection"],
        json!({ "type": "semantic_vad", "eagerness": "low", "create_response": false })
    );
    assert_eq!(upd["session"]["audio"]["input"]["noise_reduction"]["type"], "far_field");
    assert!(upd["session"]["audio"]["input"]["transcription"].is_object());
    assert_eq!(upd["session"]["audio"]["output"]["format"], json!({ "type": "audio/pcm", "rate": 24000 }));
    assert_eq!(upd["session"]["audio"]["output"]["voice"], json!("marin"));
    assert_eq!(upd["session"]["tools"][0]["name"], json!("instruct"));

    // audio & image input
    assert_eq!(msgs[1]["type"], "input_audio_buffer.append");
    assert_eq!(msgs[2]["type"], "conversation.item.create");
    assert_eq!(msgs[2]["item"]["content"][0]["type"], "input_image");
    assert!(msgs[2]["item"]["content"][0]["image_url"].as_str().unwrap().starts_with("data:image/jpeg;base64,"));

    // silent tool output
    assert_eq!(msgs[3]["item"]["type"], "function_call_output");
    assert_eq!(msgs[3]["item"]["call_id"], "call_live_1");

    // response.cancel + conversation.item.truncate
    assert_eq!(msgs[6]["type"], "response.cancel");
    assert_eq!(msgs[7]["type"], "conversation.item.truncate");
    assert_eq!(msgs[7]["item_id"], "item_audio_2");
    assert_eq!(msgs[7]["content_index"], 0);
    assert_eq!(msgs[7]["audio_end_ms"], 450);
}

#[tokio::test]
async fn openai_realtime_maps_handshake_http_401_to_unauthorized() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    tokio::spawn(async move {
        let (mut tcp, _) = listener.accept().await.unwrap();
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut buf = [0u8; 1024];
        let _ = tcp.read(&mut buf).await;
        let _ = tcp
            .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 28\r\n\r\n{\"error\":{\"message\":\"bad\"}}")
            .await;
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
    let adapter = live(&provider, &model, Some("bad-key".into())).unwrap();
    let err = adapter.connect(live_setup(false), CancellationToken::new()).await.err().unwrap();
    assert!(matches!(err, ModelError::Unauthorized));
}

#[tokio::test]
async fn gemini_live_setup_video_cap_scheduling_cancel_and_goaway_resumption() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let captured_path = Arc::new(Mutex::new(String::new()));
    let captured_key = Arc::new(Mutex::new(String::new()));
    let conn1_msgs = Arc::new(Mutex::new(Vec::<Value>::new()));
    let conn2_setup = Arc::new(Mutex::new(Value::Null));

    let p_c = captured_path.clone();
    let k_c = captured_key.clone();
    let m1_c = conn1_msgs.clone();
    let s2_c = conn2_setup.clone();

    let server = tokio::spawn(async move {
        // Connection 1
        let (tcp1, _) = listener.accept().await.unwrap();
        let mut ws1 = accept_hdr_async(tcp1, |req: &Request, resp: Response| {
            *p_c.try_lock().unwrap() = req.uri().to_string();
            if let Some(k) = req.headers().get("x-goog-api-key") {
                *k_c.try_lock().unwrap() = k.to_str().unwrap().to_string();
            }
            Ok(resp)
        })
        .await
        .unwrap();

        let setup1 = recv_client_json(&mut ws1).await;
        m1_c.lock().await.push(setup1);
        // Send setupComplete as a Binary JSON frame (real Gemini Live behavior).
        ws1.send(Message::binary(json!({ "setupComplete": {} }).to_string().into_bytes())).await.unwrap();

        let calls = ["c1", "c2"].map(|id| json!({ "id": id, "name": "instruct", "args": {} }));
        ws1.send(Message::text(json!({ "toolCall": { "functionCalls": calls } }).to_string())).await.unwrap();

        // Expect audio (16kHz), only ONE video frame despite client sending two immediately, two toolResponses
        // and a later note about the first call.
        for _ in 0..5 {
            let msg = recv_client_json(&mut ws1).await;
            m1_c.lock().await.push(msg);
        }

        // Send audio output + interruption + toolCall + toolCallCancellation + resumption handle + goAway!
        let pcm_bytes: Vec<u8> = [300i16, -400i16].iter().flat_map(|s| s.to_le_bytes()).collect();
        let b64 = base64::engine::general_purpose::STANDARD.encode(pcm_bytes);
        ws1.send(Message::binary(
            json!({
                "serverContent": {
                    "modelTurn": {
                        "parts": [{ "inlineData": { "mimeType": "audio/pcm;rate=24000", "data": b64 } }]
                    }
                }
            })
            .to_string()
            .into_bytes(),
        ))
        .await
        .unwrap();

        ws1.send(Message::text(json!({ "serverContent": { "interrupted": true } }).to_string())).await.unwrap();
        ws1.send(Message::text(
            json!({
                "toolCall": { "functionCalls": [{ "id": "gc_1", "name": "instruct", "args": { "task": "scroll" } }] }
            })
            .to_string(),
        ))
        .await
        .unwrap();
        ws1.send(Message::text(json!({ "toolCallCancellation": { "ids": ["gc_1"] } }).to_string())).await.unwrap();
        ws1.send(Message::text(
            json!({
                "sessionResumptionUpdate": { "newHandle": "handle_resume_99", "resumable": true }
            })
            .to_string(),
        ))
        .await
        .unwrap();
        ws1.send(Message::text(json!({ "goAway": { "timeLeft": "5s" } }).to_string())).await.unwrap();

        // Connection 2 after goAway reconnect!
        let (tcp2, _) = listener.accept().await.unwrap();
        let mut ws2 = tokio_tungstenite::accept_async(tcp2).await.unwrap();
        let setup2 = recv_client_json(&mut ws2).await;
        *s2_c.lock().await = setup2;
        ws2.send(Message::text(json!({ "setupComplete": {} }).to_string())).await.unwrap();

        // Verify post-reconnect text works seamlessly on the same LiveSession.
        let text_msg = recv_client_json(&mut ws2).await;
        assert_eq!(text_msg["clientContent"]["turns"][0]["parts"][0]["text"], "Still connected");
        ws2.send(Message::text(
            json!({
                "serverContent": {
                    "outputTranscription": { "text": "Yes indeed" },
                    "turnComplete": true
                }
            })
            .to_string(),
        ))
        .await
        .unwrap();

        let _ = ws2.next().await;
    });

    let provider = Provider {
        id: "gemini".into(),
        style: ApiStyle::Gemini,
        base_url: format!("http://{addr}/v1beta"),
        key_env: None,
        keyless: false,
        account: None,
    };
    let model =
        ModelRef { provider: "gemini".into(), model: "gemini-3.1-flash-live-preview".into(), coordinates: None };
    let adapter = live(&provider, &model, Some("gem-live-key".into())).unwrap();
    assert_eq!(adapter.input_rate(), 16_000);
    assert_eq!(adapter.output_rate(), 24_000);
    assert_eq!(adapter.max_image_fps(), 1.0);

    let mut session = adapter.connect(live_setup(true), CancellationToken::new()).await.unwrap();

    for id in ["c1", "c2"] {
        let event = session.events.recv().await.unwrap().unwrap();
        assert!(matches!(event, LiveEvent::ToolCall(call) if call.id == id));
    }

    // Send 1 audio chunk, 2 back-to-back images (second must be dropped by 1 fps cap!),
    // and 2 tool results (speak=false -> SILENT, speak=true -> WHEN_IDLE).
    session.input.send(LiveInput::Audio(vec![1, 2, 3, 4])).await.unwrap();
    session.input.send(LiveInput::Image(test_jpeg())).await.unwrap();
    session.input.send(LiveInput::Image(test_jpeg())).await.unwrap();
    session
        .input
        .send(LiveInput::ToolResult {
            result: ToolResult {
                call_id: "c1".into(),
                name: "instruct".into(),
                text: "working".into(),
                is_error: false,
            },
            speak: false,
        })
        .await
        .unwrap();
    session
        .input
        .send(LiveInput::ToolResult {
            result: ToolResult { call_id: "c2".into(), name: "instruct".into(), text: "done".into(), is_error: false },
            speak: true,
        })
        .await
        .unwrap();
    let progress =
        ToolResult { call_id: "c1".into(), name: "instruct".into(), text: "opening Files".into(), is_error: false };
    session.input.send(LiveInput::ToolResult { result: progress, speak: false }).await.unwrap();

    assert_eq!(session.events.recv().await.unwrap().unwrap(), LiveEvent::Audio(vec![300, -400]));
    assert_eq!(session.events.recv().await.unwrap().unwrap(), LiveEvent::SpeechStarted);
    assert_eq!(
        session.events.recv().await.unwrap().unwrap(),
        LiveEvent::ToolCall(ToolCall {
            id: "gc_1".into(),
            name: "instruct".into(),
            arguments: json!({ "task": "scroll" }),
        })
    );
    assert_eq!(session.events.recv().await.unwrap().unwrap(), LiveEvent::ToolCallsCancelled(vec!["gc_1".into()]));

    // Wait briefly for goAway reconnect, then send text on the resumed session!
    tokio::time::sleep(Duration::from_millis(80)).await;
    session.input.send(LiveInput::Text("Still connected".into())).await.unwrap();
    assert_eq!(
        session.events.recv().await.unwrap().unwrap(),
        LiveEvent::AgentTranscript { text: "Yes indeed".into(), done: false }
    );
    assert_eq!(
        session.events.recv().await.unwrap().unwrap(),
        LiveEvent::AgentTranscript { text: "Yes indeed".into(), done: true }
    );
    assert_eq!(session.events.recv().await.unwrap().unwrap(), LiveEvent::TurnDone);

    drop(session.input);
    server.await.unwrap();

    assert_eq!(
        *captured_path.lock().await,
        "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent"
    );
    assert_eq!(*captured_key.lock().await, "gem-live-key");

    let msgs = conn1_msgs.lock().await;
    let setup = &msgs[0]["setup"];
    assert_eq!(setup["model"], "models/gemini-3.1-flash-live-preview");
    assert_eq!(setup["generationConfig"]["responseModalities"], json!(["AUDIO"]));
    assert_eq!(setup["tools"][0]["functionDeclarations"][0]["behavior"], "NON_BLOCKING");
    assert!(setup["contextWindowCompression"]["slidingWindow"].is_object());
    assert!(setup["sessionResumption"].is_object());

    assert_eq!(msgs[1]["realtimeInput"]["audio"]["mimeType"], "audio/pcm;rate=16000");
    assert_eq!(msgs[2]["realtimeInput"]["video"]["mimeType"], "image/jpeg");
    // Msg 3 & 4 are the two toolResponses (confirming the second video frame was dropped).
    assert_eq!(msgs[3]["toolResponse"]["functionResponses"][0]["scheduling"], "SILENT");
    assert_eq!(msgs[4]["toolResponse"]["functionResponses"][0]["scheduling"], "WHEN_IDLE");
    // A call takes one response, so later news about it arrives as a silent note.
    assert_eq!(
        msgs[5]["clientContent"]["turns"][0]["parts"][0]["text"],
        "[News from FreeSky about instruct, not from the user] opening Files"
    );
    assert_eq!(msgs[5]["clientContent"]["turnComplete"], false);

    // Reconnect setup carried the saved session resumption handle!
    let setup2 = conn2_setup.lock().await;
    assert_eq!(setup2["setup"]["sessionResumption"]["handle"], "handle_resume_99");
}
