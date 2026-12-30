//! What FreeSky measures about itself.
//!
//! Numbers and closed lists, and the name of a public model, see [`ModelName`]. Nothing here has room for what
//! the user says, sees or types, nor for the name of an application, a window, a server or a person. That is the
//! protection, so keep it that way: a text field in a [`Measure`] would be one mistake away from somebody else's
//! computer.

use std::{collections::BTreeMap, fmt, time::Duration};

use async_trait::async_trait;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

use crate::{
    action::{Action, Risk},
    config::{self, Account, ModelRef, ModelSpeed, Provider},
    model::{ModelError, Usage},
    protocol::{ActionOutcome, Event, SessionState},
};

/// Gives a closed list a name for each entry. Besides [`ModelName`], that is the only text that ever leaves.
macro_rules! named {
    ($(#[$about:meta])* $list:ident { $($(#[$note:meta])* $entry:ident = $name:literal,)* }) => {
        $(#[$about])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum $list { $($(#[$note])* $entry,)* }

        impl $list {
            pub const ALL: &'static [Self] = &[$(Self::$entry,)*];

            pub fn name(self) -> &'static str {
                match self { $(Self::$entry => $name,)* }
            }
        }

        /// For the windows, see [`Diagnostics`].
        impl Serialize for $list {
            fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
                to.serialize_str(self.name())
            }
        }

        impl<'de> Deserialize<'de> for $list {
            fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
                let name = String::deserialize(from)?;
                let known = Self::ALL.iter().find(|known| known.name() == name);
                known.copied().ok_or_else(|| D::Error::custom(format!("{name:?} is not on the list")))
            }
        }
    };
}

named! {
    /// How a task began.
    Trigger {
        Typed = "typed",
        Spoken = "spoken",
        /// By the voice model, in its own words.
        Relayed = "relayed",
        /// The user has answered a question of the agent.
        Answer = "answer",
        /// The user has pressed Resume after a failure.
        Resumed = "resumed",
        /// The user has clicked where the agent had pointed.
        Pointed = "pointed",
    }
}

named! {
    TaskEnd {
        Done = "done",
        /// Done, and the user got an answer in writing.
        Answered = "answered",
        /// Something could not be done, or went differently.
        Noted = "noted",
        /// It ended without a step and without a word: what was heard was not meant for the agent, or was
        /// taken for that.
        Ignored = "ignored",
        /// The agent had to ask something.
        Asked = "asked",
        /// The user has said no to a step.
        Refused = "refused",
        Stopped = "stopped",
        Failed = "failed",
    }
}

named! {
    ActionKind {
        Move = "move",
        Click = "click",
        Drag = "drag",
        Scroll = "scroll",
        Type = "type",
        Keys = "keys",
        Wait = "wait",
        OpenApp = "open_app",
        Draw = "draw",
    }
}

impl ActionKind {
    pub fn of(action: &Action) -> Self {
        match action {
            Action::Move { .. } => Self::Move,
            Action::Click { .. } => Self::Click,
            Action::Drag { .. } => Self::Drag,
            Action::Scroll { .. } => Self::Scroll,
            Action::Type { .. } => Self::Type,
            Action::Keypress { .. } => Self::Keys,
            Action::Wait { .. } => Self::Wait,
            Action::OpenApp { .. } => Self::OpenApp,
            Action::Highlight { .. } | Action::Arrow { .. } | Action::Annotate { .. } | Action::ClearOverlays => {
                Self::Draw
            }
        }
    }

    /// Whether it reaches the desktop. What FreeSky did last there is the first clue when something runs on.
    pub fn is_input(self) -> bool {
        !matches!(self, Self::Wait | Self::Draw)
    }
}

named! {
    ActionEnd {
        Done = "done",
        Failed = "failed",
        Cancelled = "cancelled",
        Refused = "refused",
    }
}

impl ActionEnd {
    fn of(outcome: &ActionOutcome) -> Self {
        match outcome {
            ActionOutcome::Done => Self::Done,
            ActionOutcome::Failed { .. } => Self::Failed,
            ActionOutcome::Cancelled => Self::Cancelled,
            ActionOutcome::Refused { .. } => Self::Refused,
        }
    }
}

