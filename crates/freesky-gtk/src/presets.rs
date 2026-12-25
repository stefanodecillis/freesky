//! Built-in provider presets and model name suggestions.

use freesky_api::config::{ApiStyle, Provider};

#[derive(Debug, Clone, Copy)]
pub struct ProviderPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub style: ApiStyle,
    pub base_url: &'static str,
    pub keyless: bool,
    pub default_agent_model: &'static str,
    pub agent_models: &'static [&'static str],
    pub voice_models: &'static [&'static str],
    pub transcription_models: &'static [&'static str],
}

pub const PRESETS: &[ProviderPreset] = &[
    ProviderPreset {
        id: "anthropic",
        label: "Anthropic",
        style: ApiStyle::Anthropic,
        base_url: "https://api.anthropic.com/v1",
        keyless: false,
        default_agent_model: "claude-sonnet-5-6",
        agent_models: &["claude-sonnet-5-6", "claude-haiku-5-5"],
        voice_models: &[],
        transcription_models: &[],
    },
    ProviderPreset {
        id: "openai",
        label: "OpenAI",
        style: ApiStyle::Openai,
        base_url: "https://api.openai.com/v1",
        keyless: false,
        default_agent_model: "gpt-6.1-terra",
        agent_models: &["gpt-6.1-terra", "gpt-5.2"],
        voice_models: &["gpt-realtime-2.1"],
        transcription_models: &["gpt-4o-mini-transcribe", "whisper-1"],
    },
    ProviderPreset {
        id: "gemini",
        label: "Google Gemini",
        style: ApiStyle::Gemini,
        base_url: "https://generativelanguage.googleapis.com/v1beta",
        keyless: false,
        default_agent_model: "gemini-3.5-flash-lite",
        agent_models: &["gemini-3.5-flash-lite", "gemini-4-neon"],
        voice_models: &["gemini-live-2.5-flash"],
        transcription_models: &["gemini-3.5-flash-lite"],
    },
    ProviderPreset {
        id: "openrouter",
        label: "OpenRouter",
        style: ApiStyle::OpenaiChat,
        base_url: "https://openrouter.ai/api/v1",
        keyless: false,
        default_agent_model: "anthropic/claude-sonnet-5-6",
        agent_models: &["anthropic/claude-sonnet-5-6", "google/gemini-3.5-flash-lite", "openai/gpt-6.1-terra"],
        voice_models: &[],
        transcription_models: &[],
    },
    ProviderPreset {
        id: "ollama",
        label: "Ollama (local)",
        style: ApiStyle::OpenaiChat,
        base_url: "http://127.0.0.1:11434/v1",
        keyless: true,
        default_agent_model: "qwen3-vl:8b",
        agent_models: &["qwen3-vl:8b", "llama3.2-vision:11b"],
        voice_models: &[],
        transcription_models: &["whisper-large-v3"],
    },
    ProviderPreset {
        id: "lmstudio",
        label: "LM Studio (local)",
        style: ApiStyle::OpenaiChat,
        base_url: "http://127.0.0.1:1234/v1",
        keyless: true,
        default_agent_model: "qwen2.5-vl-7b",
        agent_models: &["qwen2.5-vl-7b"],
        voice_models: &[],
        transcription_models: &[],
    },
];

impl ProviderPreset {
    pub fn to_provider(self) -> Provider {
        Provider {
            id: self.id.to_string(),
            style: self.style,
            base_url: self.base_url.to_string(),
            key_env: None,
            keyless: self.keyless,
        }
    }
}

pub fn preset_for_id(id: &str) -> Option<&'static ProviderPreset> {
    PRESETS.iter().find(|p| p.id == id)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelRole {
    Agent,
    Voice,
    Transcription,
}

pub fn suggestions_for(provider: Option<&Provider>, role: ModelRole) -> Vec<&'static str> {
    if let Some(p) = provider {
        if let Some(preset) = preset_for_id(&p.id) {
            let list = match role {
                ModelRole::Agent => preset.agent_models,
                ModelRole::Voice => preset.voice_models,
                ModelRole::Transcription => preset.transcription_models,
            };
            if !list.is_empty() {
                return list.to_vec();
            }
        }
        return match (p.style, role) {
            (ApiStyle::Anthropic, ModelRole::Agent) => vec!["claude-sonnet-5-6", "claude-haiku-5-5"],
            (ApiStyle::Openai, ModelRole::Agent) => vec!["gpt-6.1-terra"],
            (ApiStyle::Openai, ModelRole::Voice) => vec!["gpt-realtime-2.1"],
            (ApiStyle::Openai, ModelRole::Transcription) => vec!["gpt-4o-mini-transcribe", "whisper-1"],
            (ApiStyle::Gemini, ModelRole::Agent) => vec!["gemini-3.5-flash-lite", "gemini-4-neon"],
            (ApiStyle::Gemini, ModelRole::Voice) => vec!["gemini-live-2.5-flash"],
            (ApiStyle::OpenaiChat, ModelRole::Agent) => vec!["qwen3-vl:8b", "anthropic/claude-sonnet-5-6"],
            (_, ModelRole::Transcription) => vec!["whisper-large-v3"],
            _ => vec![],
        };
    }
    vec![]
}
