//! Live provider integration tests.
//!
//! All tests here are `#[ignore]`d and require:
//!   FREESKY_TEST_BASE (defaults to http://127.0.0.1:8080)
//!   FREESKY_TEST_KEY  (API / proxy client key)
//!
//! Never prints keys, images, audio or conversation text.

use std::{
    path::PathBuf,
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

use freesky_api::{
    config::{ApiStyle, ModelRef, ModelSpeed, Provider},
    frame::EncodedImage,
    model::{
        LiveEvent, LiveInput, LiveSetup, ModelError, ModelEvent, ModelRequest, Part, Purpose, ToolCall, ToolResult,
        ToolSpec, Turn,
    },
};
use freesky_providers::{list_models, live, vision};
use futures_util::StreamExt;
use serde_json::json;
use tokio_util::sync::CancellationToken;

fn test_base() -> String {
    std::env::var("FREESKY_TEST_BASE")
        .unwrap_or_else(|_| "http://127.0.0.1:8080".into())
        .trim_end_matches('/')
        .to_string()
}

fn test_key() -> String {
    std::env::var("FREESKY_TEST_KEY").expect("FREESKY_TEST_KEY must be set to run ignored live tests")
}

/// Generates a valid uncompressed RGB PNG (320x240) with a bright red (or green when done) square.
fn make_target_png(completed_green: bool) -> EncodedImage {
    let (w, h): (u32, u32) = (320, 240);
    let (rx0, rx1) = (120, 200);
    let (ry0, ry1) = (80, 160);
    let square_rgb = if completed_green { [30, 190, 50] } else { [230, 30, 30] };

    let mut raw = Vec::with_capacity((h * (1 + w * 3)) as usize);
    for y in 0..h {
        raw.push(0); // filter type None
        for x in 0..w {
            if x >= rx0 && x < rx1 && y >= ry0 && y < ry1 {
                raw.extend_from_slice(&square_rgb);
            } else {
                raw.extend_from_slice(&[245, 245, 245]); // light background
            }
        }
    }

    // Wrap raw scanlines in valid zlib (CMF=0x78, FLG=0x01) using uncompressed DEFLATE stored blocks.
    let mut zlib = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, chunk) in chunks.iter().enumerate() {
        let is_final = u8::from(i + 1 == chunks.len());
        zlib.push(is_final);
        let len = chunk.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(chunk);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zlib);
    write_png_chunk(&mut png, b"IEND", &[]);

    EncodedImage { mime: "image/png", width: w, height: h, data: Arc::from(png) }
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn write_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn click_tool() -> ToolSpec {
    ToolSpec {
        name: "click".into(),
        description: "Click the center of a target at integer coordinates (x, y).".into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "x": { "type": "integer", "description": "Horizontal coordinate" },
                "y": { "type": "integer", "description": "Vertical coordinate" }
            },
            "required": ["x", "y"]
        }),
    }
}