named! {
    /// In which part of FreeSky something went wrong.
    Part {
        Agent = "agent",
        Screen = "screen",
        Microphone = "microphone",
        Speech = "speech",
    }
}

named! {
    /// What went wrong. Never the message: a provider may repeat the request in it, or an address.
    Fault {
        KeyRejected = "key_rejected",
        ModelMissing = "model_missing",
        RateLimited = "rate_limited",
        NoCredit = "no_credit",
        ProviderFailed = "provider_failed",
        RequestRefused = "request_refused",
        Network = "network",
        UnexpectedAnswer = "unexpected_answer",
        /// The desktop or a device did not do it.
        System = "system",
        /// FreeSky's own code has crashed.
        Internal = "internal",
    }
}

impl Fault {
    /// `None` if the user or FreeSky has cancelled it, which is no fault.
    pub fn of(error: &ModelError) -> Option<Self> {
        Some(match error {
            ModelError::Unauthorized => Self::KeyRejected,
            ModelError::UnknownModel(_) => Self::ModelMissing,
            ModelError::RateLimited { .. } => Self::RateLimited,
            ModelError::NoCredit(_) => Self::NoCredit,
            ModelError::Server(_) => Self::ProviderFailed,
            ModelError::BadRequest(_) => Self::RequestRefused,
            ModelError::Network(_) => Self::Network,
            ModelError::Protocol(_) => Self::UnexpectedAnswer,
            ModelError::Cancelled => return None,
        })
    }
}

named! {
    /// Something of the system that FreeSky holds, and has to let go of once nothing is going on.
    Held {
        Screen = "screen",
        Microphone = "microphone",
        /// macOS turns every other application down for as long as it is on.
        VoiceProcessing = "voice_processing",
    }
}

named! {
    /// Where the models come from. A server of the user's own has no name here.
    Service {
        ChatGpt = "chatgpt",
        OpenAi = "openai",
        Anthropic = "anthropic",
        Gemini = "gemini",
        OpenRouter = "openrouter",
        Ollama = "ollama",
        LmStudio = "lm_studio",
        /// No service: the computer itself listens.
        OnDevice = "on_device",
        Own = "own_server",
    }
}

impl Service {
    /// By where it is, not by the name the user has given it.
    pub fn of(provider: &Provider) -> Self {
        if provider.account == Some(Account::Chatgpt) {
            return Self::ChatGpt;
        }
        let address = provider.base_url.split_once("://").map_or(provider.base_url.as_str(), |(_, rest)| rest);
        let host = address.split('/').next().unwrap_or_default().to_ascii_lowercase();
        match host.as_str() {
            "api.openai.com" => Self::OpenAi,
            "api.anthropic.com" => Self::Anthropic,
            "generativelanguage.googleapis.com" => Self::Gemini,
            "openrouter.ai" => Self::OpenRouter,
            "localhost:11434" | "127.0.0.1:11434" => Self::Ollama,
            "localhost:1234" | "127.0.0.1:1234" => Self::LmStudio,
            _ => Self::Own,
        }
    }
}

named! {
    /// The maker's name for a line of models, on whatever server. What is not known here is [`Family::Other`]:
    /// the name of a model on somebody's own server can be that of a company.
    Family {
        ClaudeOpus = "claude_opus",
        ClaudeSonnet = "claude_sonnet",
        ClaudeHaiku = "claude_haiku",
        ClaudeFable = "claude_fable",
        Gpt = "gpt",
        GeminiFlashLite = "gemini_flash_lite",
        GeminiFlash = "gemini_flash",
        GeminiPro = "gemini_pro",
        Gemini = "gemini",
        Qwen = "qwen",
        Llama = "llama",
        Mistral = "mistral",
        DeepSeek = "deepseek",
        Grok = "grok",
        Kimi = "kimi",
        Glm = "glm",
        Other = "other",
    }
}

/// The name of a model that a public service offers to everybody, as the service calls it, so that a new one is
/// known on its first day. It is the only text here that is not in FreeSky's source, so [`Self::of`] is the only
/// way to get one. It cannot know whether there is such a model: whoever sends it waits until the service has
/// answered under that name, because what the user has entered may be anything, even a key.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ModelName {
    letters: [u8; Self::LONGEST],
    length: u8,
}

