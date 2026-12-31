import Foundation

public enum SessionState: String, Codable, Equatable, Hashable, Sendable {
    case idle
    case listening
    case executing
    case humanControl = "human_control"
    case awaitingConfirmation = "awaiting_confirmation"
}

public enum Speaker: String, Codable, Equatable, Hashable, Sendable {
    case user
    case agent
}

public struct OverlayItem: Codable, Equatable, Hashable, Identifiable, Sendable {
    public var id: UInt64
    public var shape: OverlayShape

    public init(id: UInt64, shape: OverlayShape) {
        self.id = id
        self.shape = shape
    }
}

public enum OverlayShape: Equatable, Hashable, Sendable {
    case highlight(bounds: Rect, label: String?)
    case arrow(from: Point, to: Point, label: String?)
    case note(at: Point, text: String)
}

extension OverlayShape: Codable {
    private enum CodingKeys: String, CodingKey {
        case type
        case bounds
        case label
        case from
        case to
        case at
        case text
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(String.self, forKey: .type)
        switch type {
        case "highlight":
            self = .highlight(
                bounds: try container.decode(Rect.self, forKey: .bounds),
                label: try container.decodeIfPresent(String.self, forKey: .label)
            )
        case "arrow":
            self = .arrow(
                from: try container.decode(Point.self, forKey: .from),
                to: try container.decode(Point.self, forKey: .to),
                label: try container.decodeIfPresent(String.self, forKey: .label)
            )
        case "note":
            self = .note(
                at: try container.decode(Point.self, forKey: .at),
                text: try container.decode(String.self, forKey: .text)
            )
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type,
                in: container,
                debugDescription: "Unknown OverlayShape type: \(type)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .highlight(let bounds, let label):
            try container.encode("highlight", forKey: .type)
            try container.encode(bounds, forKey: .bounds)
            try container.encode(label, forKey: .label)
        case .arrow(let from, let to, let label):
            try container.encode("arrow", forKey: .type)
            try container.encode(from, forKey: .from)
            try container.encode(to, forKey: .to)
            try container.encode(label, forKey: .label)
        case .note(let at, let text):
            try container.encode("note", forKey: .type)
            try container.encode(at, forKey: .at)
            try container.encode(text, forKey: .text)
        }
    }
}

public enum ActionOutcome: Equatable, Hashable, Sendable {
    case done
    case failed(message: String)
    case cancelled
    case refused(message: String)
}

extension ActionOutcome: Codable {
    private enum CodingKeys: String, CodingKey {
        case type
        case message
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(String.self, forKey: .type)
        switch type {
        case "done":
            self = .done
        case "failed":
            self = .failed(message: try container.decode(String.self, forKey: .message))
        case "cancelled":
            self = .cancelled
        case "refused":
            self = .refused(message: try container.decode(String.self, forKey: .message))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type,
                in: container,
                debugDescription: "Unknown ActionOutcome type: \(type)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .done:
            try container.encode("done", forKey: .type)
        case .failed(let message):
            try container.encode("failed", forKey: .type)
            try container.encode(message, forKey: .message)
        case .cancelled:
            try container.encode("cancelled", forKey: .type)
        case .refused(let message):
            try container.encode("refused", forKey: .type)
            try container.encode(message, forKey: .message)
        }
    }
}

