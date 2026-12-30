import AppKit
import FreeSkyKit
@preconcurrency import Sparkle

/// Gets and installs new versions with Sparkle.
///
/// Everything goes the way that Sparkle has for updates nobody watches: it alone never shows a window, never
/// asks for a password and installs without a sign of itself. What there is to see, `Updater` tells the settings.
@MainActor
final class SparkleEngine: NSObject, UpdateEngine {
    var onEvent: ((UpdateEvent) -> Void)?

    private let silent = SilentUserDriver()
    private var updater: SPUUpdater?
    private var channel = UpdateChannel.stable
    private var gets = false
    private var found: SUAppcastItem?
    /// Said once the check is over: before that, Sparkle takes no new one.
    private var outcome: UpdateEvent?
    private var putInPlace: (() -> Void)?

    override init() {
        super.init()
        let updater = SPUUpdater(hostBundle: .main, applicationBundle: .main, userDriver: silent, delegate: self)
        // The version, too, is nobody's business.
        updater.userAgentString = "FreeSky"
        silent.onRefused = { [weak self] in self?.outcome = .failed(.notInstalled) }
        do {
            try updater.start()
            self.updater = updater
        } catch {
            Log.updates.error("The updater did not start: \(error.localizedDescription, privacy: .public)")
        }
    }

    func check(_ channel: UpdateChannel, gets: Bool) {
        guard let updater, !updater.sessionInProgress else {
            Log.updates.error("The updater cannot look for a new version now")
            onEvent?(.failed(.notInstalled))
            return
        }
        self.channel = channel
        self.gets = gets
        (found, outcome, putInPlace) = (nil, nil, nil)
        if gets {
            // Info.plist lets it download at once what it finds.
            updater.checkForUpdatesInBackground()
        } else {
            updater.checkForUpdateInformation()
        }
    }

    func install() {
        Log.updates.notice("Restarting to update")
        putInPlace?()
    }

    private func page(_ item: SUAppcastItem) -> URL? {
        [item.fullReleaseNotesURL, item.releaseNotesURL, item.infoURL].compactMap(\.self).first { $0.scheme == "https" }
    }

    /// What went wrong, as far as it makes a difference to the user. The log has the rest.
    static func failure(_ error: NSError) -> UpdateFailure {
        let causes = causes(of: error).filter { $0.domain == SUSparkleErrorDomain }
            .compactMap { SUError(rawValue: Int32($0.code)) }
        // A wrong signature can be the reason for a failed installation, and then it is what has to be said. The type is
        // for the compiler of Xcode 26, which does not find it out.
        let forgeries: Set<SUError> = [.signatureError, .validationError, .appcastParseError, .appcastError]
        if !forgeries.isDisjoint(with: causes) { return .notGenuine }
        return causes.first == .downloadError ? .unreachable : .notInstalled
    }

    /// Those that Sparkle takes besides the finished versions, which have none and are for everybody. The list is signed
    /// with it, so that nobody can bring a nightly to those who have not asked for one.
    nonisolated static func channels(for channel: UpdateChannel) -> Set<String> {
        channel == .nightly ? ["nightly"] : []
    }

    private static func causes(of error: NSError) -> [NSError] {
        Array(sequence(first: error) { $0.userInfo[NSUnderlyingErrorKey] as? NSError })
    }
}

extension SparkleEngine: SPUUpdaterDelegate {
    func feedURLString(for updater: SPUUpdater) -> String? {
        #if FREESKY_TEST_UPDATES
        UpdateTrial.feed
        #else
        channel.feed.absoluteString
        #endif
    }

    func allowedChannels(for updater: SPUUpdater) -> Set<String> { Self.channels(for: channel) }

    func updater(_ updater: SPUUpdater, didFindValidUpdate item: SUAppcastItem) {
        Log.updates.notice("Found \(item.displayVersionString, privacy: .public)")
        found = item
        if gets { onEvent?(.downloading(item.displayVersionString, notes: page(item))) }
    }

