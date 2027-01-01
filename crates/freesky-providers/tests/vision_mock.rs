use std::{sync::Arc, time::Duration};

use freesky_api::{
    config::{ApiStyle, ModelRef, ModelSpeed, Provider},
    frame::EncodedImage,
    model::{CoordinateSpace, ModelError, ModelEvent, ModelRequest, Part, ToolCall, ToolResult, ToolSpec, Turn, Usage},
};
use freesky_providers::{list_models, live, presets, transcriber, vision};
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::{Mutex, oneshot},
};
use tokio_util::sync::CancellationToken;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, method, path, query_param},
};

fn test_image() -> EncodedImage {
    EncodedImage { mime: "image/png", width: 2, height: 2, data: Arc::from([0x89, b'P', b'N', b'G', 0x0d, 0x0a]) }
}

fn click_tool() -> ToolSpec {
    ToolSpec {
        name: "click".into(),
        description: "Click a point on screen".into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "x": { "type": "integer" },
                "y": { "type": "integer" },
                "label": { "type": "string" }
            },
            "required": ["x", "y"]
        }),
    }
}

fn simple_request() -> ModelRequest {
    ModelRequest {
        system: "You are a desktop agent.".into(),
        tools: vec![click_tool()],
        turns: vec![Turn::User(vec![Part::Text("Click Save".into()), Part::Image(test_image())])],
        steady: [0, 0],
        max_output_tokens: 512,
    }
}

fn make_provider(style: ApiStyle, base_url: String) -> Provider {
    Provider { id: "test".into(), style, base_url, key_env: None, keyless: false, account: None }
}

fn make_model(name: &str) -> ModelRef {
    ModelRef { provider: "test".into(), model: name.into(), coordinates: None }
}

/// The first event that is not provider state, which precedes the calls it covers.
async fn first_visible(stream: &mut freesky_api::model::ModelStream) -> ModelEvent {
    loop {
        let event = tokio::time::timeout(Duration::from_secs(2), stream.next()).await.unwrap().unwrap().unwrap();
        if !matches!(event, ModelEvent::ProviderState(_)) {
            return event;
        }
    }
}

/// Writes an HTTP/1.1 chunked frame.
async fn write_chunk(sock: &mut tokio::net::TcpStream, data: &[u8]) -> std::io::Result<()> {
    let header = format!("{:x}\r\n", data.len());
    sock.write_all(header.as_bytes()).await?;
    sock.write_all(data).await?;
    sock.write_all(b"\r\n").await?;
    sock.flush().await
}