async fn run_two_turn_vision(style: ApiStyle, path_suffix: &str, model_name: &str, speed: ModelSpeed) {
    let provider = Provider {
        id: "live".into(),
        style,
        base_url: format!("{}{}", test_base(), path_suffix),
        key_env: None,
        keyless: false,
        account: None,
    };
    let model_ref = ModelRef { provider: "live".into(), model: model_name.into(), coordinates: None };
    let adapter = vision(&provider, &model_ref, Some(test_key()), speed).expect("vision construction failed");

    let req1 = ModelRequest {
        system: "You are a desktop agent. Call click when the square is red. Once the square turns green, reply briefly in text without calling any tool.".into(),
        tools: vec![click_tool()],
        turns: vec![Turn::User(vec![
            Part::Text("Click the center of the red square in this image using the click tool.".into()),
            Part::Image(make_target_png(false)),
        ])],
        steady: [0, 0],
        max_output_tokens: 512,
    };

    let t0 = Instant::now();
    let mut stream1 = adapter.stream(req1.clone(), CancellationToken::new()).await.expect("turn 1 stream failed");
    let mut first_tool_ms = None;
    let mut calls: Vec<ToolCall> = Vec::new();
    let mut assistant_text = String::new();
    let mut provider_state = None;
    let mut done1 = false;

    while let Some(ev) = stream1.next().await {
        match ev.expect("turn 1 event error") {
            ModelEvent::TextDelta(t) => assistant_text.push_str(&t),
            ModelEvent::ToolCall(c) => {
                if first_tool_ms.is_none() {
                    first_tool_ms = Some(t0.elapsed().as_millis());
                }
                calls.push(c);
            }
            ModelEvent::ProviderState(st) => provider_state = Some(st),
            ModelEvent::Usage(_) => {}
            ModelEvent::Done => done1 = true,
        }
    }

    assert!(done1, "{model_name} ({style:?}) turn 1 did not emit Done");
    assert!(!calls.is_empty(), "{model_name} ({style:?}) turn 1 did not emit a ToolCall");
    assert_eq!(calls[0].name, "click");
    assert!(calls[0].arguments.get("x").is_some() && calls[0].arguments.get("y").is_some());

    eprintln!(
        "[live-metric] style={style:?} model={model_name} speed={speed:?} first_tool_call_ms={} has_provider_state={}",
        first_tool_ms.unwrap(),
        provider_state.is_some()
    );

    // Turn 2: feed back tool result + updated green-square image and expect a clean final reply.
    let results: Vec<ToolResult> = calls
        .iter()
        .map(|c| ToolResult {
            call_id: c.id.clone(),
            name: c.name.clone(),
            text: "Clicked successfully; the square is now green and the task is complete.".into(),
            is_error: false,
        })
        .collect();

    let mut req2 = req1;
    req2.turns.push(Turn::Assistant { text: assistant_text, calls, provider_state });
    req2.turns.push(Turn::ToolResults {
        results,
        then: vec![
            Part::Image(make_target_png(true)),
            Part::Text(
                "The square is now green. Do not call any tool; confirm with one word that the task is complete."
                    .into(),
            ),
        ],
    });

    let mut stream2 = adapter.stream(req2, CancellationToken::new()).await.expect("turn 2 stream failed");
    let mut reply_len = 0usize;
    let mut calls2 = 0usize;
    let mut usage2 = None;
    let mut has_state2 = false;
    let mut done2 = false;
    while let Some(ev) = stream2.next().await {
        match ev.expect("turn 2 event error") {
            ModelEvent::TextDelta(t) => reply_len += t.len(),
            ModelEvent::ToolCall(_) => calls2 += 1,
            ModelEvent::Usage(u) => usage2 = Some(u),
            ModelEvent::ProviderState(_) => has_state2 = true,
            ModelEvent::Done => done2 = true,
        }
    }
    eprintln!(
        "[live-metric] turn2 style={style:?} model={model_name} reply_len={reply_len} calls2={calls2} has_state2={has_state2} usage2={usage2:?}"
    );
    assert!(done2, "{model_name} ({style:?}) turn 2 did not emit Done");
    assert!(reply_len > 0, "{model_name} ({style:?}) turn 2 produced empty response");
}

#[tokio::test]
#[ignore = "live provider test"]
async fn live_vision_anthropic_haiku_two_turn() {
    run_two_turn_vision(ApiStyle::Anthropic, "/v1", "claude-haiku-5-5", ModelSpeed::Default).await;
}

#[tokio::test]
#[ignore = "live provider test"]
async fn live_vision_anthropic_sonnet_two_turn() {
    run_two_turn_vision(ApiStyle::Anthropic, "/v1", "claude-sonnet-5-6", ModelSpeed::Default).await;
}

#[tokio::test]
#[ignore = "live provider test"]
async fn live_vision_openai_terra_two_turn() {
    run_two_turn_vision(ApiStyle::Openai, "/v1", "gpt-6.1-terra", ModelSpeed::Fastest).await;
}

