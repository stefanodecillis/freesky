//! Microphone and speaker, over PipeWire. It converts to any rate by itself, and it
//! knows how long a sample takes to reach the ear, which is what "heard" depends on.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, mpsc as sync_mpsc},
    time::{Duration, Instant},
};

use async_trait::async_trait;
use freesky_api::audio::AudioIo;
use pipewire as pw;
use pw::{
    properties::properties,
    spa::{
        param::{
            ParamType,
            audio::{AudioFormat, AudioInfoRaw},
        },
        pod::{Object, Pod, Value, serialize::PodSerializer},
        utils::{Direction, SpaTypes},
    },
    stream::{StreamFlags, StreamRc, StreamState},
};
use tokio::sync::mpsc;

use crate::error::{Context, Result, failed};

const SAMPLE: usize = size_of::<i16>();
/// A speaker with nothing to say is let go after this long.
const IDLE: Duration = Duration::from_secs(2);

/// The user's default microphone and speaker.
#[derive(Default)]
pub struct LinuxAudio {
    input: Mutex<Option<Worker>>,
    output: tokio::sync::Mutex<Option<Speaker>>,
}

struct Speaker {
    rate: u32,
    playback: Arc<Mutex<Playback>>,
    worker: Worker,
}

/// A thread with a PipeWire connection. Ends when dropped.
struct Worker {
    stop: pw::channel::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    fn start(
        run: impl FnOnce(pw::channel::Receiver<()>, &Ready) -> std::result::Result<(), pw::Error> + Send + 'static,
    ) -> Result<Self> {
        let (stop, stopped) = pw::channel::channel();
        let (sender, ready) = sync_mpsc::channel();
        let thread = std::thread::Builder::new().name("freesky-audio".into()).spawn(move || {
            pw::init();
            if run(stopped, &sender).is_err() {
                let _ = sender.send(Err("the sound server is not running (FreeSky needs PipeWire)".into()));
            }
        });
        let worker = Self { stop, thread: Some(thread.context("could not start a thread")?) };
        let waiting = "the sound server did not answer";
        ready.recv_timeout(Duration::from_secs(4)).map_err(|_| failed(waiting))?.map_err(failed)?;
        Ok(worker)
    }

    fn is_running(&self) -> bool {
        self.thread.as_ref().is_some_and(|thread| !thread.is_finished())
    }
}

type Ready = sync_mpsc::Sender<std::result::Result<(), String>>;

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What kind of stream to open.
struct Kind {
    direction: Direction,
    rate: u32,
    /// What to say when there is no device for it.
    missing: &'static str,
}

/// Runs a stream until told to stop. `quit_when` is asked now and then.
fn run_stream<D: 'static>(
    stopped: pw::channel::Receiver<()>,
    ready: &Ready,
    Kind { direction, rate, missing }: Kind,
    data: D,
    process: impl Fn(&pw::stream::Stream, &mut D) + 'static,
    quit_when: impl Fn() -> bool + 'static,
) -> std::result::Result<(), pw::Error> {
    let main_loop = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&main_loop, None)?;
    let core = context.connect_rc(None)?;
    let _stop = stopped.attach(main_loop.loop_(), {
        let main_loop = main_loop.clone();
        move |()| main_loop.quit()
    });
    let _errors = core
        .add_listener_local()
        .error({
            let main_loop = main_loop.clone();
            move |id, _, _, _| {
                if id == pw::core::PW_ID_CORE {
                    main_loop.quit();
                }
            }
        })
        .register();
    let is_input = direction == Direction::Input;
    let stream = StreamRc::new(
        core,
        "FreeSky",
        properties! {
            *pw::keys::MEDIA_TYPE => "Audio",
            *pw::keys::MEDIA_CATEGORY => if is_input { "Capture" } else { "Playback" },
            *pw::keys::MEDIA_ROLE => "Communication",
            // Short steps, so that stopping is heard at once.
            *pw::keys::NODE_LATENCY => format!("{}/{rate}", rate / 100),
        },
    )?;
    let _listener = stream
        .add_local_listener_with_user_data(data)
        .state_changed({
            let (main_loop, ready) = (main_loop.clone(), ready.clone());
            move |_, _, old, new| match new {
                StreamState::Streaming => {
                    let _ = ready.send(Ok(()));
                }
                StreamState::Error(_) => {
                    let _ = ready.send(Err(missing.into()));
                    main_loop.quit();
                }
                // The device went away.
                StreamState::Unconnected if old != StreamState::Unconnected => main_loop.quit(),
                _ => {}
            }
        })
        .process(process)
        .register()?;

    let mut format = AudioInfoRaw::new();
    format.set_format(AudioFormat::S16LE);
    format.set_rate(rate);
    format.set_channels(1);
    let format = Object {
        type_: SpaTypes::ObjectParamFormat.as_raw(),
        id: ParamType::EnumFormat.as_raw(),
        properties: format.into(),
    };
    let format = PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &Value::Object(format));
    let format = format.expect("writing to memory cannot fail").0.into_inner();
    let mut params = [Pod::from_bytes(&format).expect("just serialised")];
    stream.connect(direction, None, StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS, &mut params)?;

    let started = Instant::now();
    let timer = main_loop.loop_().add_timer({
        let (main_loop, stream, ready) = (main_loop.clone(), stream.clone(), ready.clone());
        move |_| {
            // Without any device a stream simply never starts.
            if started.elapsed() > Duration::from_secs(3) && stream.state() != StreamState::Streaming {
                let _ = ready.send(Err(missing.into()));
                main_loop.quit();
            }
            if quit_when() {
                main_loop.quit();
            }
        }
    });
    let every = Some(Duration::from_millis(250));
    timer.update_timer(every, every).into_result()?;
    main_loop.run();
    Ok(())
}