/// Reads an HTTP request up to the end of headers (and any Content-Length body).
async fn read_http_request(sock: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let mut header_end = None;
    let mut content_len = 0usize;

    loop {
        let n = sock.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if header_end.is_none()
            && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
        {
            header_end = Some(pos + 4);
            let head = String::from_utf8_lossy(&buf[..pos]);
            for line in head.lines() {
                if let Some((k, v)) = line.split_once(':')
                    && k.trim().eq_ignore_ascii_case("content-length")
                {
                    content_len = v.trim().parse().unwrap_or(0);
                }
            }
        }
        if let Some(end) = header_end
            && buf.len() >= end + content_len
        {
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

/// Spawns a raw HTTP/1.1 chunked SSE server that sends `first_part`, waits for `release_rx`
/// (or observes client disconnect on `closed_tx`), then sends `second_part` in 3-byte slices
/// to split right across UTF-8 characters and CRLF boundaries.
async fn spawn_chunked_sse_server(
    first_part: Vec<u8>,
    second_part: Vec<u8>,
    split_bytes: usize,
) -> (String, oneshot::Sender<()>, oneshot::Receiver<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (release_tx, release_rx) = oneshot::channel::<()>();
    let (closed_tx, closed_rx) = oneshot::channel::<()>();

    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let _req = read_http_request(&mut sock).await;
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n";
        sock.write_all(head.as_bytes()).await.unwrap();
        sock.flush().await.unwrap();

        for chunk in first_part.chunks(split_bytes.max(1)) {
            if write_chunk(&mut sock, chunk).await.is_err() {
                let _ = closed_tx.send(());
                return;
            }
            tokio::task::yield_now().await;
        }

        // Hold stream open until either the test releases us or the client disconnects.
        let mut probe = [0u8; 16];
        let mut release_rx = release_rx;
        tokio::select! {
            _ = &mut release_rx => {}
            read_res = sock.read(&mut probe) => {
                if matches!(read_res, Ok(0) | Err(_)) {
                    let _ = closed_tx.send(());
                    return;
                }
            }
        }

        for chunk in second_part.chunks(split_bytes.max(1)) {
            if write_chunk(&mut sock, chunk).await.is_err() {
                let _ = closed_tx.send(());
                return;
            }
            tokio::task::yield_now().await;
        }
        let _ = sock.write_all(b"0\r\n\r\n").await;
        let _ = sock.flush().await;
        let _ = closed_tx.send(());
    });

    (format!("http://{addr}/v1"), release_tx, closed_rx)
}

#[test]
fn presets_and_surface_validation() {
    let list = presets();
    let ids: Vec<&str> = list.iter().map(|p| p.id).collect();
    assert_eq!(ids, vec!["anthropic", "openai", "gemini", "openrouter", "ollama", "lmstudio", "custom"]);
    assert!(list.iter().find(|p| p.id == "ollama").unwrap().keyless);
    assert!(list.iter().find(|p| p.id == "lmstudio").unwrap().keyless);
    assert!(!list.iter().find(|p| p.id == "openai").unwrap().key_url.is_empty());

    let anth = make_provider(ApiStyle::Anthropic, "https://api.anthropic.com/v1".into());
    let chat = make_provider(ApiStyle::OpenaiChat, "https://openrouter.ai/api/v1".into());
    let gem = make_provider(ApiStyle::Gemini, "https://generativelanguage.googleapis.com/v1beta".into());
    let m = make_model("test-model");

    assert!(matches!(live(&anth, &m, Some("k".into())), Err(ModelError::BadRequest(_))));
    assert!(matches!(live(&chat, &m, Some("k".into())), Err(ModelError::BadRequest(_))));
    assert!(matches!(transcriber(&anth, &m, Some("k".into())), Err(ModelError::BadRequest(_))));
    assert!(transcriber(&gem, &m, Some("k".into())).is_ok());

    // Coordinate space guesses and overrides across adapters.
    let v_gem = vision(&gem, &make_model("gemini-3.5-flash-lite"), Some("k".into()), ModelSpeed::Default).unwrap();
    assert_eq!(v_gem.coordinate_space(), CoordinateSpace::Normalized1000);
    let v_qwen = vision(&chat, &make_model("qwen/qwen3-vl-235b"), Some("k".into()), ModelSpeed::Default).unwrap();
    assert_eq!(v_qwen.coordinate_space(), CoordinateSpace::Normalized1000);
    let v_claude = vision(&anth, &make_model("claude-sonnet-5-6"), Some("k".into()), ModelSpeed::Default).unwrap();
    assert_eq!(v_claude.coordinate_space(), CoordinateSpace::Pixels);
    let override_ref = ModelRef {
        provider: "test".into(),
        model: "gemini-3.5-flash-lite".into(),
        coordinates: Some(CoordinateSpace::Pixels),
    };
    let v_override = vision(&gem, &override_ref, Some("k".into()), ModelSpeed::Default).unwrap();
    assert_eq!(v_override.coordinate_space(), CoordinateSpace::Pixels);
}

// ============================================================================
// 1. OpenAI Responses Adapter Tests
// ============================================================================

#[tokio::test]
async fn openai_responses_request_body_parallel_calls_and_state_replay() {
    let server = MockServer::start().await;

    let turn1_sse = concat!(
        "event: response.output_item.added\n",
        "data: {\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{\"type\":\"function_call\",\"id\":\"fc_1\",\"call_id\":\"call_1\",\"name\":\"click\"}}\n\n",
        "event: response.function_call_arguments.delta\n",
        "data: {\"type\":\"response.function_call_arguments.delta\",\"output_index\":0,\"item_id\":\"fc_1\",\"delta\":\"{\\\"x\\\":10,\"}\n\n",
        "event: response.function_call_arguments.delta\n",
        "data: {\"type\":\"response.function_call_arguments.delta\",\"output_index\":0,\"item_id\":\"fc_1\",\"delta\":\"\\\"y\\\":20,\\\"label\\\":\\\"café 🚀\\\"}\"}\n\n",
        "event: response.function_call_arguments.done\n",
        "data: {\"type\":\"response.function_call_arguments.done\",\"output_index\":0,\"item_id\":\"fc_1\",\"arguments\":\"{\\\"x\\\":10,\\\"y\\\":20,\\\"label\\\":\\\"café 🚀\\\"}\"}\n\n",
        "event: response.output_item.added\n",
        "data: {\"type\":\"response.output_item.added\",\"output_index\":1,\"item\":{\"type\":\"function_call\",\"id\":\"fc_2\",\"call_id\":\"call_2\",\"name\":\"click\"}}\n\n",
        "event: response.function_call_arguments.done\n",
        "data: {\"type\":\"response.function_call_arguments.done\",\"output_index\":1,\"item_id\":\"fc_2\",\"arguments\":\"{\\\"x\\\":30,\\\"y\\\":40}\"}\n\n",
        "event: response.output_item.done\n",
        "data: {\"type\":\"response.output_item.done\",\"output_index\":2,\"item\":{\"type\":\"reasoning\",\"id\":\"rs_1\",\"status\":\"completed\",\"summary\":[],\"encrypted_content\":\"enc_abc123\"}}\n\n",
        "event: response.completed\n",
        "data: {\"type\":\"response.completed\",\"response\":{\"output\":[],\"usage\":{\"input_tokens\":100,\"input_tokens_details\":{\"cached_tokens\":40},\"output_tokens\":25}}}\n\n",
    );

    let turn2_sse = concat!(
        "event: response.output_text.delta\n",
        "data: {\"type\":\"response.output_text.delta\",\"delta\":\"All done\"}\n\n",
        "event: response.completed\n",
        "data: {\"type\":\"response.completed\",\"response\":{\"output\":[],\"usage\":{\"input_tokens\":150,\"output_tokens\":5}}}\n\n",
    );

    let seen_bodies = Arc::new(Mutex::new(Vec::<Value>::new()));
    let bodies_clone = seen_bodies.clone();
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .and(header("authorization", "Bearer sk-test-openai"))
        .respond_with(move |req: &wiremock::Request| {
            let v: Value = serde_json::from_slice(&req.body).unwrap();
            let mut guard = bodies_clone.try_lock().unwrap();
            let idx = guard.len();
            guard.push(v);
            let sse = if idx == 0 { turn1_sse } else { turn2_sse };
            ResponseTemplate::new(200).insert_header("content-type", "text/event-stream").set_body_string(sse)
        })
        .mount(&server)
        .await;

    let provider = make_provider(ApiStyle::Openai, format!("{}/v1", server.uri()));
    let model =
        vision(&provider, &make_model("gpt-6.1-terra"), Some("sk-test-openai".into()), ModelSpeed::Default).unwrap();

    // Turn 1
    let mut s = model.stream(simple_request(), CancellationToken::new()).await.unwrap();
    let mut calls = Vec::new();
    let mut state = None;
    let mut usage = None;
    let mut done = false;
    while let Some(ev) = s.next().await {
        match ev.unwrap() {
            ModelEvent::ToolCall(c) => calls.push(c),
            ModelEvent::ProviderState(st) => state = Some(st),
            ModelEvent::Usage(u) => usage = Some(u),
            ModelEvent::Done => done = true,
            _ => {}
        }
    }
    assert!(done);
    assert_eq!(calls.len(), 2);
    assert_eq!(
        calls[0],
        ToolCall {
            id: "call_1".into(),
            name: "click".into(),
            arguments: json!({"x": 10, "y": 20, "label": "café 🚀"})
        }
    );
    assert_eq!(calls[1], ToolCall { id: "call_2".into(), name: "click".into(), arguments: json!({"x": 30, "y": 40}) });
    assert_eq!(usage, Some(Usage { input_tokens: 100, cached_input_tokens: 40, output_tokens: 25 }));
    assert!(state.is_some());

    // Turn 2 replays provider_state and tool results + screenshot.
    let mut req2 = simple_request();
    req2.turns.push(Turn::Assistant { text: String::new(), calls, provider_state: state });
    req2.turns.push(Turn::ToolResults {
        results: vec![
            ToolResult { call_id: "call_1".into(), name: "click".into(), text: "ok".into(), is_error: false },
            ToolResult { call_id: "call_2".into(), name: "click".into(), text: "ok".into(), is_error: false },
        ],
        then: vec![Part::Image(test_image())],
    });

    let mut s2 = model.stream(req2, CancellationToken::new()).await.unwrap();
    let mut text = String::new();
    while let Some(ev) = s2.next().await {
        if let ModelEvent::TextDelta(t) = ev.unwrap() {
            text.push_str(&t);
        }
    }
    assert_eq!(text, "All done");

    let recorded = seen_bodies.lock().await;
    assert_eq!(recorded.len(), 2);
    // Verify turn 1 request shape.
    assert_eq!(recorded[0]["store"], json!(false));
    assert_eq!(recorded[0]["stream"], json!(true));
    assert_eq!(recorded[0]["reasoning"]["effort"], json!("low"));
    assert_eq!(recorded[0]["include"], json!(["reasoning.encrypted_content"]));
    assert!(recorded[0]["input"][0]["content"][1]["image_url"].as_str().unwrap().starts_with("data:image/png;base64,"));

    // Verify turn 2 replayed the encrypted reasoning item without `status`.
    let input2 = recorded[1]["input"].as_array().unwrap();
    let replayed = input2.iter().find(|it| it["type"] == "reasoning").expect("missing replayed reasoning item");
    assert_eq!(replayed["encrypted_content"], json!("enc_abc123"));
    assert!(replayed.get("status").is_none());
    assert!(input2.iter().any(|it| it["type"] == "function_call_output" && it["call_id"] == "call_1"));
}

#[tokio::test]
async fn openai_responses_streams_first_tool_call_while_open_utf8_splits_and_cancel_closes() {
    let first_sse = concat!(
        "event: response.output_item.added\r\n",
        "data: {\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{\"type\":\"function_call\",\"id\":\"fc_1\",\"call_id\":\"c1\",\"name\":\"click\"}}\r\n\r\n",
        "event: response.function_call_arguments.delta\r\n",
        "data: {\"type\":\"response.function_call_arguments.delta\",\"output_index\":0,\"delta\":\"{\\\"x\\\":5,\\\"y\\\":6,\\\"label\\\":\\\"日本語 🚀\\\"}\"}\r\n\r\n",
        "event: response.function_call_arguments.done\r\n",
        "data: {\"type\":\"response.function_call_arguments.done\",\"output_index\":0,\"arguments\":\"{\\\"x\\\":5,\\\"y\\\":6,\\\"label\\\":\\\"日本語 🚀\\\"}\"}\r\n\r\n",
    );
    let rest_sse =
        "event: response.completed\r\ndata: {\"type\":\"response.completed\",\"response\":{\"output\":[]}}\r\n\r\n";

    // Split every 3 bytes so multi-byte UTF-8 characters and \r\n are cut mid-sequence.
    let (base_url, _release_tx, closed_rx) =
        spawn_chunked_sse_server(first_sse.as_bytes().to_vec(), rest_sse.as_bytes().to_vec(), 3).await;

    let provider = make_provider(ApiStyle::Openai, base_url);
    let model = vision(&provider, &make_model("gpt-6.1-terra"), Some("k".into()), ModelSpeed::Default).unwrap();
    let cancel = CancellationToken::new();
    let mut stream = model.stream(simple_request(), cancel.clone()).await.unwrap();

    // First call MUST arrive even though we never fired `release_tx` (server still holds stream open!).
    let ev = tokio::time::timeout(Duration::from_secs(2), stream.next()).await.unwrap().unwrap().unwrap();
    assert_eq!(
        ev,
        ModelEvent::ToolCall(ToolCall {
            id: "c1".into(),
            name: "click".into(),
            arguments: json!({"x": 5, "y": 6, "label": "日本語 🚀"}),
        })
    );

    // Cancelling + dropping the stream must close the TCP connection while the server is still waiting.
    cancel.cancel();
    let cancelled = stream.next().await.unwrap();
    assert!(matches!(cancelled, Err(ModelError::Cancelled)));
    drop(stream);
    tokio::time::timeout(Duration::from_secs(2), closed_rx)
        .await
        .expect("server did not observe closed connection")
        .unwrap();
}

#[tokio::test]
async fn openai_responses_retries_without_rejected_param_and_remembers() {
    let server = MockServer::start().await;
    let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen_c = seen.clone();

    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .respond_with(move |req: &wiremock::Request| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            seen_c.try_lock().unwrap().push(body.clone());
            if body.get("service_tier").is_some() {
                return ResponseTemplate::new(400).set_body_json(json!({
                    "error": {
                        "message": "Unsupported parameter: 'service_tier' is not supported with this model.",
                        "param": "service_tier",
                        "code": "unsupported_parameter"
                    }
                }));
            }
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string("data: {\"type\":\"response.completed\",\"response\":{\"output\":[]}}\n\n")
        })
        .mount(&server)
        .await;

    let provider = make_provider(ApiStyle::Openai, format!("{}/v1", server.uri()));
    let model = vision(&provider, &make_model("gpt-6-luna"), Some("k".into()), ModelSpeed::Fastest).unwrap();

    // First call: 400 on service_tier -> retried once without it -> succeeds.
    let mut s1 = model.stream(simple_request(), CancellationToken::new()).await.unwrap();
    assert_eq!(s1.next().await.unwrap().unwrap(), ModelEvent::Done);

    // Second call on same session: omits service_tier immediately (no 400).
    let mut s2 = model.stream(simple_request(), CancellationToken::new()).await.unwrap();
    assert_eq!(s2.next().await.unwrap().unwrap(), ModelEvent::Done);

    let bodies = seen.lock().await;
    assert_eq!(bodies.len(), 3);
    assert_eq!(bodies[0]["service_tier"], json!("priority"));
    assert!(bodies[1].get("service_tier").is_none());
    assert!(bodies[2].get("service_tier").is_none());
}