impl ModelName {
    const LONGEST: usize = 64;

    /// `None` on a server of the user's own, and for what somebody has named themselves on a public one:
    /// "ft:gpt-6.1:acme-bank", "tunedModels/payroll", "@preset/anna".
    pub fn of(service: Service, name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        let (name, maker_first) = match service {
            Service::OpenRouter => (name.as_str(), true),
            Service::Gemini => (name.strip_prefix("models/").unwrap_or(&name), false),
            Service::ChatGpt | Service::OpenAi | Service::Anthropic => (name.as_str(), false),
            Service::Ollama | Service::LmStudio | Service::OnDevice | Service::Own => return None,
        };
        let plain = |part: &str| {
            part.starts_with(|c: char| c.is_ascii_alphanumeric())
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
        };
        let fine = if maker_first {
            // "openai/gpt-6.1-terra:free"
            let (path, variant) = name.split_once(':').map_or((name, None), |(path, variant)| (path, Some(variant)));
            path.split_once('/').is_some_and(|(maker, model)| plain(maker) && plain(model)) && variant.is_none_or(plain)
        } else {
            plain(name)
        };
        let mut letters = [0; Self::LONGEST];
        letters.get_mut(..name.len()).filter(|_| fine)?.copy_from_slice(name.as_bytes());
        Some(Self { letters, length: name.len() as u8 })
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.letters[..self.length.into()]).unwrap_or_default()
    }
}

impl fmt::Debug for ModelName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

/// All that is kept of the choice of a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Model {
    pub service: Service,
    pub family: Family,
    pub version: Option<(u8, Option<u8>)>,
    pub name: Option<ModelName>,
}

impl Model {
    pub fn of(chosen: &ModelRef, providers: &[Provider]) -> Self {
        let service = match providers.iter().find(|p| p.id == chosen.provider) {
            Some(provider) => Service::of(provider),
            None if chosen.is_on_device() => Service::OnDevice,
            None => Service::Own,
        };
        let public = ModelName::of(service, &chosen.model);
        let name = chosen.model.to_ascii_lowercase();
        let has = |word: &str| name.contains(word);
        let (family, word) = match () {
            () if has("claude") && has("opus") => (Family::ClaudeOpus, "claude"),
            () if has("claude") && has("sonnet") => (Family::ClaudeSonnet, "claude"),
            () if has("claude") && has("haiku") => (Family::ClaudeHaiku, "claude"),
            () if has("claude") && has("fable") => (Family::ClaudeFable, "claude"),
            () if has("gpt") => (Family::Gpt, "gpt"),
            () if has("gemini") && has("flash-lite") => (Family::GeminiFlashLite, "gemini"),
            () if has("gemini") && has("flash") => (Family::GeminiFlash, "gemini"),
            () if has("gemini") && has("pro") => (Family::GeminiPro, "gemini"),
            () if has("gemini") => (Family::Gemini, "gemini"),
            () if has("qwen") => (Family::Qwen, "qwen"),
            () if has("llama") => (Family::Llama, "llama"),
            () if has("mistral") => (Family::Mistral, "mistral"),
            () if has("deepseek") => (Family::DeepSeek, "deepseek"),
            () if has("grok") => (Family::Grok, "grok"),
            () if has("kimi") => (Family::Kimi, "kimi"),
            () if has("glm") => (Family::Glm, "glm"),
            () => return Self { service, family: Family::Other, version: None, name: public },
        };
        let rest = name.split_once(word).map_or("", |(_, rest)| rest);
        Self { service, family, version: version(rest), name: public }
    }
}

/// "-sonnet-5-6", "-6.1-terra", "3.2:latest". A date or a size, such as "20260101" or "70b", is none.
fn version(name: &str) -> Option<(u8, Option<u8>)> {
    let mut parts = name.split(['-', '.', ':', '/', '_', '@', ' ']);
    let number = |part: &str| (1..=2).contains(&part.len()).then(|| part.parse().ok()).flatten();
    // Right behind the name, or it is part of a date.
    let major = parts.by_ref().take(3).find_map(number)?;
    Some((major, parts.next().and_then(number)))
}