fn listen(rate: u32, sender: mpsc::Sender<Vec<i16>>) -> Result<Worker> {
    // 40 ms: short enough for a conversation, long enough not to be a flood.
    let chunk = (rate / 25) as usize;
    let gone = sender.clone();
    Worker::start(move |stopped, ready| {
        let process = move |stream: &pw::stream::Stream, collected: &mut Vec<i16>| {
            while let Some(mut buffer) = stream.dequeue_buffer() {
                let Some(data) = buffer.datas_mut().first_mut() else { continue };
                let (offset, size) = (data.chunk().offset() as usize, data.chunk().size() as usize);
                let Some(bytes) = data.data().and_then(|bytes| bytes.get(offset..offset + size)) else { continue };
                collected.extend(bytes.as_chunks::<SAMPLE>().0.iter().map(|sample| i16::from_le_bytes(*sample)));
                while collected.len() >= chunk {
                    let rest = collected.split_off(chunk);
                    // A reader this far behind has lost the conversation anyway.
                    let _ = sender.try_send(std::mem::replace(collected, rest));
                }
            }
        };
        let kind = Kind { direction: Direction::Input, rate, missing: "no microphone was found" };
        run_stream(stopped, ready, kind, Vec::new(), process, move || gone.is_closed())
    })
}

/// What is to be played, and how far it has come.
struct Playback {
    queue: VecDeque<i16>,
    /// Samples handed to the sound server since playback started from silence.
    written: u64,
    /// When the last of those will have left the speaker.
    end: Option<Instant>,
    /// When there last was something to play.
    busy: Instant,
}

impl Playback {
    fn new() -> Self {
        Self { queue: VecDeque::new(), written: 0, end: None, busy: Instant::now() }
    }

    fn add(&mut self, samples: Vec<i16>, now: Instant) {
        // Everything from before has been heard, so this starts from silence.
        if self.queue.is_empty() && self.end.is_none_or(|end| end <= now) {
            (self.written, self.end) = (0, None);
        }
        self.queue.extend(samples);
        self.busy = now;
    }

    /// Fills a buffer that starts to be heard after `delay`.
    fn fill(&mut self, out: &mut [[u8; SAMPLE]], rate: u32, delay: Duration, now: Instant) {
        let count = out.len().min(self.queue.len());
        for (slot, sample) in out.iter_mut().zip(self.queue.drain(..count)) {
            *slot = sample.to_le_bytes();
        }
        out[count..].fill([0; SAMPLE]);
        if count > 0 {
            self.written += count as u64;
            self.end = Some(now + delay + duration(count as u64, rate));
            self.busy = now;
        }
    }

    fn stop(&mut self, rate: u32, now: Instant) -> u32 {
        let ahead = self.end.map_or(Duration::ZERO, |end| end.saturating_duration_since(now));
        let heard = duration(self.written, rate).saturating_sub(ahead);
        self.queue.clear();
        (self.written, self.end) = (0, None);
        heard.as_millis() as u32
    }
}

fn duration(samples: u64, rate: u32) -> Duration {
    Duration::from_secs_f64(samples as f64 / f64::from(rate))
}