#[tokio::test]
async fn openai_responses_error_mapping_and_malformed_stream() {
    let server = MockServer::start().await;
    let provider = make_provider(ApiStyle::Openai, format!("{}/v1", server.uri()));
    let model =
        vision(&provider, &make_model("gpt-missing"), Some("secret-token-xyz".into()), ModelSpeed::Default).unwrap();

    // 401
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .respond_with(ResponseTemplate::new(401))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    assert!(matches!(model.stream(simple_request(), CancellationToken::new()).await, Err(ModelError::Unauthorized)));

    // 404 -> UnknownModel
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .respond_with(ResponseTemplate::new(404))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    assert!(
        matches!(model.stream(simple_request(), CancellationToken::new()).await, Err(ModelError::UnknownModel(ref m)) if m == "gpt-missing")
    );

    // 429 with Retry-After
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "12"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    assert!(matches!(
        model.stream(simple_request(), CancellationToken::new()).await,
        Err(ModelError::RateLimited { retry_after: Some(d) }) if d == Duration::from_secs(12)
    ));

    // 502 raw HTML + leaked key gets scrubbed
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .respond_with(
            ResponseTemplate::new(502)
                .insert_header("content-type", "text/html")
                .set_body_string("<html><body>502 Bad Gateway secret-token-xyz</body></html>"),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let err = model.stream(simple_request(), CancellationToken::new()).await.err().unwrap();
    assert!(matches!(err, ModelError::Server(_)));
    assert!(!err.to_string().contains("<html"));
    assert!(!err.to_string().contains("secret-token-xyz"));

    // Malformed JSON mid-stream
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .respond_with(ResponseTemplate::new(200).set_body_string("data: {not-valid-json}\n\n"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let mut s = model.stream(simple_request(), CancellationToken::new()).await.unwrap();
    assert!(matches!(s.next().await.unwrap(), Err(ModelError::Protocol(_))));

    // Truncated stream without response.completed
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string("data: {\"type\":\"response.output_text.delta\",\"delta\":\"hi\"}\n\n"),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let mut s = model.stream(simple_request(), CancellationToken::new()).await.unwrap();
    assert_eq!(s.next().await.unwrap().unwrap(), ModelEvent::TextDelta("hi".into()));
    assert!(matches!(s.next().await.unwrap(), Err(ModelError::Protocol(_))));
}

// ============================================================================
// 2. OpenAI Chat Completions Adapter Tests
// ============================================================================

#[tokio::test]
async fn openai_chat_quirks_images_in_user_message_object_args_and_omitted_ids() {
    let server = MockServer::start().await;
    let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen_c = seen.clone();

    // Emulates Ollama/LM Studio: whole calls in one chunk, object arguments, omitted IDs, no usage, no [DONE].
    let ollama_sse = "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"function\":{\"name\":\"click\",\"arguments\":{\"x\":12,\"y\":34}}},{\"function\":{\"name\":\"click\",\"arguments\":{\"x\":56,\"y\":78}}}]},\"finish_reason\":\"tool_calls\"}]}\n\n";

    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(move |req: &wiremock::Request| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            seen_c.try_lock().unwrap().push(body);
            ResponseTemplate::new(200).insert_header("content-type", "text/event-stream").set_body_string(ollama_sse)
        })
        .mount(&server)
        .await;

    let provider = Provider {
        id: "ollama".into(),
        style: ApiStyle::OpenaiChat,
        base_url: format!("{}/v1", server.uri()),
        key_env: None,
        keyless: true,
        account: None,
    };
    let model = vision(&provider, &make_model("qwen3-vl:8b"), None, ModelSpeed::Default).unwrap();

    let mut req = simple_request();
    req.turns.push(Turn::Assistant {
        text: String::new(),
        calls: vec![ToolCall { id: "c0".into(), name: "click".into(), arguments: json!({"x": 1, "y": 2}) }],
        provider_state: Some(
            json!({"provider": "openai_chat", "reasoning_details": [{"type": "summary", "text": "s"}]}),
        ),
    });
    req.turns.push(Turn::ToolResults {
        results: vec![ToolResult {
            call_id: "c0".into(),
            name: "click".into(),
            text: "clicked".into(),
            is_error: false,
        }],
        then: vec![Part::Image(test_image())],
    });

    let mut s = model.stream(req, CancellationToken::new()).await.unwrap();
    let mut calls = Vec::new();
    let mut done = false;
    while let Some(ev) = s.next().await {
        match ev.unwrap() {
            ModelEvent::ToolCall(c) => calls.push(c),
            ModelEvent::Done => done = true,
            _ => {}
        }
    }
    assert!(done);
    assert_eq!(calls.len(), 2);
    assert!(!calls[0].id.is_empty());
    assert_ne!(calls[0].id, calls[1].id);
    assert_eq!(calls[0].arguments, json!({"x": 12, "y": 34}));
    assert_eq!(calls[1].arguments, json!({"x": 56, "y": 78}));

    // Verify tool message carries plain string only and follow-up image lives in a following user message.
    let bodies = seen.lock().await;
    let msgs = bodies[0]["messages"].as_array().unwrap();
    let tool_idx = msgs.iter().position(|m| m["role"] == "tool").expect("tool message missing");
    assert!(msgs[tool_idx]["content"].is_string());
    assert_eq!(msgs[tool_idx + 1]["role"], json!("user"));
    assert_eq!(msgs[tool_idx + 1]["content"][0]["type"], json!("image_url"));
    // Verify reasoning_details replay on assistant message.
    let asst = msgs.iter().find(|m| m["role"] == "assistant").unwrap();
    assert_eq!(asst["reasoning_details"][0]["text"], json!("s"));
}

#[tokio::test]
async fn openai_chat_emits_first_tool_call_while_stream_open_and_utf8_splits() {
    let first_sse = concat!(
        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_a\",\"type\":\"function\",\"function\":{\"name\":\"click\",\"arguments\":\"{\\\"x\\\":1,\"}}]}}]}\n\n",
        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"y\\\":2,\\\"label\\\":\\\"über 🎯\\\"}\"}}]}}]}\n\n",
    );
    let second_sse = concat!(
        "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":1,\"id\":\"call_b\",\"type\":\"function\",\"function\":{\"name\":\"click\",\"arguments\":\"{\\\"x\\\":3,\\\"y\\\":4}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n",
        "data: [DONE]\n\n",
    );

    let (base_url, release_tx, _closed_rx) =
        spawn_chunked_sse_server(first_sse.as_bytes().to_vec(), second_sse.as_bytes().to_vec(), 3).await;

    let provider = make_provider(ApiStyle::OpenaiChat, base_url);
    let model = vision(&provider, &make_model("gpt-6-luna"), Some("k".into()), ModelSpeed::Default).unwrap();
    let mut s = model.stream(simple_request(), CancellationToken::new()).await.unwrap();

    // First tool call MUST arrive before releasing the second half of the stream!
    let ev1 = tokio::time::timeout(Duration::from_secs(2), s.next()).await.unwrap().unwrap().unwrap();
    assert_eq!(
        ev1,
        ModelEvent::ToolCall(ToolCall {
            id: "call_a".into(),
            name: "click".into(),
            arguments: json!({"x": 1, "y": 2, "label": "über 🎯"}),
        })
    );

    let _ = release_tx.send(());
    let ev2 = tokio::time::timeout(Duration::from_secs(2), s.next()).await.unwrap().unwrap().unwrap();
    assert_eq!(
        ev2,
        ModelEvent::ToolCall(ToolCall {
            id: "call_b".into(),
            name: "click".into(),
            arguments: json!({"x": 3, "y": 4})
        })
    );
    assert_eq!(s.next().await.unwrap().unwrap(), ModelEvent::Done);
}

#[tokio::test]
async fn openai_chat_retries_without_rejected_param_and_switches_max_tokens() {
    let server = MockServer::start().await;
    let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen_c = seen.clone();

    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(move |req: &wiremock::Request| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            seen_c.try_lock().unwrap().push(body.clone());
            if body.get("reasoning_effort").is_some() {
                return ResponseTemplate::new(400).set_body_json(json!({
                    "error": { "message": "Unrecognized request argument supplied: reasoning_effort", "param": "reasoning_effort" }
                }));
            }
            if body.get("max_tokens").is_some() {
                return ResponseTemplate::new(400).set_body_json(json!({
                    "error": { "message": "Unsupported parameter: 'max_tokens' is not supported with this model. Use 'max_completion_tokens' instead.", "param": "max_tokens" }
                }));
            }
            ResponseTemplate::new(200)
                .set_body_string("data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n")
        })
        .mount(&server)
        .await;

    let provider = make_provider(ApiStyle::OpenaiChat, format!("{}/v1", server.uri()));
    let model = vision(&provider, &make_model("o3-mini"), Some("k".into()), ModelSpeed::Default).unwrap();

    let mut s = model.stream(simple_request(), CancellationToken::new()).await.unwrap();
    assert_eq!(s.next().await.unwrap().unwrap(), ModelEvent::Done);

    // Second request remembers both rejections and succeeds in 1 shot.
    let mut s2 = model.stream(simple_request(), CancellationToken::new()).await.unwrap();
    assert_eq!(s2.next().await.unwrap().unwrap(), ModelEvent::Done);

    let bodies = seen.lock().await;
    assert_eq!(bodies.len(), 4);
    assert!(bodies[3].get("reasoning_effort").is_none());
    assert!(bodies[3].get("max_tokens").is_none());
    assert_eq!(bodies[3]["max_completion_tokens"], json!(512));
}

// ============================================================================
// 3. Anthropic Messages Adapter Tests
// ============================================================================

#[tokio::test]
async fn anthropic_prompt_caching_signed_thinking_replay_parallel_calls_and_529() {
    let server = MockServer::start().await;
    let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen_c = seen.clone();

    let turn1_sse = concat!(
        "event: message_start\n",
        "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":50,\"cache_creation_input_tokens\":100,\"cache_read_input_tokens\":200,\"output_tokens\":1}}}\n\n",
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Need to click\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"sig_xyz\"}}\n\n",
        "event: content_block_stop\n",
        "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"click\",\"input\":{}}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"x\\\":100,\\\"y\\\":200}\"}}\n\n",
        "event: content_block_stop\n",
        "data: {\"type\":\"content_block_stop\",\"index\":1}\n\n",
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_2\",\"name\":\"click\",\"input\":{}}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"x\\\":300,\\\"y\\\":400}\"}}\n\n",
        "event: content_block_stop\n",
        "data: {\"type\":\"content_block_stop\",\"index\":2}\n\n",
        "event: message_delta\n",
        "data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":42}}\n\n",
        "event: message_stop\n",
        "data: {\"type\":\"message_stop\"}\n\n",
    );

    let turn2_sse = concat!(
        "event: message_start\n",
        "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":20,\"output_tokens\":5}}}\n\n",
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Done\"}}\n\n",
        "event: content_block_stop\n",
        "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
        "event: message_stop\n",
        "data: {\"type\":\"message_stop\"}\n\n",
    );

    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .and(header("x-api-key", "sk-ant-test"))
        .and(header("anthropic-version", "2023-06-01"))
        .respond_with(move |req: &wiremock::Request| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            let mut g = seen_c.try_lock().unwrap();
            let n = g.len();
            g.push(body);
            let sse = if n == 0 { turn1_sse } else { turn2_sse };
            ResponseTemplate::new(200).insert_header("content-type", "text/event-stream").set_body_string(sse)
        })
        .mount(&server)
        .await;

    let provider = make_provider(ApiStyle::Anthropic, format!("{}/v1", server.uri()));
    let model =
        vision(&provider, &make_model("claude-sonnet-5-6"), Some("sk-ant-test".into()), ModelSpeed::Default).unwrap();

    let mut s = model.stream(simple_request(), CancellationToken::new()).await.unwrap();
    let mut calls = Vec::new();
    let mut state = None;
    let mut usage = None;
    while let Some(ev) = s.next().await {
        match ev.unwrap() {
            ModelEvent::ToolCall(c) => calls.push(c),
            ModelEvent::ProviderState(st) => state = Some(st),
            ModelEvent::Usage(u) => usage = Some(u),
            _ => {}
        }
    }
    assert_eq!(calls.len(), 2);
    assert_eq!(usage, Some(Usage { input_tokens: 350, cached_input_tokens: 200, output_tokens: 42 }));
    assert!(state.is_some());

    // Turn 2 replays signed thinking block first and caches everything up to its end.
    let mut req2 = simple_request();
    req2.turns.push(Turn::Assistant { text: String::new(), calls, provider_state: state });
    req2.turns.push(Turn::ToolResults {
        results: vec![
            ToolResult { call_id: "toolu_1".into(), name: "click".into(), text: "ok".into(), is_error: false },
            ToolResult { call_id: "toolu_2".into(), name: "click".into(), text: "ok".into(), is_error: false },
        ],
        then: vec![Part::Image(test_image())],
    });
    let mut s2 = model.stream(req2, CancellationToken::new()).await.unwrap();
    let mut text = String::new();
    while let Some(ev) = s2.next().await {
        if let ModelEvent::TextDelta(t) = ev.unwrap() {
            text.push_str(&t);
        }
    }
    assert_eq!(text, "Done");

    let bodies = seen.lock().await;
    assert_eq!(cache_marks(&bodies[0]), ["/system/0", "/messages/0/content/1"]);
    assert_eq!(bodies[0]["output_config"]["effort"], json!("low"));
    // Turn 2 replayed signed thinking first.
    assert_eq!(cache_marks(&bodies[1]), ["/system/0", "/messages/2/content/2"]);
    let msgs2 = bodies[1]["messages"].as_array().unwrap();
    assert_eq!(msgs2[1]["role"], json!("assistant"));
    assert_eq!(msgs2[1]["content"][0]["type"], json!("thinking"));
    assert_eq!(msgs2[1]["content"][0]["signature"], json!("sig_xyz"));

    // Anthropic 529 Overloaded error.
    let err_server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(529).set_body_json(json!({
            "type": "error",
            "error": { "type": "overloaded_error", "message": "Overloaded" }
        })))
        .mount(&err_server)
        .await;
    let p_err = make_provider(ApiStyle::Anthropic, format!("{}/v1", err_server.uri()));
    let m_err = vision(&p_err, &make_model("claude-haiku-5-5"), Some("k".into()), ModelSpeed::Default).unwrap();
    assert!(matches!(m_err.stream(simple_request(), CancellationToken::new()).await, Err(ModelError::Server(_))));
}

