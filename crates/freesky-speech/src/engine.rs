//! The recognition itself: transcribe.cpp, on the processor.

use std::{
    path::Path,
    sync::{Arc, Mutex, Once},
    thread::available_parallelism,
};

use async_trait::async_trait;
use freesky_api::model::{ModelError, Transcriber};
use tokio::task::spawn_blocking;
use tokio_util::sync::CancellationToken;
use transcribe_cpp::{Backend, CancelToken, Model, ModelOptions, RunOptions, Session, SessionOptions};

use crate::words::words;

const RATE: u32 = 16_000;
/// More are hardly quicker, and the user is at work on this computer.
const MOST_THREADS: usize = 4;

/// Whether the processor has what the library is built for, see `.cargo/config.toml`. Nothing of it may be called
/// before.
pub(crate) fn can_listen() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::is_x86_feature_detected as has;
        has!("avx2") && has!("fma") && has!("f16c") && has!("bmi2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    true
}

/// Holds the model in memory. Most of that is the file itself, which the system takes back when it needs to.
pub(crate) struct Ear(Arc<Mutex<Session>>);

impl Ear {
    /// Takes a moment, so not on a thread that others wait for.
    pub fn open(file: &Path) -> Result<Self, String> {
        // It would write to the terminal.
        static QUIET: Once = Once::new();
        QUIET.call_once(transcribe_cpp::disable_logging);
        let threads = available_parallelism().map_or(MOST_THREADS, |n| n.get().min(MOST_THREADS));
        let options = ModelOptions { backend: Backend::Cpu, ..ModelOptions::default() };
        let session = Model::load_with(file, &options)
            .and_then(|model| model.session_with(&SessionOptions { n_threads: threads as i32, ..Default::default() }));
        session.map(|session| Self(Arc::new(Mutex::new(session)))).map_err(|error| error.to_string())
    }
}

#[async_trait]
impl Transcriber for Ear {
    async fn transcribe(&self, rate: u32, samples: Vec<i16>, cancel: CancellationToken) -> Result<String, ModelError> {
        if rate == 0 {
            return Err(ModelError::BadRequest("audio sample rate must be greater than zero".into()));
        }
        if samples.is_empty() {
            return Ok(String::new());
        }
        let (session, stop) = (self.0.clone(), CancelToken::new());
        let stopped = stop.clone();
        let work = spawn_blocking(move || {
            let mut session = session.lock().unwrap_or_else(|broken| broken.into_inner());
            session.set_cancel_token(&stopped);
            session.run(&at_16_khz(rate, &samples), &RunOptions::default()).map(|heard| words(&heard.text))
        });
        tokio::select! {
            biased;
            () = cancel.cancelled() => {
                stop.cancel();
                Err(ModelError::Cancelled)
            }
            // Never what the library says: it may repeat what it has heard.
            heard = work => match heard {
                Ok(Ok(text)) => Ok(text),
                _ => Err(ModelError::Server("the speech recognition failed".into())),
            },
        }
    }
}

