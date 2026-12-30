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
    /// Sooner, as nothing is known yet. Most often the network was away.
    public static let intervalAfterFailure: TimeInterval = 60 * 60
    /// The start has enough to do.
    public static let delayAfterStart: TimeInterval = 60 / hurry

    public static func mayRestart(_ use: AppUse, unusedFor: TimeInterval) -> Bool {
        !use.isAny && unusedFor >= quiet
    }

    /// `last`: since this start. A clock that was put back counts as due, or it could take years.
    public static func isCheckDue(now: Date, started: Date, last: (at: Date, failed: Bool)?) -> Bool {
        guard let last else { return now >= started + delayAfterStart || now < started }
        return now >= last.at + (last.failed ? intervalAfterFailure : interval) || now < last.at
    }
}

public extension UpdateChannel {
    /// Where the list of new versions is. The nightly one has a finished version too, when that is newer.
    var feed: URL {
        let releases = "https://github.com/stefanodecillis/freesky/releases"
        return switch self {
        case .stable: URL(string: "\(releases)/latest/download/appcast.xml")!
        case .nightly: URL(string: "\(releases)/download/nightly/appcast.xml")!
        }
    }
}