/// Where a request has cache marks, in the order in which the provider reads it.
fn cache_marks(body: &Value) -> Vec<String> {
    fn walk(value: &Value, path: &str, found: &mut Vec<String>) {
        match value {
            Value::Object(fields) => {
                if let Some(mark) = fields.get("cache_control") {
                    assert_eq!(*mark, json!({"type": "ephemeral"}));
                    found.push(path.to_owned());
                }
                fields.iter().for_each(|(name, value)| walk(value, &format!("{path}/{name}"), found));
            }
            Value::Array(items) => {
                items.iter().enumerate().for_each(|(n, value)| walk(value, &format!("{path}/{n}"), found));
            }
            _ => {}
        }
    }
    let mut found = vec![];
    for part in ["tools", "system", "messages"] {
        walk(&body[part], &format!("/{part}"), &mut found);
    }
    found
}

/// A task after so many steps, of which the oldest pictures have left.
fn long_task(steps: usize, left: usize, steady: [usize; 2]) -> ModelRequest {
    let screen = |n: usize| {
        let picture = if n < left { Part::Text("[an earlier picture]".into()) } else { Part::Image(test_image()) };
        vec![Part::Text(format!("[The screen after step {n}.]")), picture]
    };
    let mut request = simple_request();
    request.turns = vec![Turn::User(screen(0))];
    for n in 1..=steps {
        let id = format!("toolu_{n}");
        let arguments = json!({"y": n, "x": 7, "label": "Save"});
        request.turns.push(Turn::Assistant {
            text: String::new(),
            calls: vec![ToolCall { id: id.clone(), name: "click".into(), arguments }],
            provider_state: None,
        });
        let result = ToolResult { call_id: id, name: "click".into(), text: "ok".into(), is_error: false };
        request.turns.push(Turn::ToolResults { results: vec![result], then: screen(n) });
    }
    request.steady = steady;
    request
}

