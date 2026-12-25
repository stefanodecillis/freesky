import Foundation
import FreeSkyKit

/// Mirrors `crates/freesky-providers/src/presets.rs` verbatim.
public enum ProviderPreset: String, CaseIterable, Identifiable, Sendable {
    case openAI = "openai"
    case anthropic = "anthropic"
    case gemini = "gemini"
    case openRouter = "openrouter"
    case ollama = "ollama"
    case lmStudio = "lmstudio"
    case custom = "custom"

    public var id: String { rawValue }

    public var displayName: String {
        switch self {
        case .openAI: return "OpenAI"
        case .anthropic: return "Anthropic"
        case .gemini: return "Google Gemini"
        case .openRouter: return "OpenRouter"
        case .ollama: return "Ollama"
        case .lmStudio: return "LM Studio"
        case .custom: return "Custom"
        }
    }

    public var defaultProviderId: String { rawValue }

    public var defaultApiStyle: ApiStyle {
        switch self {
        case .openAI: return .openai
        case .anthropic: return .anthropic
        case .gemini: return .gemini
        case .openRouter, .ollama, .lmStudio, .custom: return .openaiChat
        }
    }

    public var defaultBaseUrl: String {
        switch self {
        case .openAI: return "https://api.openai.com/v1"
        case .anthropic: return "https://api.anthropic.com/v1"
        case .gemini: return "https://generativelanguage.googleapis.com/v1beta"
        case .openRouter: return "https://openrouter.ai/api/v1"
        case .ollama: return "http://localhost:11434/v1"
        case .lmStudio: return "http://localhost:1234/v1"
        case .custom: return ""
        }
    }

    public var defaultKeyless: Bool {
        switch self {
        case .ollama, .lmStudio: return true
        case .openAI, .anthropic, .gemini, .openRouter, .custom: return false
        }
    }

    public var keyUrl: String {
        switch self {
        case .openAI: return "https://platform.openai.com/api-keys"
        case .anthropic: return "https://console.anthropic.com/settings/keys"
        case .gemini: return "https://aistudio.google.com/apikey"
        case .openRouter: return "https://openrouter.ai/keys"
        case .ollama, .lmStudio, .custom: return ""
        }
    }

    public var suggestedModels: [String] {
        switch self {
        case .openAI:
            return ["gpt-6.1-terra", "gpt-6-luna", "gpt-6.3-astra"]
        case .anthropic:
            return ["claude-haiku-5-5", "claude-sonnet-5-6", "claude-opus-5-6"]
        case .gemini:
            return ["gemini-3.5-flash-lite", "gemini-3.8-flash", "gemini-4-neon"]
        case .openRouter:
            return [
                "anthropic/claude-sonnet-5-6",
                "openai/gpt-6.1-terra",
                "google/gemini-3.5-flash-lite",
                "qwen/qwen3-vl-235b-a22b-instruct",
            ]
        case .ollama:
            return ["qwen3-vl", "qwen2.5vl"]
        case .lmStudio:
            return ["qwen3-vl", "qwen2.5-vl"]
        case .custom:
            return []
        }
    }

    public var liveModels: [String] {
        switch self {
        case .openAI:
            return ["gpt-realtime-2.1", "gpt-realtime-2.1-mini"]
        case .gemini:
            return ["gemini-live-1", "gemini-4-live"]
        case .anthropic, .openRouter, .ollama, .lmStudio, .custom:
            return []
        }
    }

    public var transcriptionModels: [String] {
        switch self {
        case .openAI:
            return ["gpt-4o-mini-transcribe", "whisper-1"]
        case .anthropic, .gemini, .openRouter, .ollama, .lmStudio, .custom:
            return []
        }
    }

    public var suggestedModel: String {
        suggestedModels.first ?? ""
    }

    public static func matching(providerId: String) -> ProviderPreset? {
        ProviderPreset(rawValue: providerId.lowercased())
    }

    public static func displayName(for providerId: String) -> String {
        matching(providerId: providerId)?.displayName ?? providerId
    }
}