public enum Command: Equatable, Hashable, Sendable {
    case activate
    case deactivate
    case instruct(text: String)
    case stop
    case pause
    case resume
    case answer(id: UInt64, approve: Bool)
    case setMicrophone(on: Bool)
    case setConfig(config: Config)
    case setKey(provider: String, key: String?)
    case testProvider(provider: String, model: String)
    /// Finds out whether it works, and only then keeps it. Replaces an attempt that is under way.
    case connect(to: Connection)
    case cancelConnect
    /// Forgets the provider with its key or sign-in.
    case disconnect(provider: String)
    case listModels(provider: String)
    /// Chooses this Mac itself for listening, if it is not chosen, and begins its download or tries again.
    case listenOnDevice
    /// Removes the download, and nobody listens on this Mac any more.
    case removeOnDevice
    case setOwnWindows(rects: [Rect])
    case dismissOverlay(id: UInt64)
    /// The owner has pressed or scrolled there while something is drawn on the screen.
    case touched(at: Point, scrolled: Bool)
    case requestPermission(permission: Permission)
    /// Something for the agent to know in every task: a new entry, or another text for an old one.
    /// `learned`: one that FreeSky had written itself comes back after it was removed.
    case saveMemory(id: UInt64?, text: String, learned: Bool = false)
    case removeMemory(id: UInt64)
    /// Removes all of it.
    case resetMemory
    /// Whether a receiver for OpenTelemetry takes this signal at this address.
    case testTelemetry(signal: Signal, endpoint: String)
    /// What the receivers want to see: a token, or a whole header. `nil` removes it.
    case setTelemetryToken(token: String?)
    /// Somebody looks at the page with the measurements, or no longer. Until then nothing is measured for it.
    case watchDiagnostics(on: Bool)
}

/// One thing that is known about the owner or the Mac.
public struct MemoryEntry: Codable, Equatable, Hashable, Identifiable, Sendable {
    /// Characters, as in `crates/freesky-api/src/protocol.rs`.
    public static let longest = 300

    public let id: UInt64
    public var text: String
    /// The agent has written it down, not the owner.
    public var learned: Bool

    public init(id: UInt64, text: String, learned: Bool = false) {
        self.id = id
        self.text = text
        self.learned = learned
    }

    /// As much of it as fits into one entry.
    public static func shortened(_ text: String) -> String {
        text.unicodeScalars.count <= longest ? text : String(String.UnicodeScalarView(text.unicodeScalars.prefix(longest)))
    }

    /// On one line, as the core keeps it.
    public static func trimmed(_ text: String) -> String {
        text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
    }
}