#[tokio::test]
async fn anthropic_reads_the_start_from_the_cache_when_old_pictures_leave() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(|req: &wiremock::Request| {
            // As a server that knows no cache marks would answer.
            if req.headers.get("x-api-key").is_some_and(|key| key == "strict")
                && String::from_utf8_lossy(&req.body).contains("cache_control")
            {
                let error = json!({"error": {"message": "cache_control: Extra inputs are not permitted"}});
                return ResponseTemplate::new(400).set_body_json(error);
            }
            let done = "data: {\"type\":\"message_stop\"}\n\n";
            ResponseTemplate::new(200).insert_header("content-type", "text/event-stream").set_body_string(done)
        })
        .mount(&server)
        .await;
    let send = async |key: &str, request: ModelRequest| {
        let provider = make_provider(ApiStyle::Anthropic, format!("{}/v1", server.uri()));
        let model = vision(&provider, &make_model("claude-haiku-5-5"), Some(key.into()), ModelSpeed::Default).unwrap();
        drop(model.stream(request, CancellationToken::new()).await.unwrap());
        server.received_requests().await.unwrap().last().unwrap().body_json::<Value>().unwrap()
    };

    // The pictures of turns 0 to 8 have left, later those up to turn 18. Each time 2 stay, and the present one.
    let before = send("k", long_task(11, 5, [10, 0])).await;
    let after = send("k", long_task(12, 10, [20, 10])).await;
    assert_eq!(cache_marks(&before), ["/system/0", "/messages/9/content/0", "/messages/22/content/2"]);
    assert_eq!(
        cache_marks(&after),
        ["/system/0", "/messages/9/content/0", "/messages/19/content/0", "/messages/24/content/2"]
    );
    // The marks themselves do not count for the provider, and the last one moves.
    let start = |body: &Value| {
        let messages = &body["messages"].as_array().unwrap()[..10];
        json!([body["tools"], body["system"], messages]).to_string()
    };
    assert_eq!(start(&before), start(&after));
    assert_ne!(before["messages"][10], after["messages"][10]);

    // Nobody asks this again, and without a system prompt the tools are what comes first.
    let mut question = simple_request();
    question.tools.clear();
    assert_eq!(cache_marks(&send("k", question).await), ["/system/0"]);
    let mut without_system = simple_request();
    without_system.system.clear();
    assert_eq!(cache_marks(&send("k", without_system).await), ["/tools/0", "/messages/0/content/1"]);

    let nowhere: [&str; 0] = [];
    assert_eq!(cache_marks(&send("strict", long_task(12, 10, [20, 10])).await), nowhere);
}

/// Anthropic refuses a request with thinking that came after something else than what stands before it now.
#[tokio::test]
async fn anthropic_gets_thinking_back_only_while_nothing_before_it_has_changed() {
    let server = MockServer::start().await;
    let asked = std::sync::atomic::AtomicUsize::new(0);
    Mock::given(method("POST"))
        .respond_with(move |_: &wiremock::Request| {
            let n = asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let events = [
                json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": "", "signature": format!("sig_{n}")}}),
                json!({"type": "content_block_stop", "index": 0}),
                json!({"type": "content_block_start", "index": 1, "content_block": {"type": "tool_use", "id": format!("toolu_{n}"), "name": "click", "input": {"x": n, "y": 1}}}),
                json!({"type": "content_block_stop", "index": 1}),
                json!({"type": "message_stop"}),
            ];
            let events: String = events.iter().map(|event| format!("data: {event}\n\n")).collect();
            ResponseTemplate::new(200).insert_header("content-type", "text/event-stream").set_body_string(events)
        })
        .mount(&server)
        .await;
    let provider = make_provider(ApiStyle::Anthropic, format!("{}/v1", server.uri()));
    let model = vision(&provider, &make_model("claude-haiku-5-5"), Some("k".into()), ModelSpeed::Default).unwrap();
    // Takes a step and says which thinking and which calls it has sent back.
    let step = async |request: &mut ModelRequest| {
        let mut reply = model.stream(request.clone(), CancellationToken::new()).await.unwrap();
        let (mut calls, mut provider_state) = (vec![], None);
        while let Some(event) = reply.next().await {
            match event.unwrap() {
                ModelEvent::ToolCall(call) => calls.push(call),
                ModelEvent::ProviderState(state) => provider_state = Some(state),
                _ => {}
            }
        }
        let results = calls.iter().map(|call: &ToolCall| ToolResult {
            call_id: call.id.clone(),
            name: call.name.clone(),
            text: "ok".into(),
            is_error: false,
        });
        let results = Turn::ToolResults { results: results.collect(), then: vec![Part::Image(test_image())] };
        request.turns.extend([Turn::Assistant { text: String::new(), calls, provider_state }, results]);
        let body = server.received_requests().await.unwrap().last().unwrap().body_json::<Value>().unwrap();
        let blocks = body["messages"].as_array().unwrap().iter().flat_map(|m| m["content"].as_array().unwrap().clone());
        let blocks: Vec<Value> = blocks.collect();
        let all = |kind: &str, field: &str| -> Vec<String> {
            let found = blocks.iter().filter(|block| block["type"] == kind);
            found.map(|block| block[field].as_str().unwrap().to_owned()).collect()
        };
        (all("thinking", "signature"), all("tool_use", "id").len())
    };
    let picture_leaves = |turn: &mut Turn| {
        let (Turn::User(parts) | Turn::ToolResults { then: parts, .. }) = turn else { panic!("not the user's") };
        *parts.last_mut().unwrap() = Part::Text("[an earlier picture]".into());
    };
    let sig = |names: &[usize]| names.iter().map(|n| format!("sig_{n}")).collect::<Vec<_>>();

    let mut request = simple_request();
    assert_eq!(step(&mut request).await, (sig(&[]), 0));
    assert_eq!(step(&mut request).await, (sig(&[0]), 1));
    // A cache mark is no change.
    request.steady = [2, 0];
    assert_eq!(step(&mut request).await, (sig(&[0, 1]), 2));
    picture_leaves(&mut request.turns[2]);
    assert_eq!(step(&mut request).await, (sig(&[0]), 3), "what came before the change is still right");
    assert_eq!(step(&mut request).await, (sig(&[0, 3]), 4), "and so is what came after it");
    picture_leaves(&mut request.turns[0]);
    assert_eq!(step(&mut request).await, (sig(&[]), 5));
    assert_eq!(step(&mut request).await, (sig(&[5]), 6));
    request.system.push_str(" Anna is a colleague.");
    assert_eq!(step(&mut request).await, (sig(&[]), 7));
    request.tools[0].description.push('.');
    assert_eq!(step(&mut request).await, (sig(&[]), 8));
    assert_eq!(step(&mut request).await, (sig(&[8]), 9));
}