/// One round: the agent looks, the model answers, and what it wants is done meanwhile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Step {
    /// Until the screen stood still and there was a picture of it.
    pub look: Duration,
    /// From the request until the model began to answer.
    pub first: Option<Duration>,
    /// From the request until it had answered.
    pub answer: Duration,
    /// Nobody waited for the end of the answer, so [`Self::answer`] says nothing about the model.
    pub cut_short: bool,
    /// From the request until what it wanted was done, too.
    pub whole: Duration,
    pub usage: Usage,
    pub fault: Option<Fault>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Measure {
    State(SessionState),
    Capturing {
        screen: bool,
        microphone: bool,
    },
    TaskBegan {
        by: Trigger,
        model: Model,
        speed: ModelSpeed,
    },
    /// The user has corrected a task that was running, or it goes on after a pause.
    TaskSteered,
    /// The agent works inside one application, or no longer.
    Inside(bool),
    Step(Step),
    ActionBegan {
        id: u64,
        kind: ActionKind,
    },
    ActionEnded {
        id: u64,
        end: ActionEnd,
    },
    /// The agent has changed what it keeps about the user.
    Remembered,
    /// The user is asked whether a step may be done.
    Approval(Risk),
    TaskEnded(TaskEnd),
    /// Something was said, or sounded like it. No characters: no words were found in it.
    Heard {
        speech: Duration,
        took: Duration,
        characters: u32,
    },
    MicrophoneStarted {
        took: Duration,
    },
    Fault {
        part: Part,
        fault: Fault,
    },
}

impl Measure {
    /// What there is to measure in what the windows are told anyway.
    pub fn of(event: &Event) -> Option<Self> {
        let ms = |ms: u32| Duration::from_millis(ms.into());
        Some(match event {
            Event::State { state } => Self::State(*state),
            Event::Capturing { screen, microphone } => Self::Capturing { screen: *screen, microphone: *microphone },
            Event::ActionStarted { id, action, .. } => Self::ActionBegan { id: *id, kind: ActionKind::of(action) },
            Event::ActionFinished { id, outcome } => Self::ActionEnded { id: *id, end: ActionEnd::of(outcome) },
            Event::ConfirmationNeeded { risk, .. } => Self::Approval(*risk),
            Event::Inside { app, waiting: false } => Self::Inside(app.is_some()),
            Event::Transcribed { speech_ms, characters, took_ms } => {
                Self::Heard { speech: ms(*speech_ms), took: ms(*took_ms), characters: *characters }
            }
            _ => return None,
        })
    }
}

named! {
    /// What OpenTelemetry tells apart. Each can go to a receiver of its own.
    Signal {
        /// Each task, with what it consists of.
        Traces = "traces",
        /// Numbers, once a minute.
        Metrics = "metrics",
        /// Single events, such as something that went wrong.
        Logs = "logs",
    }
}

named! {
    /// FreeSky, or a part of the system that works for it.
    Who {
        FreeSky = "freesky",
        /// Draws the screen, and on Wayland takes FreeSky's clicks and keys.
        WindowServer = "window_server",
        AudioServer = "audio_server",
        /// Records the screen.
        ScreenCapture = "screen_capture",
        /// Says what controls there are.
        Accessibility = "accessibility",
    }
}

named! {
    /// What takes its time.
    Timed {
        Task = "task",
        Look = "look",
        Model = "model",
        Action = "action",
        MicrophoneStart = "microphone_start",
        Transcription = "transcription",
    }
}

named! {
    IncidentKind {
        /// FreeSky took processor time for nothing.
        BusyWhileIdle = "busy_while_idle",
        HeldWhileIdle = "held_while_idle",
        Fault = "fault",
    }
}

/// Shares are of one processor, so 1.0 is all of one, and more is possible.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ProcessUse {
    pub who: Who,
    pub now: Option<f32>,
    /// In the last hour.
    pub average: Option<f32>,
    /// The minute with the most.
    pub peak: Option<f32>,
    /// Bytes.
    pub memory: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Minute {
    pub freesky: Option<f32>,
    pub window_server: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Timing {
    pub what: Timed,
    pub count: u32,
    pub failed: u32,
    pub average_ms: u32,
    pub longest_ms: u32,
}

/// Something that went wrong, once or more often.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Incident {
    pub kind: IncidentKind,
    pub held: Option<Held>,
    pub part: Option<Part>,
    pub fault: Option<Fault>,
    /// What FreeSky had last done on the desktop.
    pub last_action: Option<ActionKind>,
    pub count: u32,
    /// The last time.
    pub minutes_ago: u32,
}