#[tokio::test]
#[ignore = "live provider test"]
async fn live_vision_openai_luna_two_turn() {
    run_two_turn_vision(ApiStyle::Openai, "/v1", "gpt-6-luna", ModelSpeed::Default).await;
}

#[tokio::test]
#[ignore = "live provider test"]
async fn live_vision_openai_chat_two_turn() {
    run_two_turn_vision(ApiStyle::OpenaiChat, "/v1", "gpt-6-luna", ModelSpeed::Default).await;
}

#[tokio::test]
#[ignore = "live provider test"]
async fn live_vision_gemini_two_turn() {
    run_two_turn_vision(ApiStyle::Gemini, "/v1beta", "gemini-3.5-flash-lite", ModelSpeed::Default).await;
}

#[tokio::test]
#[ignore = "live provider test"]
async fn live_list_models_openai() {
    let provider = Provider {
        id: "live".into(),
        style: ApiStyle::Openai,
        base_url: format!("{}/v1", test_base()),
        key_env: None,
        keyless: false,
        account: None,
    };
    let models = list_models(&provider, Some(test_key())).await.expect("list_models failed");
    assert!(!models.is_empty(), "expected at least one model from proxy");
    eprintln!("[live-metric] list_models count={}", models.len());
}

#[tokio::test]
#[ignore = "live provider test"]
async fn live_realtime_text_to_tool_call() {
    let provider = Provider {
        id: "live".into(),
        style: ApiStyle::Openai,
        base_url: format!("{}/v1", test_base()),
        key_env: None,
        keyless: false,
        account: None,
    };
    let model_ref = ModelRef { provider: "live".into(), model: "gpt-realtime-2.1".into(), coordinates: None };
    let adapter = live(&provider, &model_ref, Some(test_key())).expect("live construction failed");

    let setup = LiveSetup {
        instructions: "You coordinate a desktop agent. Whenever the user asks to perform an action, immediately call the instruct tool.".into(),
        tools: vec![ToolSpec {
            name: "instruct".into(),
            description: "Send a short task instruction to the desktop agent.".into(),
            parameters: json!({
                "type": "object",
                "properties": { "task": { "type": "string" } },
                "required": ["task"]
            }),
        }],
        voice: None,
        speak: false,
    };

    let cancel = CancellationToken::new();
    let mut session = adapter.connect(setup, cancel).await.expect("realtime connect failed");

    let t0 = Instant::now();
    session
        .input
        .send(LiveInput::Text("Please call the instruct tool right now with task 'open calculator'.".into()))
        .await
        .unwrap();

    let mut got_call = None;
    let mut got_turn_done = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while tokio::time::Instant::now() < deadline {
        let ev = tokio::time::timeout_at(deadline, session.events.recv()).await.expect("realtime timed out");
        let ev = ev.expect("events closed early").expect("realtime error");
        match ev {
            LiveEvent::ToolCall(c) => {
                eprintln!(
                    "[live-metric] style=OpenaiLive model=gpt-realtime-2.1 first_tool_call_ms={}",
                    t0.elapsed().as_millis()
                );
                got_call = Some(c);
            }
            LiveEvent::TurnDone => {
                got_turn_done = true;
                if got_call.is_some() {
                    break;
                }
            }
            _ => {}
        }
    }

    let call = got_call.expect("gpt-realtime-2.1 did not emit a tool call");
    assert_eq!(call.name, "instruct");
    assert!(got_turn_done);

    // Send silent tool result (must not crash or trigger unexpected error).
    session
        .input
        .send(LiveInput::ToolResult {
            result: ToolResult { call_id: call.id, name: call.name, text: "started".into(), is_error: false },
            speak: false,
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    drop(session.input);
}

fn load_or_synth_pcm24k(env_var: &str, phrase: &str) -> Vec<i16> {
    let wav = if let Ok(path) = std::env::var(env_var) {
        std::fs::read(path).expect("failed to read wav from env path")
    } else {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let script = root.join("scripts/dev.sh");
        let out = Command::new(script)
            .args(["espeak-ng", "--stdout", phrase])
            .output()
            .expect("failed to run scripts/dev.sh espeak-ng");
        assert!(out.status.success(), "espeak-ng failed");
        out.stdout
    };
    let (rate, samples) = parse_mono_pcm16_wav(&wav);
    resample_linear(&samples, rate, 24_000)
}

fn parse_mono_pcm16_wav(wav: &[u8]) -> (u32, Vec<i16>) {
    assert!(wav.len() >= 44 && &wav[0..4] == b"RIFF" && &wav[8..12] == b"WAVE", "invalid WAV header");
    let mut pos = 12usize;
    let mut rate = 22_050u32;
    let mut pcm = Vec::new();
    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let size = u32::from_le_bytes(wav[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let data_start = pos + 8;
        let data_end = data_start.saturating_add(size).min(wav.len());
        if id == b"fmt " && data_end - data_start >= 16 {
            rate = u32::from_le_bytes(wav[data_start + 4..data_start + 8].try_into().unwrap());
        } else if id == b"data" {
            let (pairs, _) = wav[data_start..data_end].as_chunks::<2>();
            pcm.extend(pairs.iter().map(|&p| i16::from_le_bytes(p)));
        }
        pos = data_end + (size & 1);
    }
    (rate, pcm)
}

fn resample_linear(input: &[i16], from_rate: u32, to_rate: u32) -> Vec<i16> {
    if from_rate == to_rate || input.is_empty() {
        return input.to_vec();
    }
    let out_len = ((input.len() as u64) * u64::from(to_rate) / u64::from(from_rate)) as usize;
    let ratio = f64::from(from_rate) / f64::from(to_rate);
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src_pos = (i as f64) * ratio;
        let idx = src_pos as usize;
        let frac = src_pos - (idx as f64);
        let s0 = f64::from(input[idx.min(input.len() - 1)]);
        let s1 = f64::from(input[(idx + 1).min(input.len() - 1)]);
        let val = (s0 + (s1 - s0) * frac).round().clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
        out.push(val);
    }
    out
}

#[tokio::test]
#[ignore = "live provider test"]
async fn live_realtime_audio_in_and_talk_over_reply() {
    let speech_pcm = load_or_synth_pcm24k("FREESKY_TEST_WAV", "Hello, please say the word blue.");
    let barge_pcm = load_or_synth_pcm24k("FREESKY_TEST_INTERRUPT_WAV", "Stop now, say green instead.");

    let provider = Provider {
        id: "live".into(),
        style: ApiStyle::Openai,
        base_url: format!("{}/v1", test_base()),
        key_env: None,
        keyless: false,
        account: None,
    };
    let model_ref = ModelRef { provider: "live".into(), model: "gpt-realtime-2.1".into(), coordinates: None };
    let adapter = live(&provider, &model_ref, Some(test_key())).expect("live construction failed");

    let setup = LiveSetup {
        instructions: "You are a helpful voice assistant. Answer briefly.".into(),
        tools: vec![],
        voice: Some("marin".into()),
        speak: true,
    };

    let mut session = adapter.connect(setup, CancellationToken::new()).await.expect("realtime connect failed");

    // 1. Stream synthesized speech at ~100ms chunks plus trailing silence so semantic_vad ends the turn.
    let chunk_size = 2400; // 100ms at 24 kHz
    for chunk in speech_pcm.chunks(chunk_size) {
        session.input.send(LiveInput::Audio(chunk.to_vec())).await.unwrap();
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let silence = vec![0i16; chunk_size];
    for _ in 0..15 {
        session.input.send(LiveInput::Audio(silence.clone())).await.unwrap();
        tokio::time::sleep(Duration::from_millis(25)).await;
    }

    let mut saw_user_transcript = false;
    let mut saw_agent_transcript = false;
    let mut audio_out_samples = 0usize;
    let mut saw_turn_done = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout_at(deadline, session.events.recv()).await {
            Ok(Some(Ok(ev))) => match ev {
                LiveEvent::UserTranscript { text, .. } if !text.trim().is_empty() => saw_user_transcript = true,
                LiveEvent::AgentTranscript { text, .. } if !text.trim().is_empty() => saw_agent_transcript = true,
                LiveEvent::Audio(samples) => audio_out_samples += samples.len(),
                LiveEvent::TurnDone => {
                    saw_turn_done = true;
                    if audio_out_samples > 0 && (saw_user_transcript || saw_agent_transcript) {
                        break;
                    }
                }
                _ => {}
            },
            Ok(Some(Err(e))) => panic!("realtime audio error: {e}"),
            _ => break,
        }
    }

    eprintln!(
        "[live-metric] realtime_audio saw_user_transcript={saw_user_transcript} saw_agent_transcript={saw_agent_transcript} audio_out_samples={audio_out_samples} turn_done={saw_turn_done}"
    );
    assert!(audio_out_samples > 0, "expected audio output from gpt-realtime-2.1");
    assert!(saw_user_transcript || saw_agent_transcript, "expected transcript output from gpt-realtime-2.1");
    assert!(saw_turn_done, "expected TurnDone after audio reply");

    // 2. Talk over a reply: trigger a longer reply, interrupt once audio starts, and stream barge-in speech.
    session.input.send(LiveInput::Text("Slowly count from one to twenty five out loud.".into())).await.unwrap();

    let mut interrupted = false;
    let mut post_interrupt_turn_done = false;
    let mut post_interrupt_audio = 0usize;
    let deadline2 = tokio::time::Instant::now() + Duration::from_secs(25);
    while tokio::time::Instant::now() < deadline2 {
        match tokio::time::timeout_at(deadline2, session.events.recv()).await {
            Ok(Some(Ok(ev))) => match ev {
                LiveEvent::Audio(samples) => {
                    if !interrupted {
                        interrupted = true;
                        session.input.send(LiveInput::Interrupted { heard_ms: 200 }).await.unwrap();
                        for chunk in barge_pcm.chunks(chunk_size) {
                            session.input.send(LiveInput::Audio(chunk.to_vec())).await.unwrap();
                            tokio::time::sleep(Duration::from_millis(20)).await;
                        }
                        for _ in 0..15 {
                            session.input.send(LiveInput::Audio(silence.clone())).await.unwrap();
                            tokio::time::sleep(Duration::from_millis(20)).await;
                        }
                    } else {
                        post_interrupt_audio += samples.len();
                    }
                }
                LiveEvent::TurnDone if interrupted && post_interrupt_audio > 0 => {
                    post_interrupt_turn_done = true;
                    break;
                }
                _ => {}
            },
            Ok(Some(Err(e))) => panic!("realtime barge-in error: {e}"),
            _ => break,
        }
    }

    eprintln!(
        "[live-metric] realtime_barge_in interrupted={interrupted} post_interrupt_audio={post_interrupt_audio} post_interrupt_turn_done={post_interrupt_turn_done}"
    );
    assert!(interrupted, "never received initial audio to interrupt");
    assert!(post_interrupt_audio > 0, "expected follow-up audio after barge-in");
    assert!(post_interrupt_turn_done, "expected TurnDone after barge-in reply");

    drop(session.input);
}

/// Whoever adds a word while the model is already answering must not lose the task: the
/// answer is cut short, and with it the call that was still being written.
#[tokio::test]
#[ignore = "live provider test"]
async fn live_realtime_a_word_too_late_does_not_lose_the_task() {
    let order = load_or_synth_pcm24k("FREESKY_TEST_WAV", "Open the calculator.");
    let more = load_or_synth_pcm24k("FREESKY_TEST_INTERRUPT_WAV", "Please, and thank you.");
    let provider = Provider {
        id: "live".into(),
        style: ApiStyle::Openai,
        base_url: format!("{}/v1", test_base()),
        key_env: None,
        keyless: false,
        account: None,
    };
    let model_ref = ModelRef { provider: "live".into(), model: "gpt-realtime-2.1".into(), coordinates: None };
    let adapter = live(&provider, &model_ref, Some(test_key())).expect("live construction failed");
    // How long after the end of the first sentence the second one begins.
    let attempts = [700, 800, 900, 950, 1000, 1025, 1050, 1075, 1100, 1150].map(|pause| {
        let setup = LiveSetup {
            instructions: "You are the voice of an agent that operates the user's computer. For anything on the computer, \
                call start_task at once and say only a few words."
                .into(),
            tools: vec![ToolSpec {
                name: "start_task".into(),
                description: "Let the agent do something on the computer.".into(),
                parameters: json!({
                    "type": "object",
                    "properties": { "instruction": { "type": "string", "description": "Everything the agent needs to know" } },
                    "required": ["instruction"]
                }),
            }],
            voice: None,
            speak: true,
        };
        let (adapter, order, more) = (&adapter, &order, &more);
        async move {
            let mut session = adapter.connect(setup, CancellationToken::new()).await.expect("no connection");
            let silence = vec![0i16; 24 * pause];
            let sound: Vec<i16> = order.iter().chain(&silence).chain(more).copied().collect();
            let input = session.input.clone();
            let microphone = tokio::spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_millis(40));
                for chunk in sound.chunks(960).map(<[i16]>::to_vec).chain(std::iter::repeat_with(|| vec![0; 960])) {
                    tick.tick().await;
                    if input.send(LiveInput::Audio(chunk)).await.is_err() {
                        return;
                    }
                }
            });
            let (begun, mut seen, mut calls) = (Instant::now(), vec![], 0);
            let deadline = tokio::time::Instant::now() + Duration::from_secs(16);
            while let Ok(Some(event)) = tokio::time::timeout_at(deadline, session.events.recv()).await {
                let what = match event {
                    Ok(LiveEvent::Audio(_) | LiveEvent::Usage(_)) | Ok(LiveEvent::AgentTranscript { done: false, .. }) => continue,
                    Ok(LiveEvent::SpeechStarted) => {
                        session.input.send(LiveInput::Interrupted { heard_ms: 100 }).await.unwrap();
                        "speech".to_string()
                    }
                    Ok(LiveEvent::ToolCall(call)) => {
                        calls += 1;
                        let result = ToolResult { call_id: call.id, name: call.name, text: "started".into(), is_error: false };
                        session.input.send(LiveInput::ToolResult { result, speak: false }).await.unwrap();
                        format!("CALL {}", call.arguments)
                    }
                    Ok(other) => format!("{other:?}"),
                    Err(error) => format!("ERROR {error}"),
                };
                seen.push(format!("{:.1} {what}", begun.elapsed().as_secs_f32()));
            }
            microphone.abort();
            (pause, calls, seen)
        }
    });
    let results = futures_util::future::join_all(attempts).await;
    for (pause, calls, seen) in &results {
        eprintln!("[live-metric] pause={pause} calls={calls}\n    {}", seen.join("\n    "));
    }
    for (pause, calls, seen) in &results {
        assert!(*calls >= 1, "the task was lost after a pause of {pause} ms");
        assert!(!seen.iter().any(|line| line.contains("ERROR")), "pause {pause}");
    }
}