fn speak(rate: u32) -> Result<Speaker> {
    let playback = Arc::new(Mutex::new(Playback::new()));
    let (shared, idle) = (playback.clone(), playback.clone());
    let worker = Worker::start(move |stopped, ready| {
        let process = move |stream: &pw::stream::Stream, (): &mut ()| {
            let delay = stream.time().map_or(Duration::ZERO, |time| {
                let (ticks, unit) = (time.delay().max(0) as f64, time.rate());
                let device = ticks * f64::from(unit.num) / f64::from(unit.denom.max(1));
                Duration::from_secs_f64(device) + duration(time.buffered(), rate)
            });
            let Some(mut buffer) = stream.dequeue_buffer() else { return };
            let wanted = buffer.requested() as usize;
            let Some(data) = buffer.datas_mut().first_mut() else { return };
            let Some(bytes) = data.data() else { return };
            let room = bytes.as_chunks_mut::<SAMPLE>().0;
            let count = if wanted == 0 { room.len() } else { wanted.min(room.len()) };
            shared.lock().unwrap().fill(&mut room[..count], rate, delay, Instant::now());
            let chunk = data.chunk_mut();
            *chunk.offset_mut() = 0;
            *chunk.stride_mut() = SAMPLE as i32;
            *chunk.size_mut() = (count * SAMPLE) as u32;
        };
        let quiet = move || {
            let playback = idle.lock().unwrap();
            playback.queue.is_empty() && playback.busy.elapsed() > IDLE
        };
        let kind = Kind { direction: Direction::Output, rate, missing: "no speaker was found" };
        run_stream(stopped, ready, kind, (), process, quiet)
    })?;
    Ok(Speaker { rate, playback, worker })
}

#[async_trait]
impl AudioIo for LinuxAudio {
    async fn start_input(&self, rate: u32) -> Result<mpsc::Receiver<Vec<i16>>> {
        self.stop_input().await;
        let (sender, receiver) = mpsc::channel(64);
        let worker = tokio::task::spawn_blocking(move || listen(rate, sender)).await.context("could not start")??;
        *self.input.lock().unwrap() = Some(worker);
        Ok(receiver)
    }

    async fn stop_input(&self) {
        let worker = self.input.lock().unwrap().take();
        let _ = tokio::task::spawn_blocking(move || drop(worker)).await;
    }

    async fn play(&self, rate: u32, samples: Vec<i16>) -> Result<()> {
        if samples.is_empty() {
            return Ok(());
        }
        let mut output = self.output.lock().await;
        let usable = |speaker: &Speaker| {
            let mut playback = speaker.playback.lock().unwrap();
            // Counts as busy from here on, so that it cannot go idle under our hands.
            playback.busy = Instant::now();
            speaker.rate == rate && speaker.worker.is_running()
        };
        if !output.as_ref().is_some_and(usable) {
            let old = output.take();
            *output = Some(
                tokio::task::spawn_blocking(move || {
                    drop(old);
                    speak(rate)
                })
                .await
                .context("could not start")??,
            );
        }
        let speaker = output.as_ref().expect("just made sure");
        speaker.playback.lock().unwrap().add(samples, Instant::now());
        Ok(())
    }

    async fn stop_playback(&self) -> u32 {
        let output = self.output.lock().await;
        output.as_ref().map_or(0, |speaker| speaker.playback.lock().unwrap().stop(speaker.rate, Instant::now()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 1000;
    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn only_what_left_the_speaker_was_heard() {
        let start = Instant::now();
        let mut playback = Playback::new();
        playback.add(vec![7; 500], start);
        let mut buffer = [[1; SAMPLE]; 100];
        for n in 0..3 {
            playback.fill(&mut buffer, RATE, MS * 50, start + MS * 100 * n);
        }
        // 300 ms handed over, the last 100 of them at 200, all of it 50 ms from the ear.
        assert_eq!(playback.stop(RATE, start + MS * 210), 160);
        assert_eq!(playback.stop(RATE, start + MS * 220), 0, "and then it starts from nothing");
        playback.fill(&mut buffer, RATE, MS * 50, start + MS * 230);
        assert_eq!(buffer, [[0; SAMPLE]; 100], "silence at once");
    }

    #[test]
    fn a_pause_starts_the_count_again_but_a_hiccup_does_not() {
        let start = Instant::now();
        let mut playback = Playback::new();
        let mut buffer = [[0; SAMPLE]; 100];
        playback.add(vec![7; 100], start);
        playback.fill(&mut buffer, RATE, MS * 50, start);
        playback.add(vec![7; 100], start + MS * 120);
        playback.fill(&mut buffer, RATE, MS * 50, start + MS * 120);
        assert_eq!(playback.stop(RATE, start + MS * 999), 200);
        playback.add(vec![7; 100], start + MS * 1000);
        playback.fill(&mut buffer, RATE, MS * 50, start + MS * 1000);
        playback.add(vec![7; 100], start + MS * 2000);
        playback.fill(&mut buffer, RATE, MS * 50, start + MS * 2000);
        assert_eq!(playback.stop(RATE, start + MS * 3000), 100);
    }
}
