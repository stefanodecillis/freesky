import AppKit
import FreeSkyKit
import Observation

/// Where FreeSky is with new versions of itself.
public enum UpdateState: Equatable, Sendable {
    /// Not from FreeSky's makers. A new version would take it away from whoever has built it.
    case ownBuild
    /// It cannot be replaced where it is.
    case misplaced(UpdatePlace)
    /// There is nothing newer, as far as is known. `checked`: since when.
    case current(checked: Date?)
    case checking
    /// It is there, and nobody has asked for it yet.
    case found(String)
    case downloading(String)
    /// It waits for a moment in which nobody uses FreeSky, or for the end.
    case ready(String)
    case needsNewerSystem(String)
    case failed(UpdateFailure)
}

public enum UpdateFailure: Equatable, Sendable {
    case unreachable
    /// Its signature is not the one of FreeSky's makers.
    case notGenuine
    case notInstalled
}

public enum UpdateEvent: Equatable, Sendable {
    case nothingNew
    case found(String, notes: URL?)
    case downloading(String, notes: URL?)
    case ready(String)
    case needsNewerSystem(String)
    case failed(UpdateFailure)
}

/// Does what `Updater` decides. The real one is `SparkleEngine`.
@MainActor
public protocol UpdateEngine: AnyObject {
    var onEvent: ((UpdateEvent) -> Void)? { get set }
    /// `gets`: what is found is downloaded and made ready as well.
    func check(_ channel: UpdateChannel, gets: Bool)
    /// Puts in place what is ready, and starts FreeSky again.
    func install()
}

/// What is kept from one start to the next.
public struct UpdateMemory {
    private let defaults: UserDefaults

    public init(_ defaults: UserDefaults = .standard) {
        self.defaults = defaults
    }

    public var checked: Date? {
        get { defaults.object(forKey: "updatesChecked") as? Date }
        nonmutating set { defaults.set(newValue, forKey: "updatesChecked") }
    }

    public var wasMoveOffered: Bool {
        get { defaults.bool(forKey: "updatesMoveOffered") }
        nonmutating set { defaults.set(newValue, forKey: "updatesMoveOffered") }
    }

    /// Whoever starts FreeSky again after the update cannot tell it why.
    public func markRestart(_ time: Date?) {
        defaults.set(time, forKey: "updatesRestart")
    }

    /// Whether this start is such a one. Only once, and not long after: if it went wrong, the next start is the
    /// user's own.
    public func takeRestart(now: Date = Date()) -> Bool {
        defer { markRestart(nil) }
        guard let marked = defaults.object(forKey: "updatesRestart") as? Date else { return false }
        return (0..<300).contains(now.timeIntervalSince(marked))
    }
}

/// Decides when to look for a new version and when to put it in place.
@MainActor
@Observable
public final class Updater {
    public static let releases = URL(string: "https://github.com/stefanodecillis/freesky/releases")!

    public private(set) var state: UpdateState
    public let version: String
    /// What is new in the version found last.
    public private(set) var notes = Updater.releases

    @ObservationIgnored private let engine: (any UpdateEngine)?
    @ObservationIgnored private let memory: UpdateMemory
    @ObservationIgnored private let now: () -> Date
    @ObservationIgnored private let uptime: () -> TimeInterval
    /// Asked at the last moment, too.
    @ObservationIgnored var use: () -> AppUse = { AppUse() }
    @ObservationIgnored private var unusedSince: TimeInterval
    @ObservationIgnored private let started: Date
    @ObservationIgnored private var last: (at: Date, failed: Bool)?
    @ObservationIgnored private var settings: Updates?
    /// What is under way was asked of the other channel.
    @ObservationIgnored private var isOutdated = false
    /// It restarts on its own account, and lets it be when somebody comes.
    @ObservationIgnored private var isRestartingUnasked = false
    /// It has let it be. The installer does not know, and starts FreeSky again after whatever ends it now.
    @ObservationIgnored private var comesBack = false

