import Foundation

public enum CoordinateSpace: String, Codable, Equatable, Hashable, CaseIterable, Sendable {
    case pixels
    case normalized1000
}

public struct Usage: Codable, Equatable, Hashable, Sendable {
    public var inputTokens: UInt64
    public var cachedInputTokens: UInt64
    public var outputTokens: UInt64

    public init(inputTokens: UInt64 = 0, cachedInputTokens: UInt64 = 0, outputTokens: UInt64 = 0) {
        self.inputTokens = inputTokens
        self.cachedInputTokens = cachedInputTokens
        self.outputTokens = outputTokens
    }

    private enum CodingKeys: String, CodingKey {
        case inputTokens = "input_tokens"
        case cachedInputTokens = "cached_input_tokens"
        case outputTokens = "output_tokens"
    }
}

public enum ActionSpeed: String, Codable, Equatable, Hashable, CaseIterable, Sendable {
    case deliberate
    case balanced
    case fast
}

public enum ModelSpeed: String, Codable, Equatable, Hashable, CaseIterable, Sendable {
    case `default`
    case fastest
}

public enum Decision: String, Codable, Equatable, Hashable, CaseIterable, Sendable {
    case allow
    /// Go ahead if the user has asked for exactly this, and ask them otherwise.
    case automatic
    case confirm
    case deny
}

public enum ApiStyle: String, Codable, Equatable, Hashable, CaseIterable, Sendable {
    case openaiChat = "openai_chat"
    case openai
    case anthropic
    case gemini
    /// A server that passes every maker's models on, each in that maker's own format.
    case auto
}

/// What moves above the bar while the agent works, in the order in which it is offered.
public enum WorkingAnimation: String, Codable, Equatable, Hashable, CaseIterable, Sendable {
    case cloud
    case globe
    case crystal
    case eye
    case orb
}

public struct General: Codable, Equatable, Hashable, Sendable {
    public var shortcut: String
    public var stopShortcut: String
    /// Turns the microphone off and on again while the bar is open.
    public var muteShortcut: String
    public var customInstructions: String
    public var launchAtLogin: Bool
    public var onboarded: Bool
    public var workingAnimation: WorkingAnimation

    public init(
        shortcut: String = "ctrl+space",
        stopShortcut: String = "ctrl+alt+escape",
        muteShortcut: String = "alt+shift+space",
        customInstructions: String = "",
        launchAtLogin: Bool = false,
        onboarded: Bool = false,
        workingAnimation: WorkingAnimation = .cloud
    ) {
        self.shortcut = shortcut
        self.stopShortcut = stopShortcut
        self.muteShortcut = muteShortcut
        self.customInstructions = customInstructions
        self.launchAtLogin = launchAtLogin
        self.onboarded = onboarded
        self.workingAnimation = workingAnimation
    }

    private enum CodingKeys: String, CodingKey {
        case shortcut
        case stopShortcut = "stop_shortcut"
        case muteShortcut = "mute_shortcut"
        case customInstructions = "custom_instructions"
        case launchAtLogin = "launch_at_login"
        case onboarded
        case workingAnimation = "working_animation"
    }

    public init(from decoder: Decoder) throws {
        let defaults = General()
        let container = try decoder.container(keyedBy: CodingKeys.self)
        shortcut = try container.decodeIfPresent(String.self, forKey: .shortcut) ?? defaults.shortcut
        stopShortcut = try container.decodeIfPresent(String.self, forKey: .stopShortcut) ?? defaults.stopShortcut
        muteShortcut = try container.decodeIfPresent(String.self, forKey: .muteShortcut) ?? defaults.muteShortcut
        customInstructions =
            try container.decodeIfPresent(String.self, forKey: .customInstructions) ?? defaults.customInstructions
        launchAtLogin = try container.decodeIfPresent(Bool.self, forKey: .launchAtLogin) ?? defaults.launchAtLogin
        onboarded = try container.decodeIfPresent(Bool.self, forKey: .onboarded) ?? defaults.onboarded
        workingAnimation =
            try container.decodeIfPresent(WorkingAnimation.self, forKey: .workingAnimation) ?? defaults.workingAnimation
    }
}

public struct Control: Codable, Equatable, Hashable, Sendable {
    public var actionSpeed: ActionSpeed
    public var modelSpeed: ModelSpeed
    public var keepFocus: Bool
    public var resumeAfterSecs: UInt32?
    public var maxTurns: UInt32
    /// Tasks go on past `maxTurns`, and the Mac stays awake meanwhile.
    public var longTasks: Bool

