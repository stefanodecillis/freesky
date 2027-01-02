import AppKit
import Darwin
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
    case noRoom
    case notInstalled
    /// What gets new versions does not even start.
    case broken
}

public enum UpdateEvent: Equatable, Sendable {
    case nothingNew
    case found(String, notes: URL?)
    case downloading(String, isNightly: Bool = false, notes: URL?)
    case ready(String)
    case needsNewerSystem(String)
    case failed(UpdateFailure)
}

/// Does what `Updater` decides. The real one is `SparkleEngine`.
@MainActor
public protocol UpdateEngine: AnyObject {
    var onEvent: ((UpdateEvent) -> Void)? { get set }
    /// `gets`: what is found is downloaded and made ready as well. What was ready before is let go first.
    func check(_ channel: UpdateChannel, gets: Bool)
    /// What is ready is not put in place any more, not even at the end.
    func letGo()
    /// The application is about to end. False if nothing is being let go. Else FreeSky could still come back after its
    /// end, so `end` is called once that is over, and nothing new is begun.
    func holdsEnd(until end: @escaping () -> Void) -> Bool
    /// Puts in place what is ready, and starts FreeSky again.
    func install()
}

/// What is kept from one start to the next.
public struct UpdateMemory {
    private let defaults: UserDefaults
    private let build: String

    /// `build`: the number of the one that runs.
    public init(
        _ defaults: UserDefaults = .standard,
        build: String = Bundle.main.infoDictionary?["CFBundleVersion"] as? String ?? ""
    ) {
        self.defaults = defaults
        self.build = build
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
        defaults.set(time.map { _ in build }, forKey: "updatesRestartFrom")
    }

    /// Whether this start is such a one. Only once, not long after, and only if it is another build by now: if it went
    /// wrong, the next start is the user's own.
    public func takeRestart(now: Date = Date()) -> Bool {
        defer { markRestart(nil) }
        guard defaults.string(forKey: "updatesRestartFrom") != build else { return false }
        guard let marked = defaults.object(forKey: "updatesRestart") as? Date else { return false }
        return (0..<300).contains(now.timeIntervalSince(marked))
    }
}

/// Decides when to look for a new version and when to put it in place.
@MainActor
@Observable
public final class Updater {
    public static let releases = Strings.About.sourcePage.appending(path: "releases")
    /// For whoever wants to go back to it from a nightly version.
    public static let stable = releases.appending(path: "latest/download/FreeSky.dmg")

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
    /// No other FreeSky runs. Whoever uses that one would lose it, or have it replaced below them.
    @ObservationIgnored private let isAlone: () -> Bool
    @ObservationIgnored private var unusedSince: TimeInterval
    @ObservationIgnored private let started: Date
    @ObservationIgnored private var last: (at: Date, soon: Bool)?
    private var settings: Updates?
    /// What is under way was asked of the other channel.
    @ObservationIgnored private var isOutdated = false
    /// What is under way or ready is a nightly version.
    @ObservationIgnored private var isNightly = false
    /// It restarts on its own account, and lets it be when somebody comes.
    @ObservationIgnored private var isRestartingUnasked = false
    /// Logged once per distinct blocker while a ready update waits.
    @ObservationIgnored private var heldBecause: String?

    /// `engine`: nil where FreeSky never updates itself, because of its place or of who has built it.
    /// The default clock advances while the Mac sleeps, unlike `systemUptime`.
    public init(
        version: String = AppVersion.short ?? "", engine: (any UpdateEngine)? = nil, place: UpdatePlace = .good,
        memory: UpdateMemory = UpdateMemory(), isAlone: @escaping () -> Bool = { true },
        now: @escaping () -> Date = { Date() },
        uptime: @escaping () -> TimeInterval = { Double(clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW)) / 1_000_000_000 }
    ) {
        self.version = version
        self.engine = engine
        self.memory = memory
        self.isAlone = isAlone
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

    /// A nightly version runs, but only stable ones are wanted. It stays until one of those is newer.
    public var isAhead: Bool {
        guard settings?.channel == .stable, version.contains("-nightly.") else { return false }
        return switch state {
        case .current, .checking, .failed: true
        case .ownBuild, .misplaced, .found, .downloading, .ready, .needsNewerSystem: false
        }
    }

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
            guard isOther else { return }
            if readyVersion == nil {
                isOutdated = true
                if isUnwanted { state = .checking }
            } else if isUnwanted {
                replace()
            }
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

    /// The user wants it now, whatever that ends.
    public func restart() {
        if readyVersion != nil { install(unasked: false) }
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
            let alone = isAlone()
            if UpdateRules.mayRestart(use, unusedFor: uptime() - unusedSince), alone {
                heldBecause = nil
                install(unasked: true)
            } else {
                let reason = use.isAny ? use.reasons.joined(separator: ", ") : !alone ? "another copy" : nil
                let previous = heldBecause
                heldBecause = reason
                if let reason, reason != previous {
                    Log.updates.notice("Waiting to update: \(reason, privacy: .public)")
                }
            }
        } else if canCheck, UpdateRules.isCheckDue(now: now(), started: started, last: last) {
            begin(gets: true)
        }
    }

    /// Asked before the application ends. Between the decision and now somebody may have come.
    public func mayQuit() -> Bool {
        guard isRestartingUnasked, use().isAny else { return true }
        callOff()
        // The new version is got once more.
        replace()
        return false
    }

    /// The user has chosen it, perhaps between the decision and now. They have not asked for a restart.
    public func quitWasChosen() {
        guard isRestartingUnasked else { return }
        callOff()
        engine?.letGo()
    }

    /// Asked once it may quit. True if that has to wait for `end`: the installer hears only a little later that it is
    /// not wanted any more, and until then it starts FreeSky again after whatever ends it.
    public func holdsEnd(until end: @escaping () -> Void) -> Bool { engine?.holdsEnd(until: end) ?? false }

    /// The installer has its orders by now, so whoever calls this also has to let go of what is ready.
    private func callOff() {
        isRestartingUnasked = false
        heldBecause = nil
        memory.markRestart(nil)
    }

    /// Whoever leaves the nightly versions gets no other one of them.
    private var isUnwanted: Bool { isNightly && settings?.channel != .nightly }

    /// What is ready is let go. Something else may take its place.
    private func replace() {
        isOutdated = false
        guard !isAutomatic else { return begin(gets: true) }
        engine?.letGo()
        state = .current(checked: nil)
        memory.checked = nil
    }

    private func begin(gets: Bool) {
        (state, isNightly, isOutdated) = (.checking, false, false)
        engine?.check(settings?.channel ?? .stable, gets: gets)
    }

    private func install(unasked: Bool) {
        isRestartingUnasked = unasked
        memory.markRestart(now())
        engine?.install()
    }

    private func heard(_ event: UpdateEvent) {
        switch event {
        case .downloading(let version, let isNightly, let page):
            self.isNightly = isNightly
            // Until it is ready there is no way to stop it.
            if !isUnwanted { (state, notes) = (.downloading(version), page ?? Self.releases) }
            return
        case .ready where isUnwanted:
            return replace()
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
        heldBecause = nil
        // What came and could not be used would be downloaded again every hour.
        last = (now(), event == .failed(.unreachable))
        if case .current(let checked) = state { memory.checked = checked } else { memory.checked = nil }
        // Of the other channel nothing is known yet.
        if isOutdated, readyVersion == nil { replace() }
    }
}