    /// `engine`: nil where FreeSky never updates itself, because of its place or of who has built it.
    public init(
        version: String = AppVersion.short ?? "", engine: (any UpdateEngine)? = nil, place: UpdatePlace = .good,
        memory: UpdateMemory = UpdateMemory(), now: @escaping () -> Date = { Date() },
        uptime: @escaping () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }
    ) {
        self.version = version
        self.engine = engine
        self.memory = memory
        self.now = now
        self.uptime = uptime
        started = now()
        unusedSince = uptime()
        state = place != .good ? .misplaced(place) : engine == nil ? .ownBuild : .current(checked: memory.checked)
        self.engine?.onEvent = { [weak self] in self?.heard($0) }
    }

    /// Whether the settings for it have any effect.
    public var isAble: Bool { engine != nil }
    public var isAutomatic: Bool { settings?.automatic ?? true }

    public var readyVersion: String? {
        if case .ready(let version) = state { version } else { nil }
    }

    /// Not while something of it runs already.
    public var canCheck: Bool {
        switch state {
        case .current, .found, .needsNewerSystem, .failed: isAble
        case .ownBuild, .misplaced, .checking, .downloading, .ready: false
        }
    }

    public func follow(_ new: Updates) {
        let old = settings
        settings = new
        guard isAble, let old, old != new else { return }
        let isOther = old.channel != new.channel
        guard canCheck else {
            // What is ready stays so: it is newer than what runs, wherever it comes from.
            if isOther, readyVersion == nil { isOutdated = true }
            return
        }
        if new.automatic {
            begin(gets: true)
        } else if isOther {
            state = .current(checked: nil)
        }
    }

    /// The user asks. Without the automatic, what there is is only shown.
    public func check() {
        if canCheck { begin(gets: isAutomatic) }
    }

    /// The user wants what was found.
    public func get() {
        if canCheck { begin(gets: true) }
    }

    /// The user wants it now.
    public func restart() {
        guard readyVersion != nil, !use().isTask else { return }
        install(unasked: false)
    }

    /// Something of it has changed, so that short use counts as well.
    public func useChanged() {
        unusedSince = uptime()
    }

    /// Once a minute.
    public func tick() {
        let use = use()
        if use.isAny { unusedSince = uptime() }
        guard isAble, let settings, settings.automatic else { return }
        if readyVersion != nil {
            if UpdateRules.mayRestart(use, unusedFor: uptime() - unusedSince) { install(unasked: true) }
        } else if canCheck, UpdateRules.isCheckDue(now: now(), started: started, last: last) {
            begin(gets: true)
        }
    }

    /// Asked before the application ends. Between the decision and now somebody may have come.
    public func mayQuit() -> Bool {
        guard isRestartingUnasked, use().isAny else {
            if comesBack { memory.markRestart(now()) }
            return true
        }
        (isRestartingUnasked, comesBack) = (false, true)
        memory.markRestart(nil)
        return false
    }

    private func begin(gets: Bool) {
        state = .checking
        engine?.check(settings?.channel ?? .stable, gets: gets)
    }

    private func install(unasked: Bool) {
        isRestartingUnasked = unasked
        memory.markRestart(now())
        engine?.install()
    }

    private func heard(_ event: UpdateEvent) {
        switch event {
        case .downloading(let version, let page):
            (state, notes) = (.downloading(version), page ?? Self.releases)
            return
        case .ready(let version):
            state = .ready(version)
        case .nothingNew:
            state = .current(checked: now())
        case .found(let version, let page):
            (state, notes) = (.found(version), page ?? Self.releases)
        case .needsNewerSystem(let version):
            state = .needsNewerSystem(version)
        case .failed(let failure):
            state = .failed(failure)
            memory.markRestart(nil)
        }
        isRestartingUnasked = false
        if case .failed = event { last = (now(), true) } else { last = (now(), false) }
        if case .current(let checked) = state { memory.checked = checked } else { memory.checked = nil }
        if isOutdated {
            isOutdated = false
            // Of the other channel nothing is known yet.
            if readyVersion == nil {
                state = .current(checked: nil)
                memory.checked = nil
                if isAutomatic { begin(gets: true) }
            }
        }
    }
}