    public init(
        actionSpeed: ActionSpeed = .balanced,
        modelSpeed: ModelSpeed = .default,
        keepFocus: Bool = false,
        resumeAfterSecs: UInt32? = 3,
        maxTurns: UInt32 = 100,
        longTasks: Bool = false
    ) {
        self.actionSpeed = actionSpeed
        self.modelSpeed = modelSpeed
        self.keepFocus = keepFocus
        // Both 0 and nil represent "never resume automatically".
        self.resumeAfterSecs = (resumeAfterSecs == 0) ? nil : resumeAfterSecs
        self.maxTurns = maxTurns
        self.longTasks = longTasks
    }

    private enum CodingKeys: String, CodingKey {
        case actionSpeed = "action_speed"
        case modelSpeed = "model_speed"
        case keepFocus = "keep_focus"
        case resumeAfterSecs = "resume_after_secs"
        case maxTurns = "max_turns"
        case longTasks = "long_tasks"
    }

    public init(from decoder: Decoder) throws {
        let defaults = Control()
        let container = try decoder.container(keyedBy: CodingKeys.self)
        actionSpeed = try container.decodeIfPresent(ActionSpeed.self, forKey: .actionSpeed) ?? defaults.actionSpeed
        modelSpeed = try container.decodeIfPresent(ModelSpeed.self, forKey: .modelSpeed) ?? defaults.modelSpeed
        keepFocus = try container.decodeIfPresent(Bool.self, forKey: .keepFocus) ?? defaults.keepFocus
        if container.contains(.resumeAfterSecs) {
            let decoded = try container.decodeIfPresent(UInt32.self, forKey: .resumeAfterSecs)
            resumeAfterSecs = (decoded == 0) ? nil : decoded
        } else {
            resumeAfterSecs = defaults.resumeAfterSecs
        }
        maxTurns = try container.decodeIfPresent(UInt32.self, forKey: .maxTurns) ?? defaults.maxTurns
        longTasks = try container.decodeIfPresent(Bool.self, forKey: .longTasks) ?? defaults.longTasks
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(actionSpeed, forKey: .actionSpeed)
        try container.encode(modelSpeed, forKey: .modelSpeed)
        try container.encode(keepFocus, forKey: .keepFocus)
        // Write 0 rather than null because TOML cannot store null.
        try container.encode(resumeAfterSecs ?? 0, forKey: .resumeAfterSecs)
        try container.encode(maxTurns, forKey: .maxTurns)
        try container.encode(longTasks, forKey: .longTasks)
    }
}

public struct Voice: Codable, Equatable, Hashable, Sendable {
    public var listenOnOpen: Bool
    /// Answers, questions and requests for approval are spoken, and can be answered by voice.
    public var repliesAloud: Bool
    public var voice: String?

    public init(listenOnOpen: Bool = false, repliesAloud: Bool = false, voice: String? = nil) {
        self.listenOnOpen = listenOnOpen
        self.repliesAloud = repliesAloud
        self.voice = voice
    }

    private enum CodingKeys: String, CodingKey {
        case listenOnOpen = "listen_on_open"
        case repliesAloud = "replies_aloud"
        case voice
    }

    public init(from decoder: Decoder) throws {
        let defaults = Voice()
        let container = try decoder.container(keyedBy: CodingKeys.self)
        listenOnOpen = try container.decodeIfPresent(Bool.self, forKey: .listenOnOpen) ?? defaults.listenOnOpen
        repliesAloud = try container.decodeIfPresent(Bool.self, forKey: .repliesAloud) ?? defaults.repliesAloud
        voice = try container.decodeIfPresent(String.self, forKey: .voice)
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(listenOnOpen, forKey: .listenOnOpen)
        try container.encode(repliesAloud, forKey: .repliesAloud)
        try container.encode(voice, forKey: .voice)
    }
}

public struct Privacy: Codable, Equatable, Hashable, Sendable {
    /// Matches `Privacy::default()` for `cfg!(target_os = "macos")` in `crates/freesky-api/src/config.rs`.
    public static let defaultExcludedApps: [String] = [
        "com.1password.1password",
        "com.apple.Passwords",
        "com.bitwarden.desktop",
        "org.keepassxc.keepassxc",
    ]

    public var excludedApps: [String]

    public init(excludedApps: [String] = Privacy.defaultExcludedApps) {
        self.excludedApps = excludedApps
    }