/// The user corrects the agent after its first call: the rest of the reply is dropped
/// and the conversation goes on. Providers that sign their reasoning are strict here.
#[tokio::test]
#[ignore = "calls real providers"]
async fn live_correction_in_the_middle_of_a_reply() {
    let base = std::env::var("FREESKY_TEST_BASE").unwrap();
    let tool = ToolSpec {
        name: "click".into(),
        description: "Click a named control".into(),
        parameters: json!({"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]}),
    };
    let correct = async |style: ApiStyle, version: &str, name: &str| {
        let provider = Provider {
            id: "live".into(),
            style,
            base_url: format!("{base}/{version}"),
            key_env: None,
            keyless: false,
            account: None,
        };
        let model_ref = ModelRef { provider: "live".into(), model: name.into(), coordinates: None };
        let key = std::env::var("FREESKY_TEST_KEY").ok();
        let model = vision(&provider, &model_ref, key, ModelSpeed::Default).unwrap();
        let ask = "Click File, then Edit, then View, then Help. Make all four calls in this one reply.";
        let mut request = ModelRequest {
            system: "You operate a desktop through tools.".into(),
            tools: vec![tool.clone()],
            turns: vec![Turn::User(vec![Part::Text(ask.into())])],
            steady: [0, 0],
            max_output_tokens: 2000,
        };
        let cancel = CancellationToken::new();
        let mut reply = model.stream(request.clone(), cancel.clone()).await.unwrap();
        let mut provider_state = None;
        let call = loop {
            match reply.next().await.expect("the reply ended without a call").unwrap() {
                ModelEvent::ProviderState(state) => provider_state = Some(state),
                ModelEvent::ToolCall(call) => break call,
                _ => {}
            }
        };
        cancel.cancel();
        drop(reply);

        let done =
            ToolResult { call_id: call.id.clone(), name: call.name.clone(), text: "done".into(), is_error: false };
        request.turns.push(Turn::Assistant { text: String::new(), calls: vec![call], provider_state });
        let correction = "Correction: forget the others, click only Window now.";
        request.turns.push(Turn::ToolResults { results: vec![done], then: vec![Part::Text(correction.into())] });
        let mut reply = model.stream(request, CancellationToken::new()).await.unwrap();
        let mut clicked = vec![];
        while let Some(event) = reply.next().await {
            if let ModelEvent::ToolCall(call) = event.unwrap_or_else(|error| panic!("{name}: {error}")) {
                clicked.push(call.arguments["name"].as_str().unwrap_or_default().to_owned());
            }
        }
        assert_eq!(clicked, ["Window"], "{name}");
    };
    tokio::join!(
        correct(ApiStyle::Anthropic, "v1", "claude-haiku-5-5"),
        correct(ApiStyle::Anthropic, "v1", "claude-sonnet-5-6"),
        correct(ApiStyle::Gemini, "v1beta", "gemini-3.5-flash-lite"),
        correct(ApiStyle::Openai, "v1", "gpt-6.1-terra"),
    );
}

/// Costs nothing: it only asks what there is.
#[tokio::test]
#[ignore = "needs FREESKY_TEST_BASE and FREESKY_TEST_KEY"]
async fn a_real_server_is_recognised_by_its_address() {
    let (address, key) = (std::env::var("FREESKY_TEST_BASE").unwrap(), std::env::var("FREESKY_TEST_KEY").unwrap());
    let found = freesky_providers::find_server(address.trim_start_matches("https://"), Some(&key)).await.unwrap();
    println!("{} speaks {:?} at {}", found.id, found.style, found.base_url);
    let models = freesky_providers::list_models(&found, Some(key.clone())).await.unwrap();
    for model in &models {
        println!(
            "{:<30} {:<32} {:<8} {:?} {:?}",
            model.id, model.name, model.family, model.purposes, model.recommended
        );
    }
    for purpose in [Purpose::Tasks, Purpose::Listening, Purpose::Voice] {
        println!("{purpose:?}: {:?}", freesky_providers::best_for(&models, purpose).map(|model| &model.id));
    }
    let wrong = freesky_providers::find_server(&address, Some("wrong")).await.unwrap_err();
    assert!(matches!(wrong, ModelError::Unauthorized), "{wrong}");
}