/// Each new sample is the mean of the old ones it covers, which is also all the filter that speech needs.
fn at_16_khz(rate: u32, samples: &[i16]) -> Vec<f32> {
    let value = |at: usize| f32::from(samples[at.min(samples.len() - 1)]) / 32768.0;
    let step = f64::from(rate) / f64::from(RATE);
    let length = (samples.len() as f64 / step) as usize;
    let sample = |n: usize| {
        let (from, to) = (n as f64 * step, (n + 1) as f64 * step);
        if step <= 1.0 {
            let part = from.fract() as f32;
            return value(from as usize) * (1.0 - part) + value(from as usize + 1) * part;
        }
        let covered = |at: usize| ((at + 1) as f64).min(to) - (at as f64).max(from);
        let sum: f64 = (from as usize..to.ceil() as usize).map(|at| f64::from(value(at)) * covered(at)).sum();
        (sum / step) as f32
    };
    (0..length).map(sample).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hertz: f64) -> Vec<i16> {
        let step = hertz * std::f64::consts::TAU / f64::from(rate);
        (0..rate).map(|n| ((f64::from(n) * step).sin() * 20_000.0) as i16).collect()
    }

    #[test]
    fn other_rates_keep_their_length_and_their_tone() {
        for rate in [8_000, 16_000, 24_000, 44_100, 48_000] {
            let sound = at_16_khz(rate, &tone(rate, 440.0));
            assert!((15_990..=16_000).contains(&sound.len()), "{rate}: {}", sound.len());
            // A tone of 440 Hz goes through zero 880 times a second.
            let crossings = sound.windows(2).filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0)).count();
            assert!((875..=885).contains(&crossings), "{rate}: {crossings}");
            let loudest = sound.iter().fold(0.0_f32, |most, sample| most.max(sample.abs()));
            assert!((0.58..0.62).contains(&loudest), "{rate}: {loudest}");
        }
    }

    #[test]
    fn what_is_no_model_is_an_error() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), "this is no model").unwrap();
        assert!(can_listen(), "these tests need a processor of the last ten years");
        assert!(Ear::open(file.path()).is_err() && Ear::open(Path::new("/nowhere")).is_err());
    }

    /// Reads the model from `FREESKY_TEST_SPEECH_MODEL`, and what to recognise from `FREESKY_TEST_RECORDINGS`: a
    /// folder of recordings (WAV, mono, 16 bits) whose names are what is said in them, such as "Open Safari.wav".
    #[tokio::test]
    #[ignore = "needs the model"]
    async fn the_real_model_writes_down_speech_and_nothing_else() {
        let model = std::env::var("FREESKY_TEST_SPEECH_MODEL").expect("FREESKY_TEST_SPEECH_MODEL");
        let ear = Ear::open(Path::new(&model)).unwrap();
        let write = |rate, samples| ear.transcribe(rate, samples, CancellationToken::new());

        // Not random, but without any pattern that could be heard.
        let hiss = |loud: f64| {
            (0..48_000_u64)
                .scan(1_u64, move |state, _| {
                    *state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                    Some((((*state >> 33) as f64 / f64::from(1_u32 << 30) - 1.0) * loud * 32_767.0) as i16)
                })
                .collect::<Vec<_>>()
        };
        for (name, noise) in [
            ("silence", vec![0; 48_000]),
            ("a room", hiss(0.003)),
            ("a fan", hiss(0.05)),
            ("a beep", tone(16_000, 880.0)),
        ] {
            assert_eq!(write(16_000, noise).await.unwrap(), "", "{name}");
        }

        let long = std::time::Instant::now();
        write(16_000, hiss(0.05).into_iter().cycle().take(60 * 16_000).collect()).await.unwrap();
        println!("a minute of noise: {} ms", long.elapsed().as_millis());
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(matches!(ear.transcribe(16_000, vec![0; 16_000], cancel).await, Err(ModelError::Cancelled)));

        let Ok(folder) = std::env::var("FREESKY_TEST_RECORDINGS") else { return };
        let plain = |text: &str| {
            let words = text.to_lowercase();
            words.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
        };
        let (mut right, mut all, mut times) = (0, 0, vec![]);
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let (said, bytes) =
                (path.file_stem().unwrap().to_string_lossy().into_owned(), std::fs::read(&path).unwrap());
            let rate = u32::from_le_bytes(bytes[24..28].try_into().unwrap());
            let data = bytes.windows(4).position(|four| four == b"data").unwrap() + 8;
            let samples = bytes[data..].as_chunks().0.iter().map(|two| i16::from_le_bytes(*two)).collect();
            let begun = std::time::Instant::now();
            let text = write(rate, samples).await.unwrap();
            times.push(begun.elapsed().as_millis());
            all += 1;
            if plain(&text) == plain(&said) { right += 1 } else { println!("{said:?} became {text:?}") }
        }
        times.sort_unstable();
        println!(
            "{right} of {all} right, {} ms in the middle, {} at most",
            times[times.len() / 2],
            times[times.len() - 1]
        );
        assert!(right * 10 >= all * 8, "too much is misheard");
    }
}
