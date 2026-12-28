import Foundation

// What FreeSky measures about itself, as in `crates/freesky-api/src/telemetry.rs`. Numbers and closed lists
// only: nothing here has room for what the owner says, sees or types, nor for the name of an application.

/// What OpenTelemetry tells apart. Each can go to a receiver of its own.
public enum Signal: String, Codable, CaseIterable, CodingKeyRepresentable, Equatable, Hashable, Sendable {
    /// Each task, with what it consists of.
    case traces
    /// Numbers, once a minute.
    case metrics
    /// Single events, such as something that went wrong.
    case logs
}

/// FreeSky, or a part of macOS that works for it.
public enum Who: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case freesky
    case windowServer = "window_server"
    case audioServer = "audio_server"
    case screenCapture = "screen_capture"
    case accessibility
}

/// What takes its time.
public enum Timed: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case task
    case look
    case model
    case action
    case microphoneStart = "microphone_start"
    case transcription
}

public enum IncidentKind: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    /// FreeSky took processor time for nothing.
    case busyWhileIdle = "busy_while_idle"
    case heldWhileIdle = "held_while_idle"
    case fault
}

/// Something of the system that FreeSky has to let go of once nothing is going on.
public enum Held: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case screen
    case microphone
    /// macOS turns every other application down for as long as it is on.
    case voiceProcessing = "voice_processing"
}

/// In which part of FreeSky something went wrong.
public enum Part: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case agent
    case screen
    case microphone
    case speech
}

public enum Fault: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case keyRejected = "key_rejected"
    case modelMissing = "model_missing"
    case rateLimited = "rate_limited"
    case noCredit = "no_credit"
    case providerFailed = "provider_failed"
    case requestRefused = "request_refused"
    case network
    case unexpectedAnswer = "unexpected_answer"
    /// The desktop or a device did not do it.
    case system
    /// FreeSky's own code has crashed.
    case `internal`
}

public enum ActionKind: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case move
    case click
    case drag
    case scroll
    case type
    case keys
    case wait
    case openApp = "open_app"
    case draw
}

/// Shares are of one processor, so 1.0 is all of one, and more is possible.
public struct ProcessUse: Codable, Equatable, Hashable, Sendable {
    public var who: Who
    public var now: Float?
    /// In the last hour.
    public var average: Float?
    /// The minute with the most.
    public var peak: Float?
    /// Bytes.
    public var memory: UInt64

    public init(who: Who, now: Float? = nil, average: Float? = nil, peak: Float? = nil, memory: UInt64 = 0) {
        self.who = who
        self.now = now
        self.average = average
        self.peak = peak
        self.memory = memory
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(who, forKey: .who)
        try container.encode(now, forKey: .now)
        try container.encode(average, forKey: .average)
        try container.encode(peak, forKey: .peak)
        try container.encode(memory, forKey: .memory)
    }
}

/// The shares of one minute.
public struct Minute: Codable, Equatable, Hashable, Sendable {
    public var freesky: Float?
    public var windowServer: Float?

    public init(freesky: Float? = nil, windowServer: Float? = nil) {
        self.freesky = freesky
        self.windowServer = windowServer
    }

    private enum CodingKeys: String, CodingKey {
        case freesky
        case windowServer = "window_server"
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(freesky, forKey: .freesky)
        try container.encode(windowServer, forKey: .windowServer)
    }
}

public struct Timing: Codable, Equatable, Hashable, Sendable {
    public var what: Timed
    public var count: UInt32
    public var failed: UInt32
    public var averageMs: UInt32
    public var longestMs: UInt32

    public init(what: Timed, count: UInt32, failed: UInt32 = 0, averageMs: UInt32, longestMs: UInt32) {
        self.what = what
        self.count = count
        self.failed = failed
        self.averageMs = averageMs
        self.longestMs = longestMs
    }

    private enum CodingKeys: String, CodingKey {
        case what
        case count
        case failed
        case averageMs = "average_ms"
        case longestMs = "longest_ms"
    }
}

/// Something that went wrong, once or more often.
public struct Incident: Codable, Equatable, Hashable, Sendable {
    public var kind: IncidentKind
    public var held: Held?
    public var part: Part?
    public var fault: Fault?
    /// What FreeSky had last done on the desktop.
    public var lastAction: ActionKind?
    public var count: UInt32
    /// The last time.
    public var minutesAgo: UInt32

    public init(
        kind: IncidentKind,
        held: Held? = nil,
        part: Part? = nil,
        fault: Fault? = nil,
        lastAction: ActionKind? = nil,
        count: UInt32 = 1,
        minutesAgo: UInt32 = 0
    ) {
        self.kind = kind
        self.held = held
        self.part = part
        self.fault = fault
        self.lastAction = lastAction
        self.count = count
        self.minutesAgo = minutesAgo
    }

    private enum CodingKeys: String, CodingKey {
        case kind
        case held
        case part
        case fault
        case lastAction = "last_action"
        case count
        case minutesAgo = "minutes_ago"
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(kind, forKey: .kind)
        try container.encode(held, forKey: .held)
        try container.encode(part, forKey: .part)
        try container.encode(fault, forKey: .fault)
        try container.encode(lastAction, forKey: .lastAction)
        try container.encode(count, forKey: .count)
        try container.encode(minutesAgo, forKey: .minutesAgo)
    }
}

/// For the owner, on a page of the settings. Since FreeSky was started, and an hour at most.
public struct Diagnostics: Codable, Equatable, Hashable, Sendable {
    /// FreeSky first.
    public var processes: [ProcessUse]
    /// The oldest first.
    public var minutes: [Minute]
    public var timings: [Timing]
    /// The latest first.
    public var incidents: [Incident]

    public init(
        processes: [ProcessUse] = [],
        minutes: [Minute] = [],
        timings: [Timing] = [],
        incidents: [Incident] = []
    ) {
        self.processes = processes
        self.minutes = minutes
        self.timings = timings
        self.incidents = incidents
    }
}