    private enum CodingKeys: String, CodingKey {
        case excludedApps = "excluded_apps"
    }

    public init(from decoder: Decoder) throws {
        let defaults = Privacy()
        let container = try decoder.container(keyedBy: CodingKeys.self)
        excludedApps = try container.decodeIfPresent([String].self, forKey: .excludedApps) ?? defaults.excludedApps
    }
}

public struct Memory: Codable, Equatable, Hashable, Sendable {
    /// The agent is told what is kept about the owner, and may keep something itself.
    public var enabled: Bool

    public init(enabled: Bool = false) {
        self.enabled = enabled
    }

    private enum CodingKeys: String, CodingKey {
        case enabled
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        enabled = try container.decodeIfPresent(Bool.self, forKey: .enabled) ?? Memory().enabled
    }
}

public struct Safety: Codable, Equatable, Hashable, Sendable {
    public var communicate: Decision
    public var agree: Decision
    public var delete: Decision
    public var purchase: Decision
    public var credential: Decision
    public var security: Decision
    public var privileged: Decision
    public var confirmUnknownTargets: Bool

    public init(
        communicate: Decision = .automatic,
        agree: Decision = .automatic,
        delete: Decision = .automatic,
        purchase: Decision = .automatic,
        credential: Decision = .deny,
        security: Decision = .automatic,
        privileged: Decision = .deny,
        confirmUnknownTargets: Bool = false
    ) {
        self.communicate = communicate
        self.agree = agree
        self.delete = delete
        self.purchase = purchase
        self.credential = credential
        self.security = security
        self.privileged = privileged
        self.confirmUnknownTargets = confirmUnknownTargets
    }

    private enum CodingKeys: String, CodingKey {
        case communicate
        case agree
        case delete
        case purchase
        case credential
        case security
        case privileged
        case confirmUnknownTargets = "confirm_unknown_targets"
    }

    public init(from decoder: Decoder) throws {
        let defaults = Safety()
        let container = try decoder.container(keyedBy: CodingKeys.self)
        communicate = try container.decodeIfPresent(Decision.self, forKey: .communicate) ?? defaults.communicate
        agree = try container.decodeIfPresent(Decision.self, forKey: .agree) ?? defaults.agree
        delete = try container.decodeIfPresent(Decision.self, forKey: .delete) ?? defaults.delete
        purchase = try container.decodeIfPresent(Decision.self, forKey: .purchase) ?? defaults.purchase
        credential = try container.decodeIfPresent(Decision.self, forKey: .credential) ?? defaults.credential
        security = try container.decodeIfPresent(Decision.self, forKey: .security) ?? defaults.security
        privileged = try container.decodeIfPresent(Decision.self, forKey: .privileged) ?? defaults.privileged
        confirmUnknownTargets =
            try container.decodeIfPresent(Bool.self, forKey: .confirmUnknownTargets) ?? defaults.confirmUnknownTargets
    }

    public func decide(_ risk: Risk) -> Decision {
        switch risk {
        case .observe, .navigate, .edit:
            return .allow
        case .communicate:
            return communicate
        case .agree:
            return agree
        case .delete:
            return delete
        case .purchase:
            return purchase
        case .credential:
            return credential
        case .security:
            return security
        case .privileged:
            return privileged
        }
    }
}

/// What is still being tried out. Everything in here is off until the user switches it on.
public struct Lab: Codable, Equatable, Hashable, Sendable {
    /// The agent may work inside one application, behind what the user does.
    public var insideApps: Bool
    /// The agent reads visible windows as structured text before taking screenshots.
    public var textFirst: Bool

    public init(insideApps: Bool = false, textFirst: Bool = false) {
        self.insideApps = insideApps
        self.textFirst = textFirst
    }

    private enum CodingKeys: String, CodingKey {
        case insideApps = "inside_apps"
        case textFirst = "text_first"
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        insideApps = try container.decodeIfPresent(Bool.self, forKey: .insideApps) ?? false
        textFirst = try container.decodeIfPresent(Bool.self, forKey: .textFirst) ?? false
    }
}

public enum UpdateChannel: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case stable
    /// Every day on which something has changed.
    case nightly
}

/// How new versions of FreeSky get here.
public struct Updates: Codable, Equatable, Hashable, Sendable {
    /// FreeSky looks for a new version, gets it and puts it in place by itself, while nobody is using it.
    public var automatic: Bool
    public var channel: UpdateChannel

    public init(automatic: Bool = true, channel: UpdateChannel = .stable) {
        self.automatic = automatic
        self.channel = channel
    }