#[tokio::test]
async fn anthropic_emits_tool_call_while_stream_open_and_retries_rejected_param() {
    let first_sse = concat!(
        "event: message_start\n",
        "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":10,\"output_tokens\":1}}}\n\n",
        "event: content_block_start\n",
        "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"tu_1\",\"name\":\"click\",\"input\":{}}}\n\n",
        "event: content_block_delta\n",
        "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"x\\\":7,\\\"y\\\":8,\\\"label\\\":\\\"émoji ✨\\\"}\"}}\n\n",
        "event: content_block_stop\n",
        "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
    );
    let second_sse = "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";

    let (base_url, _release_tx, closed_rx) =
        spawn_chunked_sse_server(first_sse.as_bytes().to_vec(), second_sse.as_bytes().to_vec(), 3).await;
    let provider = make_provider(ApiStyle::Anthropic, base_url);
    let model = vision(&provider, &make_model("claude-haiku-5-5"), Some("k".into()), ModelSpeed::Default).unwrap();

    let cancel = CancellationToken::new();
    let mut s = model.stream(simple_request(), cancel.clone()).await.unwrap();
    let ev = first_visible(&mut s).await;
    assert_eq!(
        ev,
        ModelEvent::ToolCall(ToolCall {
            id: "tu_1".into(),
            name: "click".into(),
            arguments: json!({"x": 7, "y": 8, "label": "émoji ✨"}),
        })
    );
    cancel.cancel();
    assert!(matches!(s.next().await.unwrap(), Err(ModelError::Cancelled)));
    drop(s);
    tokio::time::timeout(Duration::from_secs(2), closed_rx).await.unwrap().unwrap();

    // Retry without rejected output_config.
    let mock = MockServer::start().await;
    let count = Arc::new(Mutex::new(0usize));
    let count_c = count.clone();
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(move |req: &wiremock::Request| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            *count_c.try_lock().unwrap() += 1;
            if body.get("output_config").is_some() {
                return ResponseTemplate::new(400).set_body_json(json!({
                    "type": "error",
                    "error": { "type": "invalid_request_error", "message": "output_config: Extra inputs are not permitted" }
                }));
            }
            ResponseTemplate::new(200).set_body_string("event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n")
        })
        .mount(&mock)
        .await;
    let p2 = make_provider(ApiStyle::Anthropic, format!("{}/v1", mock.uri()));
    let m2 = vision(&p2, &make_model("claude-3-5-haiku"), Some("k".into()), ModelSpeed::Default).unwrap();
    let mut s1 = m2.stream(simple_request(), CancellationToken::new()).await.unwrap();
    assert_eq!(s1.next().await.unwrap().unwrap(), ModelEvent::Done);
    let mut s2 = m2.stream(simple_request(), CancellationToken::new()).await.unwrap();
    assert_eq!(s2.next().await.unwrap().unwrap(), ModelEvent::Done);
    assert_eq!(*count.lock().await, 3);
}

// ============================================================================
// 4. Gemini Adapter Tests
// ============================================================================

#[tokio::test]
async fn gemini_thought_signature_replay_synthetic_ids_and_param_retry() {
    let server = MockServer::start().await;
    let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
    let seen_c = seen.clone();

    // First call omits id (synthetic id must be generated and omitted when echoed back),
    // second call has a real id, first carries a thoughtSignature, and a trailing empty text part
    // carries another thoughtSignature that must also be preserved across turns.
    let turn1_sse = "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"thought\":true,\"text\":\"thinking...\",\"thoughtSignature\":\"sig_thought\"},{\"functionCall\":{\"name\":\"click\",\"args\":{\"x\":250,\"y\":500}},\"thoughtSignature\":\"sig_call1\"},{\"functionCall\":{\"id\":\"real_2\",\"name\":\"click\",\"args\":{\"x\":750,\"y\":800}}},{\"text\":\"\",\"thoughtSignature\":\"sig_trailing\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":90,\"cachedContentTokenCount\":30,\"candidatesTokenCount\":15,\"thoughtsTokenCount\":10}}\n\n";
    let turn2_sse = "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"Clicked both\"}]},\"finishReason\":\"STOP\"}]}\n\n";

    Mock::given(method("POST"))
        .and(path("/v1beta/models/gemini-3.5-flash-lite:streamGenerateContent"))
        .and(query_param("alt", "sse"))
        .and(header("x-goog-api-key", "gem-key"))
        .respond_with(move |req: &wiremock::Request| {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            let mut g = seen_c.try_lock().unwrap();
            let idx = g.len();
            g.push(body.clone());
            // First request rejects MINIMAL thinkingLevel -> retries with LOW.
            if body.pointer("/generationConfig/thinkingConfig/thinkingLevel").and_then(Value::as_str) == Some("MINIMAL") {
                return ResponseTemplate::new(400).set_body_json(json!({
                    "error": { "code": 400, "message": "Invalid value MINIMAL for thinkingLevel", "status": "INVALID_ARGUMENT" }
                }));
            }
            let sse = if idx <= 1 { turn1_sse } else { turn2_sse };
            ResponseTemplate::new(200).insert_header("content-type", "text/event-stream").set_body_string(sse)
        })
        .mount(&server)
        .await;

    let provider = make_provider(ApiStyle::Gemini, format!("{}/v1beta", server.uri()));
    let model =
        vision(&provider, &make_model("gemini-3.5-flash-lite"), Some("gem-key".into()), ModelSpeed::Fastest).unwrap();

    let mut s = model.stream(simple_request(), CancellationToken::new()).await.unwrap();
    let mut calls = Vec::new();
    let mut text = String::new();
    let mut state = None;
    let mut usage = None;
    while let Some(ev) = s.next().await {
        match ev.unwrap() {
            ModelEvent::TextDelta(t) => text.push_str(&t),
            ModelEvent::ToolCall(c) => calls.push(c),
            ModelEvent::ProviderState(st) => state = Some(st),
            ModelEvent::Usage(u) => usage = Some(u),
            _ => {}
        }
    }
    // Thought text must NEVER leak as TextDelta.
    assert!(text.is_empty());
    assert_eq!(calls.len(), 2);
    assert!(!calls[0].id.is_empty());
    assert_eq!(calls[1].id, "real_2");
    assert_eq!(usage, Some(Usage { input_tokens: 90, cached_input_tokens: 30, output_tokens: 25 }));
    assert!(state.is_some());

    // Turn 2 replays thoughtSignature and maps synthetic id back cleanly.
    let mut req2 = simple_request();
    req2.turns.push(Turn::Assistant { text: String::new(), calls: calls.clone(), provider_state: state });
    req2.turns.push(Turn::ToolResults {
        results: vec![
            ToolResult { call_id: calls[0].id.clone(), name: "click".into(), text: "ok".into(), is_error: false },
            ToolResult { call_id: "real_2".into(), name: "click".into(), text: "ok".into(), is_error: false },
        ],
        then: vec![Part::Image(test_image())],
    });
    let mut s2 = model.stream(req2, CancellationToken::new()).await.unwrap();
    let mut reply = String::new();
    while let Some(ev) = s2.next().await {
        if let ModelEvent::TextDelta(t) = ev.unwrap() {
            reply.push_str(&t);
        }
    }
    assert_eq!(reply, "Clicked both");

    let bodies = seen.lock().await;
    assert_eq!(bodies.len(), 3);
    // Retried with LOW and remembered for turn 2.
    assert_eq!(bodies[0]["generationConfig"]["thinkingConfig"]["thinkingLevel"], json!("MINIMAL"));
    assert_eq!(bodies[1]["generationConfig"]["thinkingConfig"]["thinkingLevel"], json!("LOW"));
    assert_eq!(bodies[2]["generationConfig"]["thinkingConfig"]["thinkingLevel"], json!("LOW"));

    // Verify replayed model turn has thought part + thoughtSignature on call 0, no synthetic id, real id on call 1,
    // and the trailing empty text part's thoughtSignature.
    let model_parts = bodies[2]["contents"][1]["parts"].as_array().unwrap();
    assert_eq!(model_parts[0]["thought"], json!(true));
    assert_eq!(model_parts[0]["thoughtSignature"], json!("sig_thought"));
    assert_eq!(model_parts[1]["thoughtSignature"], json!("sig_call1"));
    assert!(model_parts[1]["functionCall"].get("id").is_none());
    assert_eq!(model_parts[2]["functionCall"]["id"], json!("real_2"));
    assert_eq!(model_parts[3]["text"], json!(""));
    assert_eq!(model_parts[3]["thoughtSignature"], json!("sig_trailing"));

    // Verify functionResponse omits synthetic id and preserves real id.
    let resp_parts = bodies[2]["contents"][2]["parts"].as_array().unwrap();
    assert!(resp_parts[0]["functionResponse"].get("id").is_none());
    assert_eq!(resp_parts[1]["functionResponse"]["id"], json!("real_2"));
    // The new screenshot travels alone: next to a function response Gemini would ignore it.
    assert_eq!(resp_parts.len(), 2);
    assert_eq!(bodies[2]["contents"][3]["parts"][0]["inlineData"]["mimeType"], json!("image/png"));
}

