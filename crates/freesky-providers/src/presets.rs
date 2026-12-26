//! Built-in provider presets for onboarding and configuration.

use freesky_api::config::ApiStyle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub style: ApiStyle,
    pub base_url: &'static str,
    pub keyless: bool,
    pub key_url: &'static str,
    /// For the agent: they see pictures and call tools.
    pub suggested_models: &'static [&'static str],
    pub live_models: &'static [&'static str],
    pub transcription_models: &'static [&'static str],
}

static PRESETS: &[Preset] = &[
    Preset {
        id: "anthropic",
        name: "Anthropic",
        style: ApiStyle::Anthropic,
        base_url: "https://api.anthropic.com/v1",
        keyless: false,
        key_url: "https://console.anthropic.com/settings/keys",
        suggested_models: &["claude-sonnet-5-6", "claude-opus-5-6", "claude-haiku-5-5"],
        live_models: &[],
        transcription_models: &[],
    },
    Preset {
        id: "openai",
        name: "OpenAI",
        style: ApiStyle::Openai,
        base_url: "https://api.openai.com/v1",
        keyless: false,
        key_url: "https://platform.openai.com/api-keys",
        suggested_models: &["gpt-6.1-terra", "gpt-6-luna", "gpt-6.3-astra"],
        live_models: &["gpt-realtime-2.1", "gpt-realtime-2.1-mini"],
        transcription_models: &["gpt-4o-mini-transcribe", "whisper-1"],
    },
    Preset {
        id: "gemini",
        name: "Google Gemini",
        style: ApiStyle::Gemini,
        base_url: "https://generativelanguage.googleapis.com/v1beta",
        keyless: false,
        key_url: "https://aistudio.google.com/apikey",
        suggested_models: &["gemini-3.5-flash-lite", "gemini-3.8-flash", "gemini-4-neon"],
        live_models: &["gemini-live-1", "gemini-4-live"],
        transcription_models: &["gemini-3-flash", "gemini-3.5-flash-lite"],
    },
    Preset {
        id: "openrouter",
        name: "OpenRouter",
        style: ApiStyle::OpenaiChat,
        base_url: "https://openrouter.ai/api/v1",
        keyless: false,
        key_url: "https://openrouter.ai/keys",
        suggested_models: &[
            "anthropic/claude-sonnet-5-6",
            "openai/gpt-6.1-terra",
            "google/gemini-3.5-flash-lite",
            "qwen/qwen3-vl-235b-a22b-instruct",
        ],
        live_models: &[],
        transcription_models: &[],
    },
    Preset {
        id: "ollama",
        name: "Ollama",
        style: ApiStyle::OpenaiChat,
        base_url: "http://localhost:11434/v1",
        keyless: true,
        key_url: "",
        suggested_models: &["qwen3-vl", "qwen2.5vl"],
        live_models: &[],
        transcription_models: &[],
    },
    Preset {
        id: "lmstudio",
        name: "LM Studio",
        style: ApiStyle::OpenaiChat,
        base_url: "http://localhost:1234/v1",
        keyless: true,
        key_url: "",
        suggested_models: &["qwen3-vl", "qwen2.5-vl"],
        live_models: &[],
        transcription_models: &[],
    },
    Preset {
        id: "custom",
        name: "Custom",
        style: ApiStyle::OpenaiChat,
        base_url: "",
        keyless: false,
        key_url: "",
        suggested_models: &[],
        live_models: &[],
        transcription_models: &[],
    },
];

pub fn presets() -> &'static [Preset] {
    PRESETS
}