    private enum CodingKeys: String, CodingKey {
        case automatic
        case channel
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        automatic = try container.decodeIfPresent(Bool.self, forKey: .automatic) ?? true
        channel = try container.decodeIfPresent(UpdateChannel.self, forKey: .channel) ?? .stable
    }
}

/// How much goes to FreeSky's makers.
public enum UsageLevel: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case off
    case minimal
    case full
}

/// Numbers about FreeSky itself. What they are, `docs/telemetry.md` says.
public struct Telemetry: Codable, Equatable, Hashable, Sendable {
    /// For FreeSky's makers.
    public var usage: UsageLevel
    /// For the owner: the last few days in a file on this Mac.
    public var keep: Bool
    /// For the owner: receivers for OpenTelemetry.
    public var receivers: Receivers
    /// Whether an access token for them is in the Keychain. Only the core sets this.
    public var hasToken: Bool

    public init(
        usage: UsageLevel = .minimal, keep: Bool = true, receivers: Receivers = Receivers(), hasToken: Bool = false
    ) {
        self.usage = usage
        self.keep = keep
        self.receivers = receivers
        self.hasToken = hasToken
    }

    private enum CodingKeys: String, CodingKey {
        case usage
        case keep
        case receivers
        case hasToken = "has_token"
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let defaults = Telemetry()
        usage = try container.decodeIfPresent(UsageLevel.self, forKey: .usage) ?? defaults.usage
        keep = try container.decodeIfPresent(Bool.self, forKey: .keep) ?? defaults.keep
        receivers = try container.decodeIfPresent(Receivers.self, forKey: .receivers) ?? defaults.receivers
        hasToken = try container.decodeIfPresent(Bool.self, forKey: .hasToken) ?? defaults.hasToken
    }
}

/// Where each signal goes. Empty for nowhere.
public struct Receivers: Codable, Equatable, Hashable, Sendable {
    public var traces: String
    public var metrics: String
    public var logs: String

    public init(traces: String = "", metrics: String = "", logs: String = "") {
        self.traces = traces
        self.metrics = metrics
        self.logs = logs
    }

    private enum CodingKeys: String, CodingKey {
        case traces
        case metrics
        case logs
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        traces = try container.decodeIfPresent(String.self, forKey: .traces) ?? ""
        metrics = try container.decodeIfPresent(String.self, forKey: .metrics) ?? ""
        logs = try container.decodeIfPresent(String.self, forKey: .logs) ?? ""
    }

    public subscript(signal: Signal) -> String {
        get {
            switch signal {
            case .traces: traces
            case .metrics: metrics
            case .logs: logs
            }
        }
        set {
            switch signal {
            case .traces: traces = newValue
            case .metrics: metrics = newValue
            case .logs: logs = newValue
            }
        }
    }
}

public struct ModelRef: Codable, Equatable, Hashable, Sendable {
    public var provider: String
    public var model: String
    public var coordinates: CoordinateSpace?

    public init(provider: String = "", model: String = "", coordinates: CoordinateSpace? = nil) {
        self.provider = provider
        self.model = model
        self.coordinates = coordinates
    }

    /// Listening on this Mac itself. There is no `Provider` of that name.
    public static let onDevice = ModelRef(provider: "on_device", model: "granite-speech-5.0")

    /// By the provider alone. There is only one, so nobody looks at its name.
    public var isOnDevice: Bool { provider == Self.onDevice.provider }

    private enum CodingKeys: String, CodingKey {
        case provider
        case model
        case coordinates
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        provider = try container.decodeIfPresent(String.self, forKey: .provider) ?? ""
        model = try container.decodeIfPresent(String.self, forKey: .model) ?? ""
        coordinates = try container.decodeIfPresent(CoordinateSpace.self, forKey: .coordinates)
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(provider, forKey: .provider)
        try container.encode(model, forKey: .model)
        try container.encode(coordinates, forKey: .coordinates)
    }
}

public struct Provider: Codable, Equatable, Hashable, Identifiable, Sendable {
    public var id: String
    public var style: ApiStyle
    public var baseUrl: String
    public var keyEnv: String?
    public var keyless: Bool
    /// What the Keychain holds under `id` is a sign-in, not a key.
    public var account: Account?

    public init(
        id: String,
        style: ApiStyle,
        baseUrl: String,
        keyEnv: String? = nil,
        keyless: Bool = false,
        account: Account? = nil
    ) {
        self.id = id
        self.style = style
        self.baseUrl = baseUrl
        self.keyEnv = keyEnv
        self.keyless = keyless
        self.account = account
    }

