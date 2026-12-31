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
    private var order = (channel: UpdateChannel.stable, gets: false)
    /// Somebody waits for what comes of it. While something is let go, too.
    private var isAwaited = false
    private var found: SUAppcastItem?
    /// Said once the check is over: before that, Sparkle takes no new one.
    private var outcome: UpdateEvent?
    private var putInPlace: (() -> Void)?
    private var isLettingGo = false
    /// What was ready may still be there, waiting for the end of the application.
    private var isLeftover = false
    private var looks = 0
    /// The application waits for this to end.
    private var end: (() -> Void)?

    /// `starts`: false in tests, where Sparkle would look for new versions of the program that runs them.
    init(starts: Bool = true) {
        super.init()
        silent.onRefused = { [weak self] in self?.outcome = .failed(.notInstalled) }
        silent.onLeftover = { [weak self] in self.map { ($0.isLettingGo, $0.isLeftover) = (true, true) } }
        if starts { start() }
    }

    private func start() {
        let new = SPUUpdater(hostBundle: .main, applicationBundle: .main, userDriver: silent, delegate: self)
        // The version, too, is nobody's business.
        new.userAgentString = "FreeSky"
        do {
            try new.start()
            updater = new
        } catch {
            Log.updates.error("The updater did not start: \(error.localizedDescription, privacy: .public)")
        }
    }

    func check(_ channel: UpdateChannel, gets: Bool) {
        order = (channel, gets)
        isAwaited = true
        letGo()
        if !isLettingGo { begin() }
    }

    private func begin() {
        (found, outcome, putInPlace, looks) = (nil, nil, nil, 0)
        // Whatever it was that kept it from starting may be over.
        if updater == nil { start() }
        guard let updater else { return tell(.failed(.broken)) }
        // FreeSky has no "never this one". Sparkle would remember it of everything that is refused or let go.
        for key in ["SUSkippedVersion", "SUSkippedMajorVersion", "SUSkippedMajorSubreleaseVersion"] {
            UserDefaults.standard.removeObject(forKey: key)
        }
        if order.gets {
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

    /// Sparkle's installer waits for the end of the application, and takes orders from one at a time. So this round has to
    /// be over first, which it is when Sparkle hears that FreeSky may not restart now. The next one finds the installer
    /// and sends it away.
    func letGo() {
        guard let putInPlace else { return }
        Log.updates.notice("Letting go of what is ready")
        (self.putInPlace, isLettingGo, isLeftover, looks) = (nil, true, true, 0)
        putInPlace()
    }

    func holdsEnd(until end: @escaping () -> Void) -> Bool {
        guard isLettingGo else { return false }
        self.end = end
        return true
    }

    /// Once more, until it is not found any longer.
    private func goOnLettingGo() {
        // It is gone, and the application need not wait any longer than for that.
        if !isLeftover, let end { return end() }
        Task {
            // The installer is a program of its own, and needs a moment to hear that the round is over, or to go.
            try? await Task.sleep(for: .seconds(1))
            if isLeftover, looks < 5 {
                (isLeftover, looks) = (false, looks + 1)
                updater?.checkForUpdatesInBackground()
                return
            }
            isLettingGo = false
            if let end { return end() }
            guard isAwaited else { return }
            if isLeftover { tell(.failed(.notInstalled)) } else { begin() }
        }
    }

    private func page(_ item: SUAppcastItem) -> URL? {
        [item.fullReleaseNotesURL, item.releaseNotesURL, item.infoURL].compactMap(\.self).first { $0.scheme == "https" }
    }

    /// What went wrong, as far as it makes a difference to the user. The log has the rest. `room`: what is left on the
    /// disk, in bytes.
    static func failure(_ error: NSError, room: Int64? = nil) -> UpdateFailure {
        let causes = causes(of: error)
        if causes.contains(where: isWithoutRoom) { return .noRoom }
        let codes = causes.filter { $0.domain == SUSparkleErrorDomain }.compactMap { SUError(rawValue: Int32($0.code)) }
        // The login page of a hotel, for example. There is no code of its own for "not signed at all".
        if codes.first == .appcastParseError,
           causes.contains(where: { $0.localizedDescription.contains("there is no EdDSA signature in the appcast") }) {
            return .unreachable
        }
        // A wrong signature can be the reason for a failed installation, and then it is what has to be said. The type
        // is for the compiler of Xcode 26, which does not find it out.
        let forgeries: Set<SUError> = [.signatureError, .validationError, .appcastParseError, .appcastError]
        if !forgeries.isDisjoint(with: codes) { return .notGenuine }
        if codes.first == .downloadError { return .unreachable }
        // The installer is a program of its own and does not say why it could not unpack it.
        if let room, room < 200_000_000 { return .noRoom }
        return .notInstalled
    }

    private static func isWithoutRoom(_ error: NSError) -> Bool {
        switch (error.domain, error.code) {
        case (NSPOSIXErrorDomain, Int(ENOSPC)), (NSPOSIXErrorDomain, Int(EDQUOT)): true
        case (NSCocoaErrorDomain, NSFileWriteOutOfSpaceError): true
        // Into a folder of the user's own.
        case (NSURLErrorDomain, NSURLErrorCannotCreateFile), (NSURLErrorDomain, NSURLErrorCannotWriteToFile): true
        default: false
        }
    }

    private static var room: Int64? {
        try? FileManager.default.temporaryDirectory
            .resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
            .volumeAvailableCapacityForImportantUsage
    }

    /// Those that Sparkle takes besides the stable versions, which have none and are for everybody. The list is signed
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
        order.channel.feed.absoluteString
        #endif
    }

    func allowedChannels(for updater: SPUUpdater) -> Set<String> { Self.channels(for: order.channel) }

    /// Asked before it puts something in place at once.
    func updaterShouldRelaunchApplication(_ updater: SPUUpdater) -> Bool { !isLettingGo }

    /// While something is let go, nothing new is wanted.
    func updater(
        _ updater: SPUUpdater, shouldProceedWithUpdate item: SUAppcastItem, updateCheck: SPUUpdateCheck
    ) throws {
        if isLettingGo { throw CancellationError() }
    }

    func updater(_ updater: SPUUpdater, didFindValidUpdate item: SUAppcastItem) {
        // Also what is let go is found once more.
        guard !isLettingGo else { return }
        Log.updates.notice("Found \(item.displayVersionString, privacy: .public)")
        found = item
        if order.gets {
            onEvent?(.downloading(item.displayVersionString, isNightly: item.channel != nil, notes: page(item)))
        }
    }

    func updater(
        _ updater: SPUUpdater, willInstallUpdateOnQuit item: SUAppcastItem,
        immediateInstallationBlock immediateInstallHandler: @escaping () -> Void
    ) -> Bool {
        Log.updates.notice("\(item.displayVersionString, privacy: .public) is ready")
        putInPlace = immediateInstallHandler
        tell(.ready(item.displayVersionString))
        // `Updater` says when. If the application ends before, Sparkle installs it then.
        return true
    }

    func updater(_ updater: SPUUpdater, didFinishUpdateCycleFor updateCheck: SPUUpdateCheck, error: (any Error)?) {
        if isLettingGo { return goOnLettingGo() }
        // The installer may have ended by itself. What was ready can then not be put in place through this round any
        // more, and to let go of it would wait for ever.
        putInPlace = nil
        tell(outcome ?? result(error as NSError?))
    }

    private func tell(_ event: UpdateEvent) {
        isAwaited = false
        onEvent?(event)
    }

    private func result(_ error: NSError?) -> UpdateEvent {
        guard let error else {
            guard let found, !order.gets else { return .failed(.notInstalled) }
            return .found(found.displayVersionString, notes: page(found))
        }
        guard error.domain == SUSparkleErrorDomain, error.code == Int(SUError.noUpdateError.rawValue) else {
            let text = Self.causes(of: error).map { "\($0.domain) \($0.code): \($0.localizedDescription)" }
                .joined(separator: "; ")
            let failure = Self.failure(error, room: Self.room), name = String(describing: failure)
            Log.updates.error("The update failed (\(name, privacy: .public)): \(text, privacy: .public)")
            return .failed(failure)
        }
        let latest = error.userInfo[SPULatestAppcastItemFoundKey] as? SUAppcastItem
        let reason = (error.userInfo[SPUNoUpdateFoundReasonKey] as? NSNumber)
            .flatMap { SPUNoUpdateFoundReason(rawValue: $0.int32Value) }
        if reason == .systemIsTooOld, let latest { return .needsNewerSystem(latest.displayVersionString) }
        Log.updates.notice("There is nothing new")
        return .nothingNew
    }
}

/// What Sparkle would show in windows of its own. `SparkleEngine` hears of all of it otherwise, except for what
/// Sparkle does not want to do unwatched. That is refused here: some of it would end in asking for a password.
@MainActor
private final class SilentUserDriver: NSObject, SPUUserDriver {
    var onRefused: (() -> Void)?
    /// Something from before is ready, and nobody wants it any more.
    var onLeftover: (() -> Void)?

    func show(_ request: SPUUpdatePermissionRequest, reply: @escaping (SUUpdatePermissionResponse) -> Void) {
        reply(SUUpdatePermissionResponse(automaticUpdateChecks: false, sendSystemProfile: false))
    }

    func showUpdateFound(
        with item: SUAppcastItem, state: SPUUserUpdateState, reply: @escaping (SPUUserUpdateChoice) -> Void
    ) {
        if state.stage == .installing {
            Log.updates.notice("Let go of \(item.displayVersionString, privacy: .public)")
            onLeftover?()
        } else {
            Log.updates.error("Not installed: Sparkle wants to ask about \(item.displayVersionString, privacy: .public)")
            onRefused?()
        }
        // With `.dismiss` it would ask the same at every check until the next start, instead of looking.
        reply(.skip)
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