    func updater(
        _ updater: SPUUpdater, willInstallUpdateOnQuit item: SUAppcastItem,
        immediateInstallationBlock immediateInstallHandler: @escaping () -> Void
    ) -> Bool {
        Log.updates.notice("\(item.displayVersionString, privacy: .public) is ready")
        putInPlace = immediateInstallHandler
        onEvent?(.ready(item.displayVersionString))
        // `Updater` says when. If the application ends before, Sparkle installs it then.
        return true
    }

    func updater(_ updater: SPUUpdater, didFinishUpdateCycleFor updateCheck: SPUUpdateCheck, error: (any Error)?) {
        onEvent?(outcome ?? result(error as NSError?))
    }

    private func result(_ error: NSError?) -> UpdateEvent {
        guard let error else {
            guard let found, !gets else { return .failed(.notInstalled) }
            return .found(found.displayVersionString, notes: page(found))
        }
        guard error.domain == SUSparkleErrorDomain, error.code == Int(SUError.noUpdateError.rawValue) else {
            let text = Self.causes(of: error).map { "\($0.domain) \($0.code): \($0.localizedDescription)" }
                .joined(separator: "; ")
            Log.updates.error("The update failed: \(text, privacy: .public)")
            return .failed(Self.failure(error))
        }
        let latest = error.userInfo[SPULatestAppcastItemFoundKey] as? SUAppcastItem
        let reason = (error.userInfo[SPUNoUpdateFoundReasonKey] as? NSNumber)
            .flatMap { SPUNoUpdateFoundReason(rawValue: $0.int32Value) }
        if reason == .systemIsTooOld, let latest { return .needsNewerSystem(latest.displayVersionString) }
        return .nothingNew
    }
}

/// What Sparkle would show in windows of its own. `SparkleEngine` hears of all of it otherwise, except for what
/// Sparkle does not want to do unwatched. That is refused here: some of it would end in asking for a password.
@MainActor
private final class SilentUserDriver: NSObject, SPUUserDriver {
    var onRefused: (() -> Void)?

    func show(_ request: SPUUpdatePermissionRequest, reply: @escaping (SUUpdatePermissionResponse) -> Void) {
        reply(SUUpdatePermissionResponse(automaticUpdateChecks: false, sendSystemProfile: false))
    }

    func showUpdateFound(
        with item: SUAppcastItem, state: SPUUserUpdateState, reply: @escaping (SPUUserUpdateChoice) -> Void
    ) {
        Log.updates.error("Not installed: Sparkle wants to ask about \(item.displayVersionString, privacy: .public)")
        onRefused?()
        reply(.dismiss)
    }

    func showReady(toInstallAndRelaunch reply: @escaping (SPUUserUpdateChoice) -> Void) { reply(.dismiss) }
    func showUpdateNotFoundWithError(_ error: any Error, acknowledgement: @escaping () -> Void) { acknowledgement() }
    func showUpdaterError(_ error: any Error, acknowledgement: @escaping () -> Void) { acknowledgement() }
    func showUpdateInstalledAndRelaunched(_ relaunched: Bool, acknowledgement: @escaping () -> Void) { acknowledgement() }

    func showUserInitiatedUpdateCheck(cancellation: @escaping () -> Void) {}
    func showUpdateReleaseNotes(with downloadData: SPUDownloadData) {}
    func showUpdateReleaseNotesFailedToDownloadWithError(_ error: any Error) {}
    func showDownloadInitiated(cancellation: @escaping () -> Void) {}
    func showDownloadDidReceiveExpectedContentLength(_ expectedContentLength: UInt64) {}
    func showDownloadDidReceiveData(ofLength length: UInt64) {}
    func showDownloadDidStartExtractingUpdate() {}
    func showExtractionReceivedProgress(_ progress: Double) {}
    func showInstallingUpdate(
        withApplicationTerminated applicationTerminated: Bool, retryTerminatingApplication: @escaping () -> Void
    ) {}
    func dismissUpdateInstallation() {}
}
