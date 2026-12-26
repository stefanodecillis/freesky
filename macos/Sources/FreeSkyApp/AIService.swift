import FreeSkyKit
import SwiftUI

/// What can be connected, as people know it. How it is done the core knows, see `connect.rs`.
public enum AIService: String, CaseIterable, Identifiable, Sendable {
    case chatGPT = "chatgpt"
    case claude = "anthropic"
    case gemini
    case openAI = "openai"
    case openRouter = "openrouter"
    case server
    case ollama
    case lmStudio = "lmstudio"

    public enum Way: Equatable, Sendable {
        case signIn
        case key
        /// It runs on this Mac.
        case local
        case address
    }

    public var id: String { rawValue }

    public var way: Way {
        switch self {
        case .chatGPT, .openRouter: .signIn
        case .claude, .gemini, .openAI: .key
        case .ollama, .lmStudio: .local
        case .server: .address
        }
    }

    public var name: String {
        switch self {
        case .chatGPT: "ChatGPT"
        case .claude: "Claude"
        case .gemini: "Gemini"
        case .openAI: "OpenAI"
        case .openRouter: "OpenRouter"
        case .ollama: "Ollama"
        case .lmStudio: "LM Studio"
        case .server: Strings.Connect.ownServer
        }
    }

    /// Where the owner gets a key.
    public var keyPage: URL? {
        switch self {
        case .claude: URL(string: "https://console.anthropic.com/settings/keys")
        case .gemini: URL(string: "https://aistudio.google.com/apikey")
        case .openAI: URL(string: "https://platform.openai.com/api-keys")
        case .chatGPT, .openRouter, .ollama, .lmStudio, .server: nil
        }
    }

    var symbol: String {
        switch self {
        case .chatGPT: "bubble.left.and.bubble.right.fill"
        case .claude: "asterisk"
        case .gemini: "sparkle"
        case .openAI: "circle.hexagongrid.fill"
        case .openRouter: "arrow.triangle.branch"
        case .ollama: "desktopcomputer"
        case .lmStudio: "cpu.fill"
        case .server: "server.rack"
        }
    }

    var tint: Color {
        switch self {
        case .chatGPT: Color(red: 0.06, green: 0.60, blue: 0.48)
        case .claude: Color(red: 0.83, green: 0.45, blue: 0.31)
        case .gemini: Color(red: 0.26, green: 0.48, blue: 0.94)
        case .openAI: Color(white: 0.22)
        case .openRouter: Color(red: 0.42, green: 0.36, blue: 0.86)
        case .ollama: Color(white: 0.45)
        case .lmStudio: Color(red: 0.30, green: 0.30, blue: 0.62)
        case .server: Color(red: 0.32, green: 0.42, blue: 0.52)
        }
    }

    private var address: String? {
        switch self {
        case .chatGPT, .openAI: "https://api.openai.com/v1"
        case .claude: "https://api.anthropic.com/v1"
        case .gemini: "https://generativelanguage.googleapis.com/v1beta"
        case .openRouter: "https://openrouter.ai/api/v1"
        case .ollama: "http://localhost:11434/v1"
        case .lmStudio: "http://localhost:1234/v1"
        case .server: nil
        }
    }

    /// Whatever is not reached at its maker's own address is a server, whatever it is called.
    public static func of(_ provider: Provider) -> AIService {
        if provider.account == .chatgpt { return .chatGPT }
        return allCases.first { $0 != .chatGPT && $0.address == provider.baseUrl } ?? .server
    }

    /// Any number of servers, but each service once.
    public static func offered(besides providers: [Provider]) -> [AIService] {
        let connected = Set(providers.map(of))
        return allCases.filter { $0 == .server || !connected.contains($0) }
    }
}

extension Provider {
    /// The name of the service, or what the owner's server is called.
    var displayName: String {
        let service = AIService.of(self)
        return service == .server ? id : service.name
    }

    var host: String {
        guard let url = URLComponents(string: baseUrl), let host = url.host else { return baseUrl }
        return url.port.map { "\(host):\($0)" } ?? host
    }
}

/// What a provider offers, as far as it is known.
public enum ModelList: Equatable, Sendable {
    case loading
    case known([ModelInfo])
    case failed(String)

    var models: [ModelInfo] {
        if case .known(let models) = self { models } else { [] }
    }
}

/// The list from which a model is chosen, over everything that is connected.
public struct ModelMenu: Equatable, Sendable {
    public struct Choice: Equatable, Hashable, Identifiable, Sendable {
        public let provider: String
        public let model: String
        public let name: String
        public var id: String { "\(provider)/\(model)" }
    }

    public struct Group: Equatable, Identifiable, Sendable {
        public let title: String
        public let choices: [Choice]
        public var id: String { title }
    }

    /// Shown at once. The others are one step further in.
    public let recommended: [Choice]
    public let groups: [Group]
    public let chosen: Choice?
    public let isLoading: Bool

    public init(_ purpose: Purpose, config: Config, lists: [String: ModelList]) {
        let several = config.providers.count > 1
        func choice(_ model: ModelInfo, of provider: Provider) -> Choice {
            Choice(
                provider: provider.id, model: model.id,
                name: several ? "\(model.name) (\(provider.displayName))" : model.name
            )
        }
        var (recommended, groups) = ([Choice](), [Group]())
        for provider in config.providers {
            let models = (lists[provider.id]?.models ?? []).filter { $0.purposes.contains(purpose) }
            recommended += models.filter { $0.recommended.contains(purpose) }.map { choice($0, of: provider) }
            var families: [String] = []
            for model in models where !families.contains(model.family) { families.append(model.family) }
            groups += families.map { family in
                Group(
                    title: several ? "\(family) (\(provider.displayName))" : family,
                    choices: models.filter { $0.family == family }.map { choice($0, of: provider) }
                )
            }
        }
        self.recommended = recommended
        self.groups = groups
        isLoading = config.providers.contains { lists[$0.id] == .loading }

        let ref = switch purpose {
        case .tasks: Optional(config.agent)
        case .voice: config.live
        case .listening: config.transcriber
        }
        // Whoever has typed a name in knows more than the list.
        chosen = ref.flatMap { ref in
            guard !ref.model.isEmpty else { return nil }
            let known = groups.lazy.flatMap(\.choices).first { $0.provider == ref.provider && $0.model == ref.model }
            return known ?? Choice(provider: ref.provider, model: ref.model, name: ref.model)
        }
    }
}