#[tokio::test]
async fn gemini_emits_first_tool_call_while_stream_open_and_utf8_splits() {
    let first_sse = "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"functionCall\":{\"name\":\"click\",\"args\":{\"x\":100,\"y\":200,\"label\":\"naïve 🌟\"}}}]}}]}\r\n\r\n";
    let second_sse = "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"done\"}]},\"finishReason\":\"STOP\"}]}\r\n\r\n";

    let (base_url, release_tx, _closed_rx) =
        spawn_chunked_sse_server(first_sse.as_bytes().to_vec(), second_sse.as_bytes().to_vec(), 3).await;
    let provider = make_provider(ApiStyle::Gemini, base_url);
    let model = vision(&provider, &make_model("gemini-3.5-flash-lite"), Some("k".into()), ModelSpeed::Default).unwrap();

    let mut s = model.stream(simple_request(), CancellationToken::new()).await.unwrap();
    let ev = first_visible(&mut s).await;
    assert!(matches!(
        ev,
        ModelEvent::ToolCall(ToolCall { ref name, ref arguments, .. })
            if name == "click" && arguments["label"] == "naïve 🌟"
    ));

    let _ = release_tx.send(());
    let mut saw_done = false;
    while let Some(ev) = s.next().await {
        if matches!(ev.unwrap(), ModelEvent::Done) {
            saw_done = true;
        }
    }
    assert!(saw_done);
}

#[tokio::test]
async fn openai_chat_and_gemini_cancellation_closes_connection_and_error_mapping() {
    // OpenAI Chat cancellation closes TCP stream while server waits.
    let chat_first = "data: {\"choices\":[{\"delta\":{\"content\":\"wait\"}}]}\n\n";
    let (chat_url, _rel1, closed1) =
        spawn_chunked_sse_server(chat_first.as_bytes().to_vec(), b"data: [DONE]\n\n".to_vec(), 4).await;
    let p_chat = make_provider(ApiStyle::OpenaiChat, chat_url);
    let m_chat = vision(&p_chat, &make_model("gpt-6-luna"), Some("k".into()), ModelSpeed::Default).unwrap();
    let c1 = CancellationToken::new();
    let mut s1 = m_chat.stream(simple_request(), c1.clone()).await.unwrap();
    assert_eq!(s1.next().await.unwrap().unwrap(), ModelEvent::TextDelta("wait".into()));
    c1.cancel();
    assert!(matches!(s1.next().await.unwrap(), Err(ModelError::Cancelled)));
    drop(s1);
    tokio::time::timeout(Duration::from_secs(2), closed1).await.unwrap().unwrap();

    // Gemini cancellation closes TCP stream while server waits.
    let gem_first = "data: {\"candidates\":[{\"content\":{\"role\":\"model\",\"parts\":[{\"text\":\"hold\"}]}}]}\n\n";
    let (gem_url, _rel2, closed2) = spawn_chunked_sse_server(gem_first.as_bytes().to_vec(), Vec::new(), 4).await;
    let p_gem = make_provider(ApiStyle::Gemini, gem_url);
    let m_gem = vision(&p_gem, &make_model("gemini-3.5-flash-lite"), Some("k".into()), ModelSpeed::Default).unwrap();
    let c2 = CancellationToken::new();
    let mut s2 = m_gem.stream(simple_request(), c2.clone()).await.unwrap();
    assert_eq!(s2.next().await.unwrap().unwrap(), ModelEvent::TextDelta("hold".into()));
    c2.cancel();
    assert!(matches!(s2.next().await.unwrap(), Err(ModelError::Cancelled)));
    drop(s2);
    tokio::time::timeout(Duration::from_secs(2), closed2).await.unwrap().unwrap();

    // Gemini and Anthropic error mapping (403, 404, 429 Retry-After, empty/malformed stream).
    let server = MockServer::start().await;
    let p_g = make_provider(ApiStyle::Gemini, format!("{}/v1beta", server.uri()));
    let m_g = vision(&p_g, &make_model("gemini-bad"), Some("secret-gem".into()), ModelSpeed::Default).unwrap();
    Mock::given(method("POST"))
        .and(path("/v1beta/models/gemini-bad:streamGenerateContent"))
        .respond_with(ResponseTemplate::new(403))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    assert!(matches!(m_g.stream(simple_request(), CancellationToken::new()).await, Err(ModelError::Unauthorized)));

    Mock::given(method("POST"))
        .and(path("/v1beta/models/gemini-bad:streamGenerateContent"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "5"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    assert!(matches!(
        m_g.stream(simple_request(), CancellationToken::new()).await,
        Err(ModelError::RateLimited { retry_after: Some(d) }) if d == Duration::from_secs(5)
    ));

    Mock::given(method("POST"))
        .and(path("/v1beta/models/gemini-bad:streamGenerateContent"))
        .respond_with(ResponseTemplate::new(200).set_body_string(""))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let mut s_empty = m_g.stream(simple_request(), CancellationToken::new()).await.unwrap();
    assert!(matches!(s_empty.next().await.unwrap(), Err(ModelError::Network(_))));
}

// ============================================================================
// 5. list_models & Transcriber Tests
// ============================================================================

#[tokio::test]
async fn list_models_supports_all_four_styles_and_pagination() {
    let server = MockServer::start().await;
    let ids = async |provider: &Provider, key: &str| -> Vec<String> {
        let models = list_models(provider, Some(key.into())).await.unwrap();
        models.into_iter().map(|model| model.id).collect()
    };

    // OpenAI / OpenAI Chat
    Mock::given(method("GET"))
        .and(path("/openai/models"))
        .and(header("authorization", "Bearer k1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{ "id": "gpt-6.1-terra" }, { "id": "gpt-6-luna" }]
        })))
        .mount(&server)
        .await;
    let p_oa = make_provider(ApiStyle::Openai, format!("{}/openai", server.uri()));
    assert_eq!(ids(&p_oa, "k1").await, ["gpt-6.1-terra", "gpt-6-luna"]);

    // Anthropic with pagination
    Mock::given(method("GET"))
        .and(path("/anth/models"))
        .and(query_param("limit", "100"))
        .and(header("x-api-key", "k2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{ "id": "claude-sonnet-5-6" }],
            "has_more": true,
            "last_id": "claude-sonnet-5-6"
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/anth/models"))
        .and(query_param("after_id", "claude-sonnet-5-6"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": [{ "id": "claude-haiku-5-5" }],
            "has_more": false
        })))
        .mount(&server)
        .await;
    let p_an = make_provider(ApiStyle::Anthropic, format!("{}/anth", server.uri()));
    assert_eq!(ids(&p_an, "k2").await, ["claude-sonnet-5-6", "claude-haiku-5-5"]);

    // Gemini stripping `models/` prefix
    Mock::given(method("GET"))
        .and(path("/gem/models"))
        .and(header("x-goog-api-key", "k3"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "models": [{ "name": "models/gemini-3.5-flash-lite" }, { "name": "models/gemini-4-neon" }]
        })))
        .mount(&server)
        .await;
    let p_gm = make_provider(ApiStyle::Gemini, format!("{}/gem", server.uri()));
    assert_eq!(ids(&p_gm, "k3").await, ["gemini-3.5-flash-lite", "gemini-4-neon"]);
}