extension Command: Codable {
    private enum CodingKeys: String, CodingKey {
        case type
        case text
        case id
        case approve
        case on
        case config
        case provider
        case key
        case model
        case rects
        case permission
        case at
        case scrolled
        case signal
        case endpoint
        case token
        case to
        case learned
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(String.self, forKey: .type)
        switch type {
        case "activate":
            self = .activate
        case "deactivate":
            self = .deactivate
        case "instruct":
            self = .instruct(text: try container.decode(String.self, forKey: .text))
        case "stop":
            self = .stop
        case "pause":
            self = .pause
        case "resume":
            self = .resume
        case "answer":
            self = .answer(
                id: try container.decode(UInt64.self, forKey: .id),
                approve: try container.decode(Bool.self, forKey: .approve)
            )
        case "set_microphone":
            self = .setMicrophone(on: try container.decode(Bool.self, forKey: .on))
        case "set_config":
            self = .setConfig(config: try container.decode(Config.self, forKey: .config))
        case "set_key":
            self = .setKey(
                provider: try container.decode(String.self, forKey: .provider),
                key: try container.decodeIfPresent(String.self, forKey: .key)
            )
        case "test_provider":
            self = .testProvider(
                provider: try container.decode(String.self, forKey: .provider),
                model: try container.decode(String.self, forKey: .model)
            )
        case "set_own_windows":
            self = .setOwnWindows(rects: try container.decode([Rect].self, forKey: .rects))
        case "dismiss_overlay":
            self = .dismissOverlay(id: try container.decode(UInt64.self, forKey: .id))
        case "connect":
            self = .connect(to: try container.decode(Connection.self, forKey: .to))
        case "cancel_connect":
            self = .cancelConnect
        case "disconnect":
            self = .disconnect(provider: try container.decode(String.self, forKey: .provider))
        case "list_models":
            self = .listModels(provider: try container.decode(String.self, forKey: .provider))
        case "listen_on_device":
            self = .listenOnDevice
        case "remove_on_device":
            self = .removeOnDevice
        case "touched":
            self = .touched(
                at: try container.decode(Point.self, forKey: .at),
                scrolled: try container.decode(Bool.self, forKey: .scrolled)
            )
        case "request_permission":
            self = .requestPermission(permission: try container.decode(Permission.self, forKey: .permission))
        case "save_memory":
            self = .saveMemory(
                id: try container.decodeIfPresent(UInt64.self, forKey: .id),
                text: try container.decode(String.self, forKey: .text),
                learned: try container.decodeIfPresent(Bool.self, forKey: .learned) ?? false
            )
        case "remove_memory":
            self = .removeMemory(id: try container.decode(UInt64.self, forKey: .id))
        case "reset_memory":
            self = .resetMemory
        case "test_telemetry":
            self = .testTelemetry(
                signal: try container.decode(Signal.self, forKey: .signal),
                endpoint: try container.decode(String.self, forKey: .endpoint)
            )
        case "set_telemetry_token":
            self = .setTelemetryToken(token: try container.decodeIfPresent(String.self, forKey: .token))
        case "watch_diagnostics":
            self = .watchDiagnostics(on: try container.decode(Bool.self, forKey: .on))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type,
                in: container,
                debugDescription: "Unknown Command type: \(type)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .activate:
            try container.encode("activate", forKey: .type)
        case .deactivate:
            try container.encode("deactivate", forKey: .type)
        case .instruct(let text):
            try container.encode("instruct", forKey: .type)
            try container.encode(text, forKey: .text)
        case .stop:
            try container.encode("stop", forKey: .type)
        case .pause:
            try container.encode("pause", forKey: .type)
        case .resume:
            try container.encode("resume", forKey: .type)
        case .answer(let id, let approve):
            try container.encode("answer", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(approve, forKey: .approve)
        case .setMicrophone(let on):
            try container.encode("set_microphone", forKey: .type)
            try container.encode(on, forKey: .on)
        case .setConfig(let config):
            try container.encode("set_config", forKey: .type)
            try container.encode(config, forKey: .config)
        case .setKey(let provider, let key):
            try container.encode("set_key", forKey: .type)
            try container.encode(provider, forKey: .provider)
            try container.encode(key, forKey: .key)
        case .testProvider(let provider, let model):
            try container.encode("test_provider", forKey: .type)
            try container.encode(provider, forKey: .provider)
            try container.encode(model, forKey: .model)
        case .setOwnWindows(let rects):
            try container.encode("set_own_windows", forKey: .type)
            try container.encode(rects, forKey: .rects)
        case .dismissOverlay(let id):
            try container.encode("dismiss_overlay", forKey: .type)
            try container.encode(id, forKey: .id)
        case .connect(let to):
            try container.encode("connect", forKey: .type)
            try container.encode(to, forKey: .to)
        case .cancelConnect:
            try container.encode("cancel_connect", forKey: .type)
        case .disconnect(let provider):
            try container.encode("disconnect", forKey: .type)
            try container.encode(provider, forKey: .provider)
        case .listModels(let provider):
            try container.encode("list_models", forKey: .type)
            try container.encode(provider, forKey: .provider)
        case .listenOnDevice:
            try container.encode("listen_on_device", forKey: .type)
        case .removeOnDevice:
            try container.encode("remove_on_device", forKey: .type)
        case .touched(let at, let scrolled):
            try container.encode("touched", forKey: .type)
            try container.encode(at, forKey: .at)
            try container.encode(scrolled, forKey: .scrolled)
        case .requestPermission(let permission):
            try container.encode("request_permission", forKey: .type)
            try container.encode(permission, forKey: .permission)
        case .saveMemory(let id, let text, let learned):
            try container.encode("save_memory", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(text, forKey: .text)
            if learned { try container.encode(learned, forKey: .learned) }
        case .removeMemory(let id):
            try container.encode("remove_memory", forKey: .type)
            try container.encode(id, forKey: .id)
        case .resetMemory:
            try container.encode("reset_memory", forKey: .type)
        case .testTelemetry(let signal, let endpoint):
            try container.encode("test_telemetry", forKey: .type)
            try container.encode(signal, forKey: .signal)
            try container.encode(endpoint, forKey: .endpoint)
        case .setTelemetryToken(let token):
            try container.encode("set_telemetry_token", forKey: .type)
            try container.encode(token, forKey: .token)
        case .watchDiagnostics(let on):
            try container.encode("watch_diagnostics", forKey: .type)
            try container.encode(on, forKey: .on)
        }
    }
}

/// A JPEG, in base64 where it is written as text.
public struct Picture: Codable, Equatable, Hashable, Sendable {
    public var width: UInt32
    public var height: UInt32
    public var jpeg: Data

