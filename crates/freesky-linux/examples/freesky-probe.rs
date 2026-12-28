//! Shows what FreeSky can do on this desktop, and tries it out. For tests and bug reports.
//!
//!   freesky-probe                    what this desktop allows
//!   freesky-probe do COMMAND...      run commands, one per argument
//!   freesky-probe serve              run commands from standard input, one per line
//!   freesky-probe --own ...          the same on a desktop of the agent's own, which it starts
//!
//! Every command answers with one line of JSON. Pixels are only ever written to a file
//! that was asked for with `frame`.

const COMMANDS: &str = "\
  info | displays | active | focused | elements [N] | at X Y | situation X Y
  capture [FPS [EXCLUDED_APP...]] | pause | stop | rate SECONDS | frame FILE.ppm [DISPLAY]
  move X Y | click X Y [left|right|middle [COUNT]] | drag X Y X Y | scroll X Y DX DY
  down X Y | up X Y | press KEY... | hold KEY | let KEY | type TEXT | release
  watch | activity | open NAME | wait MS | environment | switch own|user
  tone MS [RATE] | silence | listen SECONDS [RATE] | keyring | shortcuts OPEN STOP MUTE | pressed";

#[cfg(target_os = "linux")]
#[tokio::main]
async fn main() -> std::process::ExitCode {
    linux::main().await
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("freesky-probe is for Linux.\n{COMMANDS}");
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        collections::HashMap,
        io::Write,
        process::ExitCode,
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };

    use freesky_api::{
        Frame, MouseButton, PixelFormat, Point,
        platform::{CaptureOptions, Desktop, HumanActivity, InputEvent, Permission, Platform, PlatformError},
    };
    use freesky_api::{audio::AudioIo, platform::SecretStore};
    use freesky_linux::{Keyring, LinuxAudio, LinuxDesktops, Shortcuts};
    use serde_json::{Value, json};
    use tokio::{
        io::{AsyncBufReadExt, BufReader},
        sync::broadcast,
        time::sleep,
    };

    const APP_ID: &str = "org.freesky.Probe";

    type Answer = Result<Value, String>;

    pub async fn main() -> ExitCode {
        let mut args: Vec<String> = std::env::args().skip(1).collect();
        let own = args.first().is_some_and(|arg| arg == "--own");
        if own {
            args.remove(0);
        }
        let mode = args.first().map_or("info", String::as_str);
        if !matches!(mode, "info" | "do" | "serve") {
            eprintln!("freesky-probe [--own] [do COMMAND... | serve]\nCommands:\n{}", super::COMMANDS);
            return ExitCode::from(64);
        }
        let connected = async {
            let desktops = LinuxDesktops::connect(APP_ID).await?;
            if own {
                desktops.switch_desktop(Desktop::Own).await?;
            }
            Ok::<_, PlatformError>(desktops)
        };
        let mut probe = match connected.await {
            Ok(platform) => Probe {
                platform,
                frames: Arc::default(),
                activity: None,
                audio: LinuxAudio::default(),
                shortcuts: None,
            },
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
        };
        let mut ok = true;
        match mode {
            "do" => {
                for line in &args[1..] {
                    ok &= probe.answer(line).await;
                }
            }
            "serve" => {
                let mut lines = BufReader::new(tokio::io::stdin()).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    probe.answer(&line).await;
                }
            }
            _ => ok = probe.answer("info").await,
        }
        probe.platform.release_all().await;
        probe.platform.stop_capture().await;
        probe.platform.close_own_desktop().await;
        if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
    }

    #[derive(Default)]
    struct Frames {
        latest: HashMap<u32, Frame>,
        count: HashMap<u32, u64>,
        ended: bool,
    }

    struct Probe {
        platform: LinuxDesktops,
        frames: Arc<Mutex<Frames>>,
        activity: Option<broadcast::Receiver<HumanActivity>>,
        audio: LinuxAudio,
        shortcuts: Option<Shortcuts>,
    }

    impl Probe {
        async fn answer(&mut self, line: &str) -> bool {
            let start = Instant::now();
            let answer = self.run(line).await;
            let ms = (start.elapsed().as_secs_f64() * 1e5).round() / 100.0;
            let ok = answer.is_ok();
            let line = match answer {
                Ok(value) => json!({"ok": true, "ms": ms, "value": value}),
                Err(error) => json!({"ok": false, "ms": ms, "error": error}),
            };
            println!("{line}");
            let _ = std::io::stdout().flush();
            ok
        }

        async fn run(&mut self, line: &str) -> Answer {
            let (command, rest) = line.split_once(' ').unwrap_or((line, ""));
            let words: Vec<&str> = rest.split_whitespace().collect();
            let number = |index: usize| -> Result<f64, String> {
                words.get(index).and_then(|word| word.parse().ok()).ok_or_else(|| format!("{command}: number expected"))
            };
            let point = |index: usize| Ok::<_, String>(Point::new(number(index)?, number(index + 1)?));
            let platform = &self.platform;
            match command {
                "info" => return self.info().await,
                "displays" => return Ok(json!(platform.displays().await.map_err(text)?)),
                "switch" => {
                    let to = if rest == "own" { Desktop::Own } else { Desktop::User };
                    platform.switch_desktop(to).await.map_err(text)?;
                }
                "environment" => {
                    let mut command = std::process::Command::new("true");
                    platform.lead(&mut command);
                    let text = |text: &std::ffi::OsStr| text.to_string_lossy().into_owned();
                    let changes = command.get_envs().map(|(name, value)| (text(name), value.map(text)));
                    return Ok(json!(changes.collect::<HashMap<_, _>>()));
                }
                "active" => return Ok(json!(platform.active_window().await)),
                "focused" => return Ok(json!(platform.focused_element().await)),
                "elements" => return Ok(json!(platform.elements(number(0).unwrap_or(50.0) as usize).await)),
                "at" => return Ok(json!(platform.element_at(point(0)?).await)),
                // What the core asks before every action, all at once.
                "situation" => {
                    let at = point(0)?;
                    let start = Instant::now();
                    let timed = async { (platform.element_at(at).await, start.elapsed()) };
                    let ((target, took), focused, _) =
                        tokio::join!(timed, platform.focused_element(), platform.active_window());
                    let took = took.as_secs_f64() * 1000.0;
                    return Ok(json!({"target": target, "target_ms": took, "focused": focused}));
                }
                "open" => platform.open_app(rest).await.map_err(text)?,
                "wait" => sleep(Duration::from_millis(number(0)? as u64)).await,
                "release" => platform.release_all().await,
                "move" => self.input(InputEvent::PointerMove { to: point(0)? }).await?,
                "click" => {
                    let button = match words.get(2) {
                        None | Some(&"left") => MouseButton::Left,
                        Some(&"right") => MouseButton::Right,
                        Some(&"middle") => MouseButton::Middle,
                        Some(other) => return Err(format!("no button called {other}")),
                    };
                    let at = point(0)?;
                    self.input(InputEvent::PointerMove { to: at }).await?;
                    for click_count in 1..=number(3).unwrap_or(1.0) as u8 {
                        for down in [true, false] {
                            self.input(InputEvent::Button { button, down, at, click_count }).await?;
                        }
                    }
                }
                "down" | "up" => {
                    let (button, down) = (MouseButton::Left, command == "down");
                    self.input(InputEvent::Button { button, down, at: point(0)?, click_count: 1 }).await?;
                }
                "drag" => {
                    let (from, to, button) = (point(0)?, point(2)?, MouseButton::Left);
                    self.input(InputEvent::PointerMove { to: from }).await?;
                    self.input(InputEvent::Button { button, down: true, at: from, click_count: 1 }).await?;
                    for step in 1..=20 {
                        let part = f64::from(step) / 20.0;
                        let to = Point::new(from.x + (to.x - from.x) * part, from.y + (to.y - from.y) * part);
                        self.input(InputEvent::PointerMove { to }).await?;
                        sleep(Duration::from_millis(10)).await;
                    }
                    self.input(InputEvent::Button { button, down: false, at: to, click_count: 1 }).await?;
                }
                "scroll" => {
                    self.input(InputEvent::PointerMove { to: point(0)? }).await?;
                    self.input(InputEvent::Scroll { dx: number(2)?, dy: number(3)? }).await?;
                }
                "hold" | "let" => self.input(InputEvent::Key { key: rest.into(), down: command == "hold" }).await?,
                "press" => {
                    for key in &words {
                        self.input(InputEvent::Key { key: (*key).into(), down: true }).await?;
                    }
                    for key in words.iter().rev() {
                        self.input(InputEvent::Key { key: (*key).into(), down: false }).await?;
                    }
                }
                "type" => {
                    // One code point at a time is stricter than whole graphemes.
                    for ch in rest.chars() {
                        self.input(InputEvent::Text { grapheme: ch.into() }).await?;
                    }
                }
                "capture" => {
                    let excluded_apps = words.iter().skip(1).map(|word| (*word).to_owned()).collect();
                    let options = CaptureOptions { max_fps: number(0).unwrap_or(30.0) as u32, excluded_apps };
                    let mut receiver = platform.start_capture(options).await.map_err(text)?;
                    let frames = Arc::new(Mutex::new(Frames::default()));
                    self.frames = frames.clone();
                    tokio::spawn(async move {
                        while let Some(frame) = receiver.recv().await {
                            let mut frames = frames.lock().unwrap();
                            *frames.count.entry(frame.display).or_default() += 1;
                            frames.latest.insert(frame.display, frame);
                        }
                        frames.lock().unwrap().ended = true;
                    });
                }
                "stop" => platform.stop_capture().await,
                "pause" => platform.pause_capture().await,
                "rate" => {
                    let before = self.frames.lock().unwrap().count.clone();
                    let start = Instant::now();
                    sleep(Duration::from_secs_f64(number(0)?)).await;
                    let frames = self.frames.lock().unwrap();
                    let rate = |(id, count): (&u32, &u64)| {
                        let fresh = count - before.get(id).unwrap_or(&0);
                        (id.to_string(), json!(fresh as f64 / start.elapsed().as_secs_f64()))
                    };
                    return Ok(json!({"fps": frames.count.iter().map(rate).collect::<serde_json::Map<_, _>>(),
                        "ended": frames.ended}));
                }
                "frame" => return self.frame(&words).await,
                "watch" => self.activity = Some(platform.human_activity()),
                "activity" => {
                    let mut seen = Vec::new();
                    while let Some(Ok(activity)) = self.activity.as_mut().map(broadcast::Receiver::try_recv) {
                        seen.push(activity);
                    }
                    return Ok(json!(seen));
                }
                "tone" => {
                    let rate = number(1).unwrap_or(24000.0);
                    let wave = |n: u32| (f64::from(n) * 440.0 * std::f64::consts::TAU / rate).sin() * 12000.0;
                    let samples = (0..(number(0)? * rate / 1000.0) as u32).map(|n| wave(n) as i16).collect();
                    self.audio.play(rate as u32, samples).await.map_err(text)?;
                }
                "silence" => return Ok(json!(self.audio.stop_playback().await)),
                "listen" => return self.listen(number(0)?, number(1).unwrap_or(24000.0) as u32).await,
                "keyring" => return keyring().await,
                "shortcuts" => {
                    let [open, stop, mute] = words[..] else { return Err("shortcuts: which three?".into()) };
                    let shortcuts = Shortcuts::register(APP_ID, open, stop, mute).await.map_err(text)?;
                    let answer = json!({"open": shortcuts.open, "stop": shortcuts.stop, "mute": shortcuts.mute});
                    self.shortcuts = Some(shortcuts);
                    return Ok(answer);
                }
                "pressed" => {
                    let shortcuts = self.shortcuts.as_mut().ok_or("register shortcuts first")?;
                    let press = tokio::time::timeout(Duration::from_secs(3), shortcuts.next()).await;
                    return Ok(json!(press.ok().flatten().map(|press| format!("{press:?}"))));
                }
                _ => return Err(format!("no such command. There are:\n{}", super::COMMANDS)),
            }
            Ok(Value::Null)
        }

        async fn input(&self, event: InputEvent) -> Result<(), String> {
            self.platform.input(event).await.map_err(text)
        }

        /// Says how the microphone sounds, not what it heard.
        async fn listen(&self, seconds: f64, rate: u32) -> Answer {
            let mut chunks = self.audio.start_input(rate).await.map_err(text)?;
            let start = Instant::now();
            let (mut sizes, mut samples) = (Vec::new(), Vec::new());
            while start.elapsed().as_secs_f64() < seconds {
                match tokio::time::timeout(Duration::from_millis(500), chunks.recv()).await {
                    Ok(Some(chunk)) => {
                        sizes.push(chunk.len() as u32 * 1000 / rate);
                        samples.extend(chunk);
                    }
                    _ => break,
                }
            }
            self.audio.stop_input().await;
            let crossings = samples.windows(2).filter(|pair| pair[0] < 0 && pair[1] >= 0).count();
            Ok(json!({
                "chunk_ms": {"min": sizes.iter().min(), "max": sizes.iter().max()},
                "seconds": samples.len() as f64 / f64::from(rate),
                "peak": samples.iter().map(|sample| sample.unsigned_abs()).max(),
                "pitch": crossings as f64 * f64::from(rate) / samples.len().max(1) as f64,
            }))
        }

        async fn info(&self) -> Answer {
            let mut permissions = serde_json::Map::new();
            for permission in
                [Permission::ScreenCapture, Permission::InputControl, Permission::Microphone, Permission::Accessibility]
            {
                permissions.insert(name(&permission), json!(self.platform.permission(permission).await));
            }
            Ok(json!({
                "capabilities": self.platform.capabilities(),
                "displays": self.platform.displays().await.map_err(text)?,
                "permissions": permissions,
            }))
        }

        /// Writes the newest picture of a display as a PPM file.
        async fn frame(&mut self, words: &[&str]) -> Answer {
            let path = words.first().ok_or("frame: where to?")?;
            let wanted: Option<u32> = words.get(1).and_then(|word| word.parse().ok());
            let deadline = Instant::now() + Duration::from_secs(5);
            let frame = loop {
                let found = {
                    let frames = self.frames.lock().unwrap();
                    match wanted {
                        Some(id) => frames.latest.get(&id).cloned(),
                        None => frames.latest.values().next().cloned(),
                    }
                };
                match found {
                    Some(frame) => break frame,
                    None if self.frames.lock().unwrap().ended => return Err("the capture has ended".into()),
                    None if Instant::now() > deadline => return Err("no picture arrived. Use capture first".into()),
                    None => sleep(Duration::from_millis(20)).await,
                }
            };
            let mut out = format!("P6 {} {} 255\n", frame.width, frame.height).into_bytes();
            for row in frame.data.chunks(frame.stride as usize).take(frame.height as usize) {
                for pixel in row.as_chunks::<4>().0.iter().take(frame.width as usize) {
                    out.extend(match frame.format {
                        PixelFormat::Bgra8 => [pixel[2], pixel[1], pixel[0]],
                        PixelFormat::Rgba8 => [pixel[0], pixel[1], pixel[2]],
                    });
                }
            }
            std::fs::write(path, out).map_err(text)?;
            Ok(json!({"display": frame.display, "seq": frame.seq, "width": frame.width, "height": frame.height,
                "age_ms": frame.captured_at.elapsed().as_millis() as u64, "cursor": frame.cursor}))
        }
    }

    /// Tries the keyring with a value of its own, which it takes away again.
    async fn keyring() -> Answer {
        let (name, value) = ("probe-test", format!("test-{}", std::process::id()));
        let before = Keyring.get(name).await.map_err(text)?;
        Keyring.set(name, "replaced").await.map_err(text)?;
        Keyring.set(name, &value).await.map_err(text)?;
        let same = Keyring.get(name).await.map_err(text)? == Some(value);
        Keyring.delete(name).await.map_err(text)?;
        let gone = Keyring.get(name).await.map_err(text)?.is_none();
        Ok(json!({"was_empty": before.is_none(), "kept": same, "deleted": gone}))
    }

    fn name(value: &impl serde::Serialize) -> String {
        json!(value).as_str().unwrap_or_default().to_owned()
    }

    fn text(error: impl std::fmt::Display) -> String {
        error.to_string()
    }
}