#[tokio::test]
async fn a_gemini_model_writes_down_speech() {
    let server = MockServer::start().await;
    let sent = Arc::new(Mutex::new(Value::Null));
    let (keep, answers) = (sent.clone(), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
    Mock::given(method("POST"))
        .and(path("/v1beta/models/gemini-3.5-flash-lite:generateContent"))
        .and(header("x-goog-api-key", "g-key"))
        .respond_with(move |req: &wiremock::Request| {
            *keep.try_lock().unwrap() = serde_json::from_slice(&req.body).unwrap();
            let words =
                json!([{ "thought": true, "text": "hm" }, { "text": " apri il browser\n", "thoughtSignature": "s" }]);
            let parts = [words, json!([{ "text": "-" }]), json!([])];
            let n = answers.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            ResponseTemplate::new(200).set_body_json(json!({ "candidates": [{ "content": { "parts": parts[n] } }] }))
        })
        .mount(&server)
        .await;
    let provider = make_provider(ApiStyle::Gemini, format!("{}/v1beta", server.uri()));
    let listener = transcriber(&provider, &make_model("gemini-3.5-flash-lite"), Some("g-key".into())).unwrap();
    let mut heard = Vec::new();
    for _ in 0..3 {
        heard.push(listener.transcribe(24_000, vec![0, 500, -500, 1000], CancellationToken::new()).await.unwrap());
    }
    assert_eq!(heard, ["apri il browser", "", ""], "no thoughts, and noise is nothing");
    let sound = sent.lock().await["contents"][0]["parts"][0]["inlineData"].clone();
    assert_eq!(sound["mimeType"], "audio/wav");
    assert!(sound["data"].as_str().unwrap().starts_with("UklGR"), "a WAV file");
    assert_eq!(listener.transcribe(16_000, vec![], CancellationToken::new()).await.unwrap(), "");
    let stopped = CancellationToken::new();
    stopped.cancel();
    assert!(matches!(listener.transcribe(16_000, vec![1], stopped).await, Err(ModelError::Cancelled)));
}

#[tokio::test]
async fn transcriber_uploads_wav_multipart_and_supports_cancel() {
    let server = MockServer::start().await;
    let captured_body = Arc::new(Mutex::new(Vec::<u8>::new()));
    let cap_c = captured_body.clone();

    Mock::given(method("POST"))
        .and(path("/v1/audio/transcriptions"))
        .and(header("authorization", "Bearer tr-key"))
        .respond_with(move |req: &wiremock::Request| {
            *cap_c.try_lock().unwrap() = req.body.clone();
            ResponseTemplate::new(200).set_body_json(json!({ "text": "open settings" }))
        })
        .mount(&server)
        .await;

    let provider = make_provider(ApiStyle::Openai, format!("{}/v1", server.uri()));
    let tr = transcriber(&provider, &make_model("whisper-1"), Some("tr-key".into())).unwrap();

    let text = tr.transcribe(16_000, vec![0, 500, -500, 1000], CancellationToken::new()).await.unwrap();
    assert_eq!(text, "open settings");

    let raw = captured_body.lock().await;
    let as_str = String::from_utf8_lossy(&raw);
    assert!(as_str.contains("whisper-1"));
    assert!(as_str.contains("audio.wav"));
    assert!(raw.windows(4).any(|w| w == b"RIFF"));
    assert!(raw.windows(4).any(|w| w == b"WAVE"));

    // Cancelled token returns Cancelled immediately.
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(matches!(tr.transcribe(16_000, vec![1, 2, 3], cancelled).await, Err(ModelError::Cancelled)));
}

/// What a ChatGPT plan takes differs from the plain API: no limit for the answer, no tier, and tools
/// only in a namespace.
#[tokio::test]
async fn a_chatgpt_plan_is_asked_in_its_own_way() {
    let server = MockServer::start().await;
    let sent = Arc::new(Mutex::new(Value::Null));
    let keep = sent.clone();
    let events = [
        json!({"type": "response.output_item.added", "output_index": 0,
            "item": {"type": "function_call", "id": "fc_1", "call_id": "c1", "name": "click", "namespace": "computer"}}),
        json!({"type": "response.function_call_arguments.done", "output_index": 0, "arguments": "{\"x\":1,\"y\":2}"}),
        json!({"type": "response.completed", "response": {"status": "completed", "output": []}}),
    ];
    let body: String = events.iter().map(|event| format!("data: {event}\n\n")).collect();
    Mock::given(method("POST"))
        .and(path("/v1/responses"))
        .and(header("authorization", "Bearer access"))
        .respond_with(move |req: &wiremock::Request| {
            *keep.try_lock().unwrap() = serde_json::from_slice(&req.body).unwrap();
            ResponseTemplate::new(200).set_body_raw(body.clone(), "text/event-stream")
        })
        .up_to_n_times(1)
        .mount(&server)
        .await;
    let plan = Provider {
        account: Some(freesky_api::config::Account::Chatgpt),
        ..make_provider(ApiStyle::Openai, format!("{}/v1", server.uri()))
    };
    let model = vision(&plan, &make_model("gpt-6.2-sol"), Some("access".into()), ModelSpeed::Fastest).unwrap();
    let mut request = simple_request();
    let call = ToolCall { id: "c0".into(), name: "click".into(), arguments: json!({"x": 5, "y": 5}) };
    request.turns.push(Turn::Assistant { text: String::new(), calls: vec![call.clone()], provider_state: None });
    let result = ToolResult { call_id: "c0".into(), name: "click".into(), text: "Done.".into(), is_error: false };
    request.turns.push(Turn::ToolResults { results: vec![result], then: vec![] });
    let mut stream = model.stream(request.clone(), CancellationToken::new()).await.unwrap();
    match first_visible(&mut stream).await {
        ModelEvent::ToolCall(call) => assert_eq!((call.name.as_str(), call.id.as_str()), ("click", "c1")),
        other => panic!("{other:?}"),
    }
    let sent = sent.lock().await.clone();
    assert_eq!((&sent["store"], &sent["stream"]), (&json!(false), &json!(true)));
    for left_out in ["max_output_tokens", "service_tier", "temperature"] {
        assert!(sent.get(left_out).is_none(), "{left_out}");
    }
    assert_eq!(
        (&sent["tools"][0]["type"], &sent["tools"][0]["tools"][0]["name"]),
        (&json!("namespace"), &json!("click"))
    );
    let calls: Vec<_> =
        sent["input"].as_array().unwrap().iter().filter(|item| item["type"] == "function_call").collect();
    assert_eq!(calls[0]["namespace"], sent["tools"][0]["name"]);

    let used_up = json!({"error": {"code": "subscription_sharing_usage_limit_exceeded", "message": "Limit."}});
    Mock::given(method("POST")).respond_with(ResponseTemplate::new(429).set_body_json(used_up)).mount(&server).await;
    let error = model.stream(request, CancellationToken::new()).await.err().unwrap();
    assert!(!error.is_transient() && error.to_string().contains("chatgpt.com/settings/usage"), "{error}");
    assert!(live(&plan, &make_model("gpt-realtime-2.1"), Some("access".into())).is_err());
    assert!(transcriber(&plan, &make_model("whisper-1"), Some("access".into())).is_err());
}