    private enum CodingKeys: String, CodingKey {
        case id
        case style
        case baseUrl = "base_url"
        case keyEnv = "key_env"
        case keyless
        case account
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        id = try container.decode(String.self, forKey: .id)
        style = try container.decode(ApiStyle.self, forKey: .style)
        baseUrl = try container.decode(String.self, forKey: .baseUrl)
        keyEnv = try container.decodeIfPresent(String.self, forKey: .keyEnv)
        keyless = try container.decodeIfPresent(Bool.self, forKey: .keyless) ?? false
        account = try container.decodeIfPresent(Account.self, forKey: .account)
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(id, forKey: .id)
        try container.encode(style, forKey: .style)
        try container.encode(baseUrl, forKey: .baseUrl)
        // Mirrors #[serde(skip_serializing_if = "Option::is_none")] in config.rs.
        try container.encodeIfPresent(keyEnv, forKey: .keyEnv)
        try container.encode(keyless, forKey: .keyless)
        try container.encodeIfPresent(account, forKey: .account)
    }
}

public struct Config: Codable, Equatable, Hashable, Sendable {
    public var general: General
    public var control: Control
    public var voice: Voice
    public var privacy: Privacy
    public var memory: Memory
    public var safety: Safety
    public var lab: Lab
    public var telemetry: Telemetry
    public var updates: Updates
    public var agent: ModelRef
    public var live: ModelRef?
    public var transcriber: ModelRef?
    public var providers: [Provider]

    public init(
        general: General = General(),
        control: Control = Control(),
        voice: Voice = Voice(),
        privacy: Privacy = Privacy(),
        memory: Memory = Memory(),
        safety: Safety = Safety(),
        lab: Lab = Lab(),
        telemetry: Telemetry = Telemetry(),
        updates: Updates = Updates(),
        agent: ModelRef = ModelRef(),
        live: ModelRef? = nil,
        transcriber: ModelRef? = nil,
        providers: [Provider] = []
    ) {
        self.general = general
        self.control = control
        self.voice = voice
        self.privacy = privacy
        self.memory = memory
        self.safety = safety
        self.lab = lab
        self.telemetry = telemetry
        self.updates = updates
        self.agent = agent
        self.live = live
        self.transcriber = transcriber
        self.providers = providers
    }

    private enum CodingKeys: String, CodingKey {
        case general
        case control
        case voice
        case privacy
        case memory
        case safety
        case lab
        case telemetry
        case updates
        case agent
        case live
        case transcriber
        case providers
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        general = try container.decodeIfPresent(General.self, forKey: .general) ?? General()
        control = try container.decodeIfPresent(Control.self, forKey: .control) ?? Control()
        voice = try container.decodeIfPresent(Voice.self, forKey: .voice) ?? Voice()
        privacy = try container.decodeIfPresent(Privacy.self, forKey: .privacy) ?? Privacy()
        memory = try container.decodeIfPresent(Memory.self, forKey: .memory) ?? Memory()
        safety = try container.decodeIfPresent(Safety.self, forKey: .safety) ?? Safety()
        lab = try container.decodeIfPresent(Lab.self, forKey: .lab) ?? Lab()
        telemetry = try container.decodeIfPresent(Telemetry.self, forKey: .telemetry) ?? Telemetry()
        updates = try container.decodeIfPresent(Updates.self, forKey: .updates) ?? Updates()
        agent = try container.decodeIfPresent(ModelRef.self, forKey: .agent) ?? ModelRef()
        live = try container.decodeIfPresent(ModelRef.self, forKey: .live)
        transcriber = try container.decodeIfPresent(ModelRef.self, forKey: .transcriber)
        providers = try container.decodeIfPresent([Provider].self, forKey: .providers) ?? []
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(general, forKey: .general)
        try container.encode(control, forKey: .control)
        try container.encode(voice, forKey: .voice)
        try container.encode(privacy, forKey: .privacy)
        try container.encode(memory, forKey: .memory)
        try container.encode(safety, forKey: .safety)
        try container.encode(lab, forKey: .lab)
        try container.encode(telemetry, forKey: .telemetry)
        try container.encode(updates, forKey: .updates)
        try container.encode(agent, forKey: .agent)
        try container.encode(live, forKey: .live)
        try container.encode(transcriber, forKey: .transcriber)
        try container.encode(providers, forKey: .providers)
    }
}
