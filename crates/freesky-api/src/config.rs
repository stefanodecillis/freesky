//! User settings, stored as TOML. Every field has a default, unknown fields are
//! ignored, and keys are never stored here.

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{IntoDeserializer, value},
};

use crate::{action::Risk, model::CoordinateSpace, telemetry::Signal};

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub general: General,
    pub control: Control,
    pub voice: Voice,
    pub privacy: Privacy,
    pub memory: Memory,
    pub safety: Safety,
    pub lab: Lab,
    pub telemetry: Telemetry,
    pub updates: Updates,
    /// The model that sees the screen and acts.
    pub agent: ModelRef,
    /// The model that talks, if replies are spoken.
    pub live: Option<ModelRef>,
    /// Writes down what the user says to the agent. Without one, the live model listens silently. It can be
    /// [`ModelRef::on_device`].
    pub transcriber: Option<ModelRef>,
    pub providers: Vec<Provider>,
}

/// A newer version may offer more to choose from. Whoever goes back from it loses this choice, and not all settings.
/// Not for what protects the user: there a word that is not known has to be noticed.
fn known_or_default<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(deserializer: D) -> Result<T, D::Error> {
    let word: value::StringDeserializer<value::Error> = String::deserialize(deserializer)?.into_deserializer();
    Ok(T::deserialize(word).unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    /// `ctrl+space` form, names from [`crate::platform::KEY_NAMES`].
    pub shortcut: String,
    pub stop_shortcut: String,
    /// Turns the microphone off and on again while the bar is open.
    pub mute_shortcut: String,
    pub custom_instructions: String,
    pub launch_at_login: bool,
    pub onboarded: bool,
    /// Moves above the bar while the agent works.
    #[serde(deserialize_with = "known_or_default")]
    pub working_animation: WorkingAnimation,
}

impl Default for General {
    fn default() -> Self {
        Self {
            // On Linux: GNOME keeps super+shift+space and ctrl+alt+escape for itself.
            shortcut: if cfg!(target_os = "macos") { "ctrl+space" } else { "super+alt+space" }.into(),
            stop_shortcut: if cfg!(target_os = "macos") { "ctrl+alt+escape" } else { "super+alt+escape" }.into(),
            mute_shortcut: if cfg!(target_os = "macos") { "alt+shift+space" } else { "super+alt+shift+space" }.into(),
            custom_instructions: String::new(),
            launch_at_login: false,
            onboarded: false,
            working_animation: WorkingAnimation::default(),
        }
    }
}

/// Drawn by `freesky-motion`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkingAnimation {
    #[default]
    Cloud,
    Globe,
    Crystal,
    Eye,
    Orb,
}