    public init(width: UInt32, height: UInt32, jpeg: Data) {
        self.width = width
        self.height = height
        self.jpeg = jpeg
    }

    private enum CodingKeys: String, CodingKey {
        case width
        case height
        case jpeg
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        width = try container.decode(UInt32.self, forKey: .width)
        height = try container.decode(UInt32.self, forKey: .height)
        let text = try container.decode(String.self, forKey: .jpeg)
        guard let data = Data(base64Encoded: text) else {
            throw DecodingError.dataCorruptedError(forKey: .jpeg, in: container, debugDescription: "Not base64")
        }
        jpeg = data
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(width, forKey: .width)
        try container.encode(height, forKey: .height)
        try container.encode(jpeg.base64EncodedString(), forKey: .jpeg)
    }
}

public enum Hearing: String, Codable, Equatable, Hashable, Sendable {
    /// Nobody speaks.
    case nothing
    /// The owner speaks, or has paused so briefly that they may go on.
    case speech
    /// They have finished. What they said is being understood.
    case understanding
}

public enum Event: Equatable, Hashable, Sendable {
    case state(state: SessionState)
    case message(id: UInt64, speaker: Speaker, text: String, done: Bool)
    case actionStarted(id: UInt64, action: Action, summary: String)
    case actionFinished(id: UInt64, outcome: ActionOutcome)
    case overlays(items: [OverlayItem])
    case agentCursor(at: Point)
    case confirmationNeeded(id: UInt64, message: String, risk: Risk)
    case confirmationClosed(id: UInt64)
    case capturing(screen: Bool, microphone: Bool)
    case microphoneLevel(level: Float)
    /// How far the listening is. The level alone does not tell whether what was said has been taken.
    case hearing(hearing: Hearing)
    /// Something was said, or sounded like it, and has been written down. For the log only.
    case transcribed(speechMs: UInt32, characters: UInt32, tookMs: UInt32)
    case question(text: String)
    case taskFinished(summary: String, note: String? = nil, answer: String? = nil, usage: Usage)
    case permission(permission: Permission, status: PermissionStatus)
    case capabilities(capabilities: Capabilities)
    case configChanged(config: Config)
    case keyStatus(provider: String, present: Bool)
    case providerTested(provider: String, model: String, error: String?, latencyMs: UInt32)
    /// How far `Command.connect` is.
    case connecting(step: ConnectStep)
    /// What a provider offers, best first.
    case models(provider: String, models: [ModelInfo], error: String?)
    /// Listening on this Mac itself: at the start, and with every change, at most twice a second.
    case onDevice(setup: OnDeviceSetup)
    /// The owner wanted the microphone, and nobody can listen before this Mac is set up for it.
    case onDeviceNeeded
    /// The session was closed some time ago, and what was said and answered in it is gone.
    case sessionForgotten
    /// Whether the Mac and its display must stay on although nobody touches them, because of a long task.
    case stayAwake(on: Bool)
    /// The agent works inside this application, behind what the user does. `nil`: on the whole screen.
    /// `waiting`: it is not there yet, somebody is being asked.
    case inside(app: String?, waiting: Bool)
    /// The last picture the agent has taken inside an application.
    case insidePicture(picture: Picture)
    /// Everything that is kept, at the start and after each change.
    /// `refused`: why nothing has come of what the owner has just wanted to change.
    case memory(entries: [MemoryEntry], refused: String? = nil)
    /// What the environment has decided over the settings, once at the start. Only the signals it decides
    /// about are there, with an empty address for nowhere. `token`: it says how to get into the receivers, too.
    case telemetryOverruled(usage: UsageLevel?, receivers: [Signal: String], token: Bool = false)
    case telemetryTested(signal: Signal, endpoint: String, error: String?)
    /// What has come of `Command.setTelemetryToken`. Without an error it is kept or gone.
    case telemetryToken(error: String?)
    /// Every two seconds after `Command.watchDiagnostics`, the first at once.
    case diagnostics(report: Diagnostics)
    case problem(message: String, hint: String?)
}

extension Event: Codable {
    private enum CodingKeys: String, CodingKey {
        case type
        case state
        case id
        case speaker
        case text
        case done
        case action
        case summary
        case note
        case answer
        case outcome
        case items
        case at
        case on
        case message
        case risk
        case screen
        case microphone
        case level
        case hearing
        case speechMs = "speech_ms"
        case characters
        case tookMs = "took_ms"
        case usage
        case permission
        case status
        case capabilities
        case config
        case provider
        case present
        case model
        case error
        case latencyMs = "latency_ms"
        case hint
        case step
        case models
        case app
        case waiting
        case signal
        case endpoint
        case receivers
        case token
        case report
        case picture
        case entries
        case refused
        case setup
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(String.self, forKey: .type)
        switch type {
        case "state":
            self = .state(state: try container.decode(SessionState.self, forKey: .state))
        case "message":
            self = .message(
                id: try container.decode(UInt64.self, forKey: .id),
                speaker: try container.decode(Speaker.self, forKey: .speaker),
                text: try container.decode(String.self, forKey: .text),
                done: try container.decode(Bool.self, forKey: .done)
            )
        case "action_started":
            self = .actionStarted(
                id: try container.decode(UInt64.self, forKey: .id),
                action: try container.decode(Action.self, forKey: .action),
                summary: try container.decode(String.self, forKey: .summary)
            )
        case "action_finished":
            self = .actionFinished(
                id: try container.decode(UInt64.self, forKey: .id),
                outcome: try container.decode(ActionOutcome.self, forKey: .outcome)
            )
        case "overlays":
            self = .overlays(items: try container.decode([OverlayItem].self, forKey: .items))
        case "agent_cursor":
            self = .agentCursor(at: try container.decode(Point.self, forKey: .at))
        case "confirmation_needed":
            self = .confirmationNeeded(
                id: try container.decode(UInt64.self, forKey: .id),
                message: try container.decode(String.self, forKey: .message),
                risk: try container.decode(Risk.self, forKey: .risk)
            )
        case "confirmation_closed":
            self = .confirmationClosed(id: try container.decode(UInt64.self, forKey: .id))
        case "capturing":
            self = .capturing(
                screen: try container.decode(Bool.self, forKey: .screen),
                microphone: try container.decode(Bool.self, forKey: .microphone)
            )
        case "microphone_level":
            self = .microphoneLevel(level: try container.decode(Float.self, forKey: .level))
        case "hearing":
            self = .hearing(hearing: try container.decode(Hearing.self, forKey: .hearing))
        case "transcribed":
            self = .transcribed(
                speechMs: try container.decode(UInt32.self, forKey: .speechMs),
                characters: try container.decode(UInt32.self, forKey: .characters),
                tookMs: try container.decode(UInt32.self, forKey: .tookMs)
            )
        case "question":
            self = .question(text: try container.decode(String.self, forKey: .text))
        case "task_finished":
            self = .taskFinished(
                summary: try container.decode(String.self, forKey: .summary),
                note: try container.decodeIfPresent(String.self, forKey: .note),
                answer: try container.decodeIfPresent(String.self, forKey: .answer),
                usage: try container.decode(Usage.self, forKey: .usage)
            )
        case "permission":
            self = .permission(
                permission: try container.decode(Permission.self, forKey: .permission),
                status: try container.decode(PermissionStatus.self, forKey: .status)
            )
        case "capabilities":
            self = .capabilities(capabilities: try container.decode(Capabilities.self, forKey: .capabilities))
        case "config_changed":
            self = .configChanged(config: try container.decode(Config.self, forKey: .config))
        case "key_status":
            self = .keyStatus(
                provider: try container.decode(String.self, forKey: .provider),
                present: try container.decode(Bool.self, forKey: .present)
            )
        case "provider_tested":
            self = .providerTested(
                provider: try container.decode(String.self, forKey: .provider),
                model: try container.decode(String.self, forKey: .model),
                error: try container.decodeIfPresent(String.self, forKey: .error),
                latencyMs: try container.decode(UInt32.self, forKey: .latencyMs)
            )
        case "connecting":
            self = .connecting(step: try container.decode(ConnectStep.self, forKey: .step))
        case "models":
            self = .models(
                provider: try container.decode(String.self, forKey: .provider),
                models: try container.decode([ModelInfo].self, forKey: .models),
                error: try container.decodeIfPresent(String.self, forKey: .error)
            )
        case "on_device":
            self = .onDevice(setup: try container.decode(OnDeviceSetup.self, forKey: .setup))
        case "on_device_needed":
            self = .onDeviceNeeded
        case "session_forgotten":
            self = .sessionForgotten
        case "stay_awake":
            self = .stayAwake(on: try container.decode(Bool.self, forKey: .on))
        case "inside":
            self = .inside(
                app: try container.decodeIfPresent(String.self, forKey: .app),
                waiting: try container.decodeIfPresent(Bool.self, forKey: .waiting) ?? false
            )
        case "inside_picture":
            self = .insidePicture(picture: try container.decode(Picture.self, forKey: .picture))
        case "memory":
            self = .memory(
                entries: try container.decode([MemoryEntry].self, forKey: .entries),
                refused: try container.decodeIfPresent(String.self, forKey: .refused)
            )
        case "telemetry_overruled":
            self = .telemetryOverruled(
                usage: try container.decodeIfPresent(UsageLevel.self, forKey: .usage),
                receivers: try container.decodeIfPresent([Signal: String].self, forKey: .receivers) ?? [:],
                token: try container.decodeIfPresent(Bool.self, forKey: .token) ?? false
            )
        case "telemetry_token":
            self = .telemetryToken(error: try container.decodeIfPresent(String.self, forKey: .error))
        case "diagnostics":
            self = .diagnostics(report: try container.decode(Diagnostics.self, forKey: .report))
        case "telemetry_tested":
            self = .telemetryTested(
                signal: try container.decode(Signal.self, forKey: .signal),
                endpoint: try container.decode(String.self, forKey: .endpoint),
                error: try container.decodeIfPresent(String.self, forKey: .error)
            )
        case "problem":
            self = .problem(
                message: try container.decode(String.self, forKey: .message),
                hint: try container.decodeIfPresent(String.self, forKey: .hint)
            )
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type,
                in: container,
                debugDescription: "Unknown Event type: \(type)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .state(let state):
            try container.encode("state", forKey: .type)
            try container.encode(state, forKey: .state)
        case .message(let id, let speaker, let text, let done):
            try container.encode("message", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(speaker, forKey: .speaker)
            try container.encode(text, forKey: .text)
            try container.encode(done, forKey: .done)
        case .actionStarted(let id, let action, let summary):
            try container.encode("action_started", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(action, forKey: .action)
            try container.encode(summary, forKey: .summary)
        case .actionFinished(let id, let outcome):
            try container.encode("action_finished", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(outcome, forKey: .outcome)
        case .overlays(let items):
            try container.encode("overlays", forKey: .type)
            try container.encode(items, forKey: .items)
        case .agentCursor(let at):
            try container.encode("agent_cursor", forKey: .type)
            try container.encode(at, forKey: .at)
        case .confirmationNeeded(let id, let message, let risk):
            try container.encode("confirmation_needed", forKey: .type)
            try container.encode(id, forKey: .id)
            try container.encode(message, forKey: .message)
            try container.encode(risk, forKey: .risk)
        case .confirmationClosed(let id):
            try container.encode("confirmation_closed", forKey: .type)
            try container.encode(id, forKey: .id)
        case .capturing(let screen, let microphone):
            try container.encode("capturing", forKey: .type)
            try container.encode(screen, forKey: .screen)
            try container.encode(microphone, forKey: .microphone)
        case .hearing(let hearing):
            try container.encode("hearing", forKey: .type)
            try container.encode(hearing, forKey: .hearing)
        case .microphoneLevel(let level):
            try container.encode("microphone_level", forKey: .type)
            try container.encode(level, forKey: .level)
        case .transcribed(let speechMs, let characters, let tookMs):
            try container.encode("transcribed", forKey: .type)
            try container.encode(speechMs, forKey: .speechMs)
            try container.encode(characters, forKey: .characters)
            try container.encode(tookMs, forKey: .tookMs)
        case .question(let text):
            try container.encode("question", forKey: .type)
            try container.encode(text, forKey: .text)
        case .taskFinished(let summary, let note, let answer, let usage):
            try container.encode("task_finished", forKey: .type)
            try container.encode(summary, forKey: .summary)
            try container.encode(note, forKey: .note)
            try container.encode(answer, forKey: .answer)
            try container.encode(usage, forKey: .usage)
        case .permission(let permission, let status):
            try container.encode("permission", forKey: .type)
            try container.encode(permission, forKey: .permission)
            try container.encode(status, forKey: .status)
        case .capabilities(let capabilities):
            try container.encode("capabilities", forKey: .type)
            try container.encode(capabilities, forKey: .capabilities)
        case .configChanged(let config):
            try container.encode("config_changed", forKey: .type)
            try container.encode(config, forKey: .config)
        case .keyStatus(let provider, let present):
            try container.encode("key_status", forKey: .type)
            try container.encode(provider, forKey: .provider)
            try container.encode(present, forKey: .present)
        case .providerTested(let provider, let model, let error, let latencyMs):
            try container.encode("provider_tested", forKey: .type)
            try container.encode(provider, forKey: .provider)
            try container.encode(model, forKey: .model)
            try container.encode(error, forKey: .error)
            try container.encode(latencyMs, forKey: .latencyMs)
        case .connecting(let step):
            try container.encode("connecting", forKey: .type)
            try container.encode(step, forKey: .step)
        case .models(let provider, let models, let error):
            try container.encode("models", forKey: .type)
            try container.encode(provider, forKey: .provider)
            try container.encode(models, forKey: .models)
            try container.encode(error, forKey: .error)
        case .onDevice(let setup):
            try container.encode("on_device", forKey: .type)
            try container.encode(setup, forKey: .setup)
        case .onDeviceNeeded:
            try container.encode("on_device_needed", forKey: .type)
        case .sessionForgotten:
            try container.encode("session_forgotten", forKey: .type)
        case .stayAwake(let on):
            try container.encode("stay_awake", forKey: .type)
            try container.encode(on, forKey: .on)
        case .inside(let app, let waiting):
            try container.encode("inside", forKey: .type)
            try container.encode(app, forKey: .app)
            try container.encode(waiting, forKey: .waiting)
        case .insidePicture(let picture):
            try container.encode("inside_picture", forKey: .type)
            try container.encode(picture, forKey: .picture)
        case .memory(let entries, let refused):
            try container.encode("memory", forKey: .type)
            try container.encode(entries, forKey: .entries)
            try container.encode(refused, forKey: .refused)
        case .telemetryOverruled(let usage, let receivers, let token):
            try container.encode("telemetry_overruled", forKey: .type)
            try container.encode(usage, forKey: .usage)
            try container.encode(receivers, forKey: .receivers)
            try container.encode(token, forKey: .token)
        case .telemetryToken(let error):
            try container.encode("telemetry_token", forKey: .type)
            try container.encode(error, forKey: .error)
        case .diagnostics(let report):
            try container.encode("diagnostics", forKey: .type)
            try container.encode(report, forKey: .report)
        case .telemetryTested(let signal, let endpoint, let error):
            try container.encode("telemetry_tested", forKey: .type)
            try container.encode(signal, forKey: .signal)
            try container.encode(endpoint, forKey: .endpoint)
            try container.encode(error, forKey: .error)
        case .problem(let message, let hint):
            try container.encode("problem", forKey: .type)
            try container.encode(message, forKey: .message)
            try container.encode(hint, forKey: .hint)
        }
    }
}