/// For the user, on a page of the settings. Since FreeSky was started, and an hour at most.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Diagnostics {
    /// FreeSky first.
    pub processes: Vec<ProcessUse>,
    /// The oldest first.
    pub minutes: Vec<Minute>,
    pub timings: Vec<Timing>,
    /// The latest first.
    pub incidents: Vec<Incident>,
}

/// Something about this that is not as the settings say.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Overruled {
    /// The environment decides how much goes to FreeSky's makers.
    pub usage: Option<config::UsageLevel>,
    /// The environment says where these of the user's own measurements go. Empty for nowhere.
    pub receivers: BTreeMap<Signal, String>,
    /// The environment says what the receivers want to see.
    pub token: bool,
}

/// Takes the measurements and passes them on as the settings say.
#[async_trait]
pub trait Telemetry: Send + Sync {
    /// At the start, and whenever the settings have changed. What a lower level does not allow is thrown
    /// away, also if it had been measured before.
    fn configure(&self, config: &config::Config);
    /// Never waits.
    fn record(&self, measure: Measure);
    fn overruled(&self) -> Overruled {
        Overruled::default()
    }
    /// Whether somebody takes these measurements at this address. The error is for the user.
    async fn test(&self, _signal: Signal, _endpoint: &str) -> Result<(), String> {
        Err("This build of FreeSky cannot export measurements.".into())
    }
    /// What the user's receivers want to see, a token or whole headers. The error is for the user, and then
    /// nothing has changed.
    fn authorize(&self, _token: Option<&str>) -> Result<(), String> {
        Ok(())
    }
    /// What there is to show now. Whoever asks is taken to be looking, and to ask again soon.
    async fn diagnostics(&self) -> Diagnostics {
        Diagnostics::default()
    }
    /// The last chance to pass something on. Does not take longer than a moment.
    async fn close(&self) {}
}

/// Measures nothing.
pub struct NoTelemetry;

#[async_trait]
impl Telemetry for NoTelemetry {
    fn configure(&self, _: &config::Config) {}
    fn record(&self, _: Measure) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ApiStyle;

    fn provider(id: &str, base_url: &str) -> Provider {
        let (id, base_url) = (id.into(), base_url.into());
        Provider { id, style: ApiStyle::Auto, base_url, key_env: None, keyless: false, account: None }
    }

    #[test]
    fn of_a_model_only_line_and_version_are_kept() {
        let known = |name: &str| {
            let model = Model::of(&ModelRef { model: name.into(), ..ModelRef::default() }, &[]);
            (model.family, model.version)
        };
        assert_eq!(known("claude-sonnet-5-6"), (Family::ClaudeSonnet, Some((5, Some(6)))));
        assert_eq!(known("anthropic/claude-haiku-4-5-20251001"), (Family::ClaudeHaiku, Some((4, Some(5)))));
        assert_eq!(known("gpt-6.1-terra"), (Family::Gpt, Some((6, Some(1)))));
        assert_eq!(known("gemini-3.5-flash-lite"), (Family::GeminiFlashLite, Some((3, Some(5)))));
        assert_eq!(known("gemini-4-neon"), (Family::Gemini, Some((4, None))));
        assert_eq!(known("claude-opus-5-20261001"), (Family::ClaudeOpus, Some((5, None))));
        assert_eq!(known("gpt-4o-2024-08-06"), (Family::Gpt, None));
        // Names people give: a tuned model, a private deployment, a path.
        assert_eq!(known("ft:gpt-6.1:acme-bank:payroll:x1"), (Family::Gpt, Some((6, Some(1)))));
        assert_eq!(known("acme-payroll-7"), (Family::Other, None));
        assert_eq!(known("/home/anna/models/secret"), (Family::Other, None));
    }