impl WorkingAnimation {
    /// In the order in which they are offered.
    pub const ALL: [Self; 5] = [Self::Cloud, Self::Globe, Self::Crystal, Self::Eye, Self::Orb];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionSpeed {
    Deliberate,
    #[default]
    Balanced,
    Fast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelSpeed {
    #[default]
    Default,
    /// Least reasoning and the provider's priority tier, where there is one.
    Fastest,
}

impl ModelSpeed {
    pub fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Fastest => "fastest",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Control {
    #[serde(deserialize_with = "known_or_default")]
    pub action_speed: ActionSpeed,
    #[serde(deserialize_with = "known_or_default")]
    pub model_speed: ModelSpeed,
    /// Leave the keyboard in FreeSky while the agent works. There is one keyboard focus, so
    /// the agent then has to click into a field before it can type.
    pub keep_focus: bool,
    /// Seconds without manual input before the agent continues. `None` waits for Resume,
    /// and is written as 0, because TOML would leave it out and the default would return.
    #[serde(with = "zero_is_none")]
    pub resume_after_secs: Option<u32>,
    /// A task that needs more model turns than this stops and asks.
    pub max_turns: u32,
    /// Tasks may take as long as they need: `max_turns` does not count, the agent writes down what it
    /// finds, and the computer stays awake.
    pub long_tasks: bool,
}

mod zero_is_none {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(value: &Option<u32>, to: S) -> Result<S::Ok, S::Error> {
        value.unwrap_or(0).serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<u32>, D::Error> {
        Ok(Option::<u32>::deserialize(from)?.filter(|secs| *secs > 0))
    }
}

impl Default for Control {
    fn default() -> Self {
        Self {
            action_speed: ActionSpeed::default(),
            model_speed: ModelSpeed::default(),
            keep_focus: false,
            resume_after_secs: Some(3),
            max_turns: 100,
            long_tasks: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Voice {
    /// Listen as soon as the panel opens.
    pub listen_on_open: bool,
    /// Answers, questions and requests for approval are spoken by the live model, and the user can
    /// answer them by voice. Otherwise FreeSky only listens.
    pub replies_aloud: bool,
    pub voice: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Privacy {
    /// App ids that are never captured, and never typed into.
    pub excluded_apps: Vec<String>,
}

impl Default for Privacy {
    fn default() -> Self {
        // Password managers, under the names each system knows them by.
        let excluded: &[&str] = if cfg!(target_os = "macos") {
            &["com.1password.1password", "com.apple.Passwords", "com.bitwarden.desktop", "org.keepassxc.keepassxc"]
        } else {
            &[
                "1password",
                "com.onepassword.OnePassword",
                "bitwarden",
                "com.bitwarden.desktop",
                "org.keepassxc.KeePassXC",
                "org.gnome.seahorse.Application",
                "org.gnome.World.Secrets",
                "org.kde.kwalletmanager",
            ]
        };
        Self { excluded_apps: excluded.iter().map(|id| id.to_string()).collect() }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// The agent is told what is kept about the user, and may keep something itself. The entries are
    /// not here, see [`crate::protocol::MemoryEntry`].
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Allow,
    /// Go ahead if the user has asked for exactly this, and ask them otherwise.
    Automatic,
    Confirm,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Safety {
    pub communicate: Decision,
    pub agree: Decision,
    pub delete: Decision,
    pub purchase: Decision,
    pub credential: Decision,
    pub security: Decision,
    pub privileged: Decision,
    /// Ask before clicking a control whose name cannot be read.
    pub confirm_unknown_targets: bool,
}

impl Default for Safety {
    fn default() -> Self {
        Self {
            communicate: Decision::Automatic,
            agree: Decision::Automatic,
            delete: Decision::Automatic,
            purchase: Decision::Automatic,
            credential: Decision::Deny,
            security: Decision::Automatic,
            privileged: Decision::Deny,
            confirm_unknown_targets: false,
        }
    }
}

impl Safety {
    pub fn decide(&self, risk: Risk) -> Decision {
        match risk {
            Risk::Observe | Risk::Navigate | Risk::Edit => Decision::Allow,
            Risk::Communicate => self.communicate,
            Risk::Agree => self.agree,
            Risk::Delete => self.delete,
            Risk::Purchase => self.purchase,
            Risk::Credential => self.credential,
            Risk::Security => self.security,
            Risk::Privileged => self.privileged,
        }
    }
}

/// What is still being tried out. Everything in here is off until the user switches it on.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Lab {
    /// The agent may work inside one application, behind what the user does, see
    /// [`crate::platform::Platform::work_inside`].
    pub inside_apps: bool,
    /// Read visible windows as structured text instead of sending a screenshot on every step,
    /// falling back to screenshots automatically or on request.
    pub text_first: bool,
}

/// How much goes to FreeSky's makers. What that is, `docs/telemetry.md` says for each level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageLevel {
    Off,
    /// How tasks end, which model did them, and how fast it answered.
    #[default]
    Minimal,
    /// Also what FreeSky costs the computer, where the time goes, and what goes wrong.
    Full,
}

impl UsageLevel {
    /// In the order in which they are offered.
    pub const ALL: [Self; 3] = [Self::Off, Self::Minimal, Self::Full];

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Minimal => "minimal",
            Self::Full => "full",
        }
    }
}

/// Numbers about FreeSky itself, see [`crate::telemetry`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Telemetry {
    /// For FreeSky's makers.
    pub usage: UsageLevel,
    /// For the user: the last few days in a file on this computer.
    pub keep: bool,
    /// For the user: where OpenTelemetry goes.
    pub receivers: Receivers,
    /// The credential store has an access token for the receivers. The core sets this. Without it nobody looks
    /// there, because macOS may ask for a password then.
    pub has_token: bool,
}

impl Default for Telemetry {
    fn default() -> Self {
        Self { usage: UsageLevel::default(), keep: true, receivers: Receivers::default(), has_token: false }
    }
}

/// How new versions of FreeSky get here. `docs/releasing.md` says where they come from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Updates {
    /// FreeSky looks for a new version, gets it and puts it in place by itself, while nobody is using it.
    /// Otherwise only when the user asks for it.
    pub automatic: bool,
    #[serde(deserialize_with = "known_or_default")]
    pub channel: UpdateChannel,
}

impl Default for Updates {
    fn default() -> Self {
        Self { automatic: true, channel: UpdateChannel::default() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    #[default]
    Stable,
    /// Every day on which something has changed.
    Nightly,
}

/// An address for each signal, as people write it. Empty for none.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Receivers {
    pub traces: String,
    pub metrics: String,
    pub logs: String,
}

impl Receivers {
    pub fn of(&self, signal: Signal) -> &str {
        match signal {
            Signal::Traces => &self.traces,
            Signal::Metrics => &self.metrics,
            Signal::Logs => &self.logs,
        }
    }

    pub fn set(&mut self, signal: Signal, address: String) {
        *match signal {
            Signal::Traces => &mut self.traces,
            Signal::Metrics => &mut self.metrics,
            Signal::Logs => &mut self.logs,
        } = address;
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModelRef {
    /// [`Provider::id`].
    pub provider: String,
    pub model: String,
    /// Overrides the guess made from the model's name.
    pub coordinates: Option<CoordinateSpace>,
}

impl ModelRef {
    /// Stands where a provider would, if this computer itself listens. No provider can have this name.
    pub const ON_DEVICE: &'static str = "on_device";

    /// See [`crate::speech`]. There is only one, so nobody looks at its name.
    pub fn on_device() -> Self {
        Self { provider: Self::ON_DEVICE.into(), model: "granite-speech-5.0".into(), coordinates: None }
    }

    pub fn is_on_device(&self) -> bool {
        self.provider == Self::ON_DEVICE
    }
}

/// The wire format, not the company: a proxy or local server picks the one it speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiStyle {
    /// `/chat/completions`: OpenRouter, Ollama, LM Studio, vLLM and most others.
    OpenaiChat,
    /// `/responses`, plus `/realtime` for live voice.
    Openai,
    Anthropic,
    /// `generateContent`, plus the Live API for live voice.
    Gemini,
    /// A server that passes every maker's models on, each in that maker's own format, such as
    /// a server in front of many makers. Which one, the name of the model tells.
    Auto,
}

/// Who is signed in, instead of a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Account {
    /// The user's ChatGPT plan pays for the requests.
    Chatgpt,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Provider {
    /// Chosen by the user, unique, and the name of its key in the credential store.
    pub id: String,
    pub style: ApiStyle,
    /// Up to and including the version segment, without a trailing slash.
    pub base_url: String,
    /// Read the key from this environment variable instead of the credential store.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_env: Option<String>,
    /// Local servers usually need no key.
    #[serde(default)]
    pub keyless: bool,
    /// What the credential store holds under [`Self::id`] is a sign-in, not a key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Account>,
}
