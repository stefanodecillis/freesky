//! Microphone and speaker. Linux implements this over the sound server; on macOS
//! the Swift shell does, to get the system's echo cancellation.

use async_trait::async_trait;
use tokio::sync::mpsc;

use crate::platform::PlatformError;

#[async_trait]
pub trait AudioIo: Send + Sync {
    /// Starts the microphone. Chunks are mono PCM16 at `rate`, 20 to 100 ms each.
    /// Capture ends when the receiver is dropped or [`AudioIo::stop_input`] is called.
    async fn start_input(&self, rate: u32) -> Result<mpsc::Receiver<Vec<i16>>, PlatformError>;
    async fn stop_input(&self);

    /// Queues mono PCM16 for playback.
    async fn play(&self, rate: u32, samples: Vec<i16>) -> Result<(), PlatformError>;

    /// Drops everything queued, at once, and returns how many milliseconds of audio
    /// were actually heard since playback last started from silence.
    async fn stop_playback(&self) -> u32;
}
