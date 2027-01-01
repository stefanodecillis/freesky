//! What a model provider has to offer.
//!
//! Two shapes cover everything: [`VisionModel`] looks at pictures and calls tools,
//! [`LiveModel`] holds a spoken conversation over one connection.

use std::time::Duration;

use async_trait::async_trait;
use futures_util::stream::BoxStream;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::frame::EncodedImage;

#[derive(Debug, Clone, thiserror::Error)]
pub enum ModelError {
    #[error("the API key was rejected")]
    Unauthorized,
    #[error("the model \"{0}\" is not available")]
    UnknownModel(String),
    #[error("the provider is rate limiting requests")]
    RateLimited { retry_after: Option<Duration> },
    /// Waiting does not help: there is no credit, or the quota is used up.
    #[error("the account has no credit or quota left: {0}")]
    NoCredit(String),
    #[error("the provider is overloaded or failed: {0}")]
    Server(String),
    #[error("the request was refused: {0}")]
    BadRequest(String),
    #[error("could not reach the provider: {0}")]
    Network(String),
    #[error("the provider sent something unexpected: {0}")]
    Protocol(String),
    #[error("cancelled")]
    Cancelled,
}

impl ModelError {
    pub fn is_transient(&self) -> bool {
        matches!(self, Self::RateLimited { .. } | Self::Server(_) | Self::Network(_))
    }
}

/// What a model can be chosen for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// Sees the screen and acts.
    Tasks,
    /// Talks.
    Voice,
    /// Writes down what is said.
    Listening,
}

/// A model that a provider offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    /// For people: "Claude Sonnet 5.6".
    pub name: String,
    /// For groups in a list: "Claude".
    pub family: String,
    pub purposes: Vec<Purpose>,
    /// What it is known to do well in FreeSky.
    pub recommended: Vec<Purpose>,
}

/// How a model expresses positions in an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordinateSpace {
    /// Pixels of the image it was sent.
    Pixels,
    /// 0 to 1000 on both axes, as Gemini and Qwen-VL are trained to answer.
    Normalized1000,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// JSON Schema of an object. Kept to the subset every provider accepts:
    /// type, properties, required, enum, items, description.
    pub parameters: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    pub call_id: String,
    pub name: String,
    pub text: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Text(String),
    Image(EncodedImage),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Turn {
    User(Vec<Part>),
    Assistant {
        text: String,
        calls: Vec<ToolCall>,
        /// Whatever the provider needs back verbatim (signed reasoning, thought
        /// signatures). Only the adapter that produced it may read it.
        provider_state: Option<Value>,
    },
    /// Every call of the previous assistant turn, plus the screen afterwards.
    ToolResults {
        results: Vec<ToolResult>,
        then: Vec<Part>,
    },
}

#[derive(Debug, Clone)]
pub struct ModelRequest {
    pub system: String,
    pub tools: Vec<ToolSpec>,
    pub turns: Vec<Turn>,
    /// For providers that have to be told what to cache: how many turns at the start will come
    /// again word for word after old pictures have left, and how many did when they last left.
    /// 0 for none.
    pub steady: [usize; 2],
    pub max_output_tokens: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ModelEvent {
    TextDelta(String),
    /// Sent as soon as one call is complete, while the rest is still streaming.
    ToolCall(ToolCall),
    /// Everything the provider needs back so far. Sent before each call it covers, so a
    /// reply can be cut short after any call. The newest replaces the earlier ones.
    ProviderState(Value),
    Usage(Usage),
    /// Always last on success.
    Done,
}

pub type ModelStream = BoxStream<'static, Result<ModelEvent, ModelError>>;

#[async_trait]
pub trait VisionModel: Send + Sync {
    fn coordinate_space(&self) -> CoordinateSpace;
    /// Longest image edge worth sending; larger is downscaled by the provider.
    fn max_image_edge(&self) -> u32;
    /// Dropping the stream or cancelling the token aborts the HTTP request.
    async fn stream(&self, request: ModelRequest, cancel: CancellationToken) -> Result<ModelStream, ModelError>;
}

#[derive(Debug, Clone)]
pub struct LiveSetup {
    pub instructions: String,
    pub tools: Vec<ToolSpec>,
    pub voice: Option<String>,
    /// `false` asks for text replies only.
    pub speak: bool,
}

#[derive(Debug, Clone)]
pub enum LiveInput {
    /// Mono PCM16 at [`LiveModel::input_rate`].
    Audio(Vec<i16>),
    Image(EncodedImage),
    Text(String),
    /// `speak` is false when the model should take note without answering aloud.
    ToolResult {
        result: ToolResult,
        speak: bool,
    },
    /// The user talked over the reply and heard this much of it. Audio of that reply still
    /// on its way is dropped by the adapter.
    Interrupted {
        heard_ms: u32,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum LiveEvent {
    SpeechStarted,
    SpeechStopped,
    /// While `done` is false, `text` is the newly heard piece. With `done`, it is the
    /// whole utterance and replaces the pieces.
    UserTranscript {
        text: String,
        done: bool,
    },
    /// As for the user.
    AgentTranscript {
        text: String,
        done: bool,
    },
    /// Mono PCM16 at [`LiveModel::output_rate`].
    Audio(Vec<i16>),
    ToolCall(ToolCall),
    /// The provider dropped these calls because the user interrupted.
    ToolCallsCancelled(Vec<String>),
    TurnDone,
    Usage(Usage),
}

/// One open conversation. Dropping `input` closes it. The adapter reconnects by
/// itself when a provider limits session length. An error in `events` is a report; the
/// conversation is over when the channel closes.
pub struct LiveSession {
    pub input: mpsc::Sender<LiveInput>,
    pub events: mpsc::Receiver<Result<LiveEvent, ModelError>>,
}

#[async_trait]
pub trait LiveModel: Send + Sync {
    fn input_rate(&self) -> u32;
    fn output_rate(&self) -> u32;
    /// Images per second worth sending, 0 if it cannot see.
    fn max_image_fps(&self) -> f32;
    async fn connect(&self, setup: LiveSetup, cancel: CancellationToken) -> Result<LiveSession, ModelError>;
}

/// Turns recorded speech into text, for people whose model cannot listen.
#[async_trait]
pub trait Transcriber: Send + Sync {
    async fn transcribe(&self, rate: u32, samples: Vec<i16>, cancel: CancellationToken) -> Result<String, ModelError>;
}
