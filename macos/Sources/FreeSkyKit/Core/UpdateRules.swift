import Foundation

/// What says that somebody uses FreeSky, or has something in it that a restart would take away.
public struct AppUse: Equatable, Sendable {
    public var session = SessionState.idle
    /// Whether something may be done, or for anything that it needs to know.
    public var isAsking = false
    public var isCapturing = false
    public var isBarOpen = false
    /// Words that were typed and not sent. They would be gone.
    public var hasDraft = false
    public var isMenuOpen = false
    public var isSettingsOpen = false
    public var isSetupOpen = false
    public var isConnecting = false
    /// Of what listening on this Mac needs.
    public var isDownloading = false

    public init() {}

    public var isAny: Bool {
        session != .idle || isAsking || isCapturing || isBarOpen || hasDraft || isMenuOpen || isSettingsOpen
            || isSetupOpen || isConnecting || isDownloading
    }

    /// What currently keeps a ready update from restarting FreeSky, for logs.
    public var reasons: [String] {
        var active: [String] = []
        if session != .idle { active.append("session \(session.rawValue)") }
        if isAsking { active.append("asking") }
        if isCapturing { active.append("capturing") }
        if isBarOpen { active.append("bar open") }
        if hasDraft { active.append("draft") }
        if isMenuOpen { active.append("menu open") }
        if isSettingsOpen { active.append("settings open") }
        if isSetupOpen { active.append("setup open") }
        if isConnecting { active.append("connecting") }
        if isDownloading { active.append("downloading") }
        return active
    }
}

/// When FreeSky looks for a new version, and when it may restart to put one in place.
public enum UpdateRules {
    /// For trying it on a real Mac, which should not take all day.
    public static var hurry: Double {
        #if FREESKY_TEST_UPDATES
        20
        #else
        1
        #endif
    }

    /// Whoever has just closed the bar may open it again.
    public static let quiet: TimeInterval = 5 * 60 / hurry
    public static let interval: TimeInterval = 6 * 60 * 60
    /// While the network is away.
    public static let intervalOffline: TimeInterval = 60 * 60
    /// The start has enough to do.
    public static let delayAfterStart: TimeInterval = 60 / hurry

    public static func mayRestart(_ use: AppUse, unusedFor: TimeInterval) -> Bool {
        !use.isAny && unusedFor >= quiet
    }

    /// `last`: since this start. A clock that was put back counts as due, or it could take years.
    public static func isCheckDue(now: Date, started: Date, last: (at: Date, soon: Bool)?) -> Bool {
        guard let last else { return now >= started + delayAfterStart || now < started }
        return now >= last.at + (last.soon ? intervalOffline : interval) || now < last.at
    }
}

public extension UpdateChannel {
    /// Where the list of new versions is. The nightly one has a stable version too, when that is newer.
    var feed: URL {
        let releases = "https://github.com/stefanodecillis/freesky/releases"
        return switch self {
        case .stable: URL(string: "\(releases)/latest/download/appcast.xml")!
        case .nightly: URL(string: "\(releases)/download/nightly/appcast.xml")!
        }
    }
}