    #[test]
    fn a_public_model_is_known_on_its_first_day_and_a_private_one_never() {
        let name = |service, name: &str| ModelName::of(service, name).map(|name| name.as_str().to_string());
        for (service, new) in [
            (Service::OpenAi, "gpt-9-aurora-mini"),
            (Service::ChatGpt, "o7"),
            (Service::Anthropic, "claude-saga-8-20280101"),
            (Service::Gemini, "gemini-7.5-flash_exp"),
            (Service::OpenRouter, "new-maker/first-model-1.0"),
            (Service::OpenRouter, "new-maker/first-model-1.0:free"),
        ] {
            assert_eq!(name(service, new).as_deref(), Some(new));
        }
        assert_eq!(name(Service::Gemini, "models/Gemini-7").as_deref(), Some("gemini-7"));
        for (service, private) in [
            (Service::OpenAi, "ft:gpt-6.1:acme-bank:payroll:x1"),
            (Service::OpenAi, "davinci:ft-acme-bank-2023"),
            (Service::Gemini, "tunedModels/acme-payroll"),
            (Service::OpenRouter, "@preset/anna"),
            (Service::OpenRouter, "acme"),
            (Service::OpenRouter, "a/b/c"),
            (Service::Anthropic, "Anna's model"),
            (Service::Anthropic, ""),
            (Service::Own, "gpt-6.1-terra"),
            (Service::Ollama, "acme-payroll:latest"),
            (Service::LmStudio, "acme/payroll"),
        ] {
            assert_eq!(name(service, private), None, "{private}");
        }
        assert_eq!(name(Service::OpenAi, &"a".repeat(64)).map(|name| name.len()), Some(64));
        assert_eq!(name(Service::OpenAi, &"a".repeat(65)), None);

        let chosen = ModelRef { provider: "x".into(), model: "gpt-6.1-terra".into(), coordinates: None };
        let model = Model::of(&chosen, &[provider("x", "https://api.openai.com/v1")]);
        assert_eq!((model.family, model.version), (Family::Gpt, Some((6, Some(1)))));
        assert_eq!(format!("{:?}", model.name), r#"Some("gpt-6.1-terra")"#);
    }

    #[test]
    fn a_service_is_known_by_its_address_and_an_own_server_stays_unnamed() {
        assert_eq!(Service::of(&provider("Anna's", "https://api.anthropic.com/v1")), Service::Anthropic);
        assert_eq!(Service::of(&provider("openai", "https://ai.acme-bank.example/v1")), Service::Own);
        assert_eq!(Service::of(&provider("x", "https://api.openai.com.evil.example/v1")), Service::Own);
        assert_eq!(Service::of(&provider("x", "http://localhost:11434/v1")), Service::Ollama);
        assert_eq!(Service::of(&provider("x", "http://192.168.1.20:11434/v1")), Service::Own);
        let here = Model::of(&ModelRef::on_device(), &[]);
        assert_eq!((here.service.name(), here.name), ("on_device", None));
        let mut plan = provider("x", "https://chatgpt.com/backend-api");
        plan.account = Some(Account::Chatgpt);
        assert_eq!(Service::of(&plan), Service::ChatGpt);
    }

    #[test]
    fn every_name_is_a_plain_word() {
        fn check(names: impl IntoIterator<Item = &'static str>) {
            let mut seen = std::collections::HashSet::new();
            for name in names {
                assert!(name.chars().all(|c| c.is_ascii_lowercase() || c == '_'), "{name}");
                assert!(seen.insert(name), "{name} is there twice");
            }
        }
        check(Trigger::ALL.iter().map(|x| x.name()));
        check(TaskEnd::ALL.iter().map(|x| x.name()));
        check(ActionKind::ALL.iter().map(|x| x.name()));
        check(ActionEnd::ALL.iter().map(|x| x.name()));
        check(Part::ALL.iter().map(|x| x.name()));
        check(Fault::ALL.iter().map(|x| x.name()));
        check(Held::ALL.iter().map(|x| x.name()));
        check(Service::ALL.iter().map(|x| x.name()));
        check(Family::ALL.iter().map(|x| x.name()));
        check(Who::ALL.iter().map(|x| x.name()));
        check(Timed::ALL.iter().map(|x| x.name()));
        check(IncidentKind::ALL.iter().map(|x| x.name()));
    }
}
