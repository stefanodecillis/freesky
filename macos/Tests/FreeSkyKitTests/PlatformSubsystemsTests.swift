import Carbon
import CFreeSky
@preconcurrency import AVFoundation
import XCTest
@testable import FreeSkyKit

final class PlatformSubsystemsTests: XCTestCase {
    // MARK: - Permissions

    private actor FakePermissionBackend: PermissionSystemBackend {
        var statuses: [Permission: PermissionStatus]
        var grantOnRequest: Set<Permission>
        var openedSettings: [Permission] = []
        var requestCount: [Permission: Int] = [:]
        private let asks: Bool

        init(statuses: [Permission: PermissionStatus], grantOnRequest: Set<Permission> = [], asks: Bool = false) {
            self.statuses = statuses
            self.grantOnRequest = grantOnRequest
            self.asks = asks
        }

        func isAsking() async -> Bool { asks }

        func status(for permission: Permission) async -> PermissionStatus {
            statuses[permission] ?? .notDetermined
        }

        func request(_ permission: Permission) async -> PermissionStatus {
            requestCount[permission, default: 0] += 1
            if grantOnRequest.contains(permission) {
                statuses[permission] = .granted
                return .granted
            }
            statuses[permission] = .denied
            return .denied
        }

        func openSystemSettings(for permission: Permission) async {
            openedSettings.append(permission)
        }
    }

    func testPermissionFlowAndSettingsURLs() async {
        let backend = FakePermissionBackend(
            statuses: [
                .screenCapture: .notDetermined,
                .accessibility: .denied,
                .microphone: .granted,
                .inputControl: .notDetermined,
            ],
            grantOnRequest: [.screenCapture]
        )
        let coordinator = PermissionCoordinator(backend: backend)

        let screenResult = await coordinator.request(.screenCapture)
        XCTAssertEqual(screenResult, .granted)

        let axResult = await coordinator.request(.accessibility)
        XCTAssertEqual(axResult, .denied)
        let opened = await backend.openedSettings
        XCTAssertEqual(opened, [.accessibility])

        let micResult = await coordinator.request(.microphone)
        XCTAssertEqual(micResult, .granted)
        let micRequests = await backend.requestCount[.microphone]
        XCTAssertNil(micRequests)

        XCTAssertTrue(PermissionCoordinator.settingsURL(for: .screenCapture).absoluteString.contains("Privacy_ScreenCapture"))
        XCTAssertTrue(PermissionCoordinator.settingsURL(for: .accessibility).absoluteString.contains("Privacy_Accessibility"))
        XCTAssertTrue(PermissionCoordinator.settingsURL(for: .microphone).absoluteString.contains("Privacy_Microphone"))
    }

    /// Its question has a button that leads there, and System Settings would cover it.
    func testSystemSettingsOpenOnlyWhereMacOSDoesNotAsk() async {
        for asks in [true, false] {
            for permission in [Permission.screenCapture, .accessibility] {
                let backend = FakePermissionBackend(statuses: [:], asks: asks)
                let coordinator = PermissionCoordinator(backend: backend)
                let first = await coordinator.request(permission)
                XCTAssertEqual(first, .denied)
                var opened = await backend.openedSettings
                XCTAssertEqual(opened, asks ? [] : [permission], "A click must do something")
                _ = await coordinator.request(permission)
                opened = await backend.openedSettings
                XCTAssertEqual(opened.last, permission, "macOS does not ask twice")
            }
            let backend = FakePermissionBackend(statuses: [:], asks: asks)
            _ = await PermissionCoordinator(backend: backend).request(.microphone)
            let opened = await backend.openedSettings
            XCTAssertEqual(opened, [], "Whoever has just said no does not want to see it")
        }
    }

    private func event(_ id: Int, in kind: Int = Int(kCoreEventClass), to pid: pid_t? = nil) -> NSAppleEventDescriptor {
        NSAppleEventDescriptor(
            eventClass: AEEventClass(kind), eventID: AEEventID(id),
            targetDescriptor: pid.map(NSAppleEventDescriptor.init(processIdentifier:)),
            returnID: AEReturnID(kAutoGenerateReturnID), transactionID: AETransactionID(kAnyTransactionID)
        )
    }

    /// Whoever quits FreeSky any other way wants it to stay away.
    @MainActor
    func testOnlyThePermissionsOfSystemSettingsBringItBack() {
        let quit = event(Int(kAEQuitApplication))
        let page = SystemSettings.page + "Contents/MacOS/SecurityPrivacyExtension"
        XCTAssertTrue(FileManager.default.isExecutableFile(atPath: page), "This macOS has it elsewhere")
        XCTAssertTrue(SystemSettings.isEnding(by: quit) { _ in page })
        XCTAssertFalse(SystemSettings.isEnding(by: event(Int(kAEReopenApplication))) { _ in page })
        XCTAssertFalse(SystemSettings.isEnding(by: nil) { _ in page }, "Quit in the menu of FreeSky sends nothing")
        for other in ["loginwindow.app/Contents/MacOS/loginwindow", "Dock.app/Contents/MacOS/Dock"] {
            XCTAssertFalse(SystemSettings.isEnding(by: quit) { _ in "/System/Library/CoreServices/" + other })
        }
        XCTAssertFalse(SystemSettings.isEnding(by: quit) { _ in nil })
    }

    @MainActor
    func testAnEventTellsWhoSentIt() throws {
        final class Receiver: NSObject {
            var sender: String?
            @objc func take(_ event: NSAppleEventDescriptor, reply: NSAppleEventDescriptor) {
                sender = SystemSettings.sender(of: event)
            }
        }
        let (kind, id, receiver) = (0x4653_6B79, 0x7465_7374, Receiver())
        let manager = NSAppleEventManager.shared()
        manager.setEventHandler(
            receiver, andSelector: #selector(Receiver.take), forEventClass: AEEventClass(kind), andEventID: AEEventID(id)
        )
        defer { manager.removeEventHandler(forEventClass: AEEventClass(kind), andEventID: AEEventID(id)) }
        try event(id, in: kind, to: getpid()).sendEvent(options: .noReply, timeout: 1)
        let end = Date().addingTimeInterval(5)
        while receiver.sender == nil, Date() < end { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }
        XCTAssertEqual(
            receiver.sender.map { URL(fileURLWithPath: $0).resolvingSymlinksInPath() },
            URL(fileURLWithPath: CommandLine.arguments[0]).resolvingSymlinksInPath()
        )
    }

    // MARK: - Screen Capture Manager Fakes & Tests

    private final class FakeStreamHandle: DisplayStreamHandle, @unchecked Sendable {
        let displayID: DisplayId
        private let lock = NSLock()
        private(set) var stopped = false
        private(set) var lastExcluded: Set<String>
        let emit: @Sendable (CapturedFrame) -> Void
        let fail: @Sendable (Error) -> Void

        init(
            displayID: DisplayId,
            excluded: Set<String>,
            onFrame: @escaping @Sendable (CapturedFrame) -> Void,
            onStoppedWithError: @escaping @Sendable (Error) -> Void
        ) {
            self.displayID = displayID
            self.lastExcluded = excluded
            self.emit = onFrame
            self.fail = onStoppedWithError
        }

        func updateExcluded(_ set: Set<String>) {
            lock.withLock { lastExcluded = set }
        }

        var currentExcluded: Set<String> {
            lock.withLock { lastExcluded }
        }

        var isStopped: Bool {
            lock.withLock { stopped }
        }

        func stop() async {
            lock.withLock { stopped = true }
        }
    }

    private actor FakeCaptureBackend: CaptureBackend {
        var displayList: [DisplayInfo]
        var streams: [DisplayId: FakeStreamHandle] = [:]
        var allCreatedHandles: [FakeStreamHandle] = []
        var filterUpdateCount = 0
        var failingDisplayIDs: Set<DisplayId> = []
        var coveredOnStart: Set<String>?
        var coveredOnFilterUpdate: Set<String>?
        var shouldFailFilterUpdate = false
        var firstFrame: CapturedFrame?

        private var suspendStartForDisplay: DisplayId?
        private var startEnteredContinuation: CheckedContinuation<Void, Never>?
        private var startResumeContinuation: CheckedContinuation<Void, Never>?

        init(displays: [DisplayInfo]) {
            self.displayList = displays
        }

        func setDisplays(_ list: [DisplayInfo]) {
            self.displayList = list
        }

        func setFailingDisplays(_ ids: Set<DisplayId>) {
            self.failingDisplayIDs = ids
        }

        func setCoverage(onStart: Set<String>?, onUpdate: Set<String>?, failUpdate: Bool = false) {
            self.coveredOnStart = onStart
            self.coveredOnFilterUpdate = onUpdate
            self.shouldFailFilterUpdate = failUpdate
        }

        func sendWhileStarting(_ frame: CapturedFrame) {
            firstFrame = frame
        }

        func suspendNextStart(for displayID: DisplayId) {
            suspendStartForDisplay = displayID
        }

        func waitUntilStartSuspended() async {
            if startResumeContinuation != nil { return }
            await withCheckedContinuation { cont in
                startEnteredContinuation = cont
            }
        }

        func resumeSuspendedStart() {
            startResumeContinuation?.resume()
            startResumeContinuation = nil
        }

        func displays() async throws -> [DisplayInfo] {
            displayList
        }

        func startStream(
            for display: DisplayInfo,
            options: CaptureOptions,
            excludedBundleIDs: Set<String>,
            onFrame: @escaping @Sendable (CapturedFrame) -> Void,
            onStoppedWithError: @escaping @Sendable (Error) -> Void
        ) async throws -> StartedDisplayStream {
            if let firstFrame { onFrame(firstFrame) }
            if suspendStartForDisplay == display.id {
                suspendStartForDisplay = nil
                await withCheckedContinuation { cont in
                    startResumeContinuation = cont
                    startEnteredContinuation?.resume()
                    startEnteredContinuation = nil
                }
            }
            if failingDisplayIDs.contains(display.id) {
                throw PlatformError.failed(message: "Simulated start failure for display \(display.id)")
            }
            let handle = FakeStreamHandle(
                displayID: display.id,
                excluded: excludedBundleIDs,
                onFrame: onFrame,
                onStoppedWithError: onStoppedWithError
            )
            streams[display.id] = handle
            allCreatedHandles.append(handle)
            let covered = coveredOnStart ?? excludedBundleIDs
            return StartedDisplayStream(handle: handle, coveredExcludedBundleIDs: covered)
        }

        func updateFilter(
            stream: any DisplayStreamHandle,
            display: DisplayInfo,
            excludedBundleIDs: Set<String>
        ) async throws -> Set<String> {
            filterUpdateCount += 1
            if shouldFailFilterUpdate {
                throw PlatformError.failed(message: "Filter update failed")
            }
            (stream as? FakeStreamHandle)?.updateExcluded(excludedBundleIDs)
            return coveredOnFilterUpdate ?? excludedBundleIDs
        }
    }

    func testCaptureManagerMultiDisplayExclusionAndDynamicDisplays() async throws {
        let d1 = DisplayInfo(id: 1, name: "Built-in", bounds: Rect(x: 0, y: 0, w: 1512, h: 982), scale: 2, primary: true)
        let d2 = DisplayInfo(id: 2, name: "External", bounds: Rect(x: 1512, y: 0, w: 2560, h: 1440), scale: 2, primary: false)
        let backend = FakeCaptureBackend(displays: [d1])
        let manager = ScreenCaptureManager(backend: backend, ownBundleID: "dev.freesky.FreeSky")

        final class FrameCollector: @unchecked Sendable {
            let lock = NSLock()
            var frames: [CapturedFrame] = []
            func add(_ frame: CapturedFrame) { lock.withLock { frames.append(frame) } }
            var all: [CapturedFrame] { lock.withLock { frames } }
        }
        let collector = FrameCollector()

        try await manager.startCapture(
            options: CaptureOptions(maxFps: 30, excludedApps: ["com.1password.1password"])
        ) { frame in
            collector.add(frame)
        }

        let activeBefore = await manager.activeDisplayIDs
        XCTAssertEqual(activeBefore, [1])
        let stream1 = await backend.streams[1]
        XCTAssertEqual(stream1?.currentExcluded, ["dev.freesky.FreeSky", "com.1password.1password"])

        // Unrelated app launch does not trigger filter churn; excluded app launch updates filter.
        await manager.handleAppLaunched(bundleID: "com.apple.TextEdit")
        var updates = await backend.filterUpdateCount
        XCTAssertEqual(updates, 0)
        await manager.handleAppLaunched(bundleID: "com.1password.1password")
        updates = await backend.filterUpdateCount
        XCTAssertEqual(updates, 1)

        // Emitting frames assigns monotonic sequence numbers per display.
        let sample = CapturedFrame(display: 1, seq: 0, width: 2, height: 2, stride: 8, pixels: Data(count: 16), cursor: nil)
        stream1?.emit(sample)
        stream1?.emit(sample)
        XCTAssertEqual(collector.all.map(\.seq), [1, 2])
        XCTAssertFalse(sample.debugDescription.contains("00"))

        // Adding a second display starts its stream; removing the first stops it.
        await backend.setDisplays([d1, d2])
        await manager.handleDisplaysChanged()
        let activeBoth = await manager.activeDisplayIDs
        XCTAssertEqual(activeBoth, [1, 2])

        await backend.setDisplays([d2])
        await manager.handleDisplaysChanged()
        let activeAfterRemove = await manager.activeDisplayIDs
        XCTAssertEqual(activeAfterRemove, [2])
        XCTAssertEqual(stream1?.isStopped, true)

        await manager.stopCapture()
        let activeStopped = await manager.activeDisplayIDs
        XCTAssertTrue(activeStopped.isEmpty)
    }

    func testStopCaptureDuringSuspendedStartStreamLeavesNoStreamRunning() async throws {
        let d1 = DisplayInfo(id: 1, name: "Built-in", bounds: Rect(x: 0, y: 0, w: 1512, h: 982), scale: 2, primary: true)
        let backend = FakeCaptureBackend(displays: [d1])
        let manager = ScreenCaptureManager(backend: backend, ownBundleID: "dev.freesky.FreeSky")

        await backend.suspendNextStart(for: 1)
        let startTask = Task {
            try await manager.startCapture(options: CaptureOptions(maxFps: 30, excludedApps: [])) { _ in }
        }

        // Wait until startStream is suspended inside the actor's `await`, then stop capture.
        await backend.waitUntilStartSuspended()
        await manager.stopCapture()
        await backend.resumeSuspendedStart()
        try await startTask.value

        let active = await manager.activeDisplayIDs
        XCTAssertTrue(active.isEmpty, "No stream may stay active after stopCapture")
        let created = await backend.allCreatedHandles
        XCTAssertEqual(created.count, 1)
        XCTAssertTrue(created[0].isStopped, "Stream returned after stopCapture must be stopped immediately")
    }

    func testFramesGetOutOnlyBetweenStartAndStop() async throws {
        let bounds = Rect(x: 0, y: 0, w: 1512, h: 982)
        let displays = [1, 2].map { DisplayInfo(id: $0, name: "D", bounds: bounds, scale: 2, primary: $0 == 1) }
        let backend = FakeCaptureBackend(displays: displays)
        let manager = ScreenCaptureManager(backend: backend, ownBundleID: "dev.freesky.FreeSky")
        let sample = CapturedFrame(display: 1, seq: 0, width: 2, height: 2, stride: 8, pixels: Data(count: 16), cursor: nil)
        await backend.sendWhileStarting(sample)

        final class Seqs: @unchecked Sendable {
            let lock = NSLock()
            var seqs: [UInt64] = []
            func add(_ seq: UInt64) { lock.withLock { seqs.append(seq) } }
            var all: [UInt64] { lock.withLock { seqs } }
        }
        let options = CaptureOptions(maxFps: 30, excludedApps: [])

        // On a still screen the picture that comes before the start returns is the only one.
        let got = Seqs()
        try await manager.startCapture(options: options) { got.add($0.seq) }
        XCTAssertEqual(got.all, [1, 1], "One from each display")
        await manager.stopCapture()
        for handle in await backend.allCreatedHandles {
            handle.emit(sample)
            XCTAssertTrue(handle.isStopped)
        }
        XCTAssertEqual(got.all, [1, 1], "Nothing may arrive after the stop")

        // Stopped half way: one display runs already, the other is still starting.
        let late = Seqs()
        await backend.suspendNextStart(for: 2)
        let start = Task { try await manager.startCapture(options: options) { late.add($0.seq) } }
        await backend.waitUntilStartSuspended()
        await manager.stopCapture()
        let before = late.all
        await backend.resumeSuspendedStart()
        try await start.value
        let handles = await backend.allCreatedHandles
        XCTAssertEqual(handles.count, 4)
        for handle in handles {
            handle.emit(sample)
            XCTAssertTrue(handle.isStopped)
        }
        XCTAssertEqual(late.all, before, "Nothing may arrive from a start that was stopped")
        let active = await manager.activeDisplayIDs
        XCTAssertTrue(active.isEmpty)
    }

    func testPartialDisplayStartFailureStopsAlreadyStartedStreams() async {
        let d1 = DisplayInfo(id: 1, name: "Built-in", bounds: Rect(x: 0, y: 0, w: 1512, h: 982), scale: 2, primary: true)
        let d2 = DisplayInfo(id: 2, name: "Broken", bounds: Rect(x: 1512, y: 0, w: 1920, h: 1080), scale: 1, primary: false)
        let backend = FakeCaptureBackend(displays: [d1, d2])
        await backend.setFailingDisplays([2])
        let manager = ScreenCaptureManager(backend: backend, ownBundleID: "dev.freesky.FreeSky")

        do {
            try await manager.startCapture(options: CaptureOptions(maxFps: 30, excludedApps: [])) { _ in }
            XCTFail("Expected startCapture to throw when display 2 fails")
        } catch {
            // Expected.
        }

        let active = await manager.activeDisplayIDs
        XCTAssertTrue(active.isEmpty)
        let created = await backend.allCreatedHandles
        XCTAssertEqual(created.count, 1)
        XCTAssertTrue(created[0].isStopped, "Display 1 stream must be rolled back when display 2 fails")
    }

    func testCaptureExclusionGuardAndUncoveredFrontmostFrameDropping() async throws {
        // Pure unit tests on CaptureExclusionGuard.
        var exclusionGuard = CaptureExclusionGuard(
            excludedBundleIDs: ["com.1password.1password"],
            filterCoveredBundleIDs: [],
            frontmostBundleID: "com.apple.Safari"
        )
        XCTAssertTrue(exclusionGuard.shouldDeliverFrame())
        XCTAssertFalse(exclusionGuard.shouldRefreshFilter(forBundleID: "com.apple.Safari"))
        XCTAssertTrue(exclusionGuard.shouldRefreshFilter(forBundleID: "com.1password.1password"))

        exclusionGuard.frontmostBundleID = "com.1password.1password"
        XCTAssertFalse(exclusionGuard.shouldDeliverFrame(), "Uncovered excluded frontmost app must drop frames")

        exclusionGuard.filterCoveredBundleIDs = ["com.1password.1password"]
        XCTAssertTrue(exclusionGuard.shouldDeliverFrame(), "Covered excluded frontmost app may deliver blanked frames")

        // Manager-level integration: excluded app activated before filter covers it drops frames;
        // once filter updates and covers it, frames resume; unhide also refreshes filter.
        let d1 = DisplayInfo(id: 1, name: "Built-in", bounds: Rect(x: 0, y: 0, w: 1512, h: 982), scale: 2, primary: true)
        let backend = FakeCaptureBackend(displays: [d1])
        await backend.setCoverage(onStart: ["dev.freesky.FreeSky"], onUpdate: [], failUpdate: true)
        let manager = ScreenCaptureManager(backend: backend, ownBundleID: "dev.freesky.FreeSky")

        final class Counter: @unchecked Sendable {
            let lock = NSLock()
            var count = 0
            func inc() { lock.withLock { count += 1 } }
            var value: Int { lock.withLock { count } }
        }
        let delivered = Counter()

        try await manager.startCapture(
            options: CaptureOptions(maxFps: 30, excludedApps: ["com.1password.1password"]),
            initialFrontmostBundleID: "com.apple.Safari"
        ) { _ in
            delivered.inc()
        }

        let maybeStream1 = await backend.streams[1]
        let stream1 = try XCTUnwrap(maybeStream1)
        let sample = CapturedFrame(display: 1, seq: 0, width: 2, height: 2, stride: 8, pixels: Data(count: 16), cursor: nil)

        stream1.emit(sample)
        XCTAssertEqual(delivered.value, 1)

        // Activate excluded app while filter update fails (still uncovered): frames must be dropped.
        await manager.handleAppActivated(bundleID: "com.1password.1password")
        stream1.emit(sample)
        XCTAssertEqual(delivered.value, 1, "Frame must be dropped while uncovered excluded app is frontmost")

        // Now allow filter update to succeed and cover 1Password, then trigger unhide refresh.
        await backend.setCoverage(
            onStart: ["dev.freesky.FreeSky"],
            onUpdate: ["dev.freesky.FreeSky", "com.1password.1password"],
            failUpdate: false
        )
        await manager.handleAppUnhidden(bundleID: "com.1password.1password")
        stream1.emit(sample)
        XCTAssertEqual(delivered.value, 2, "Frames resume once filter covers the excluded app")

        await manager.stopCapture()
    }

    func testStreamStoppedWithErrorRestartsWithBackoffAndStopsOnStopCapture() async throws {
        let d1 = DisplayInfo(id: 1, name: "Built-in", bounds: Rect(x: 0, y: 0, w: 1512, h: 982), scale: 2, primary: true)
        let backend = FakeCaptureBackend(displays: [d1])
        let manager = ScreenCaptureManager(
            backend: backend,
            ownBundleID: "dev.freesky.FreeSky",
            restartBackoffNanoseconds: [10_000_000, 20_000_000]
        )

        final class SeqCollector: @unchecked Sendable {
            let lock = NSLock()
            var seqs: [UInt64] = []
            func add(_ seq: UInt64) { lock.withLock { seqs.append(seq) } }
            var all: [UInt64] { lock.withLock { seqs } }
        }
        let collector = SeqCollector()

        try await manager.startCapture(options: CaptureOptions(maxFps: 30, excludedApps: [])) { frame in
            collector.add(frame.seq)
        }

        let maybeFirst = await backend.streams[1]
        let firstHandle = try XCTUnwrap(maybeFirst)
        let sample = CapturedFrame(display: 1, seq: 0, width: 2, height: 2, stride: 8, pixels: Data(count: 16), cursor: nil)
        firstHandle.emit(sample)

        // Simulate SCStreamDelegate.stream(_:didStopWithError:).
        firstHandle.fail(PlatformError.sessionLost(reason: "display sleep"))

        let deadline = Date().addingTimeInterval(2.0)
        while Date() < deadline {
            let createdCount = await backend.allCreatedHandles.count
            if createdCount >= 2 { break }
            try await Task.sleep(nanoseconds: 5_000_000)
        }

        let handles = await backend.allCreatedHandles
        XCTAssertEqual(handles.count, 2, "Stream should automatically restart after didStopWithError")
        let maybeSecond = await backend.streams[1]
        let secondHandle = try XCTUnwrap(maybeSecond)
        XCTAssertFalse(secondHandle === firstHandle)
        secondHandle.emit(sample)
        XCTAssertEqual(collector.all, [1, 2], "Sequence numbers continue monotonically after stream restart")

        await manager.stopCapture()
        let activeAfterStop = await manager.activeDisplayIDs
        XCTAssertTrue(activeAfterStop.isEmpty)
    }

    // MARK: - Accessibility Mapping

    func testAccessibilityRoleAndNameMapping() {
        XCTAssertEqual(AccessibilityRoleMapper.map(role: "AXTextField", subrole: "AXSecureTextField"), "password_field")
        XCTAssertEqual(AccessibilityRoleMapper.map(role: "AXButton", subrole: nil), "button")
        XCTAssertEqual(AccessibilityRoleMapper.map(role: "AXTextField", subrole: nil), "text_field")
        XCTAssertEqual(AccessibilityRoleMapper.map(role: "AXLink", subrole: nil), "link")
        XCTAssertEqual(AccessibilityRoleMapper.map(role: "AXMenuItem", subrole: nil), "menu_item")
        XCTAssertEqual(AccessibilityRoleMapper.map(role: "AXCheckBox", subrole: nil), "checkbox")
        XCTAssertEqual(AccessibilityRoleMapper.map(role: "AXRow", subrole: nil), "row")
        XCTAssertEqual(AccessibilityRoleMapper.map(role: "AXCell", subrole: nil), "cell")
        XCTAssertEqual(AccessibilityRoleMapper.map(role: "AXWebArea", subrole: nil), "web_area")

        XCTAssertEqual(
            AccessibilityNameResolver.resolve(title: "Save", description: "Desc", linkedLabel: "Label"),
            "Save"
        )
        XCTAssertEqual(
            AccessibilityNameResolver.resolve(title: "  ", description: "Submit order", linkedLabel: "Label"),
            "Submit order"
        )
        XCTAssertEqual(
            AccessibilityNameResolver.resolve(title: nil, description: "", linkedLabel: "Password"),
            "Password"
        )
        XCTAssertEqual(
            AccessibilityNameResolver.resolve(
                title: nil,
                description: nil,
                linkedLabel: nil,
                staticValue: "top-secret",
                isPasswordField: true
            ),
            ""
        )
    }

    // MARK: - Audio Resampling, Two-Reply Heard-ms, Deadlock Avoidance & AEC Switch

    private final class FakeAudioDriver: AudioEngineDriver, @unchecked Sendable {
        var isEngineRunning = false
        var isPlayerPlaying = false
        var isVoiceProcessingEnabled = false
        var timeSinceDeviceChange = TimeInterval.infinity
        var samplePosition = PlayerSamplePosition(sampleTime: 0, sampleRate: 48_000)
        var failStartEngine = false
        var log: [String] = []
        var pendingCompletions: [@Sendable () -> Void] = []

        func currentPlayerPosition() -> PlayerSamplePosition? {
            isPlayerPlaying ? samplePosition : nil
        }

        func ensurePlayerAttached() {
            log.append("ensurePlayerAttached")
        }

        func reconnectPlayerToMixer() {
            log.append("reconnectPlayerToMixer")
        }

        var configurationChanged: (@Sendable () -> Void)?
        var onSamples: (@Sendable ([Int16]) -> Void)?

        func onConfigurationChange(_ handler: @escaping @Sendable () -> Void) {
            configurationChanged = handler
        }

        func setVoiceProcessing(_ on: Bool) throws {
            XCTAssertFalse(isEngineRunning, "Voice processing must only be switched while engine is stopped")
            isVoiceProcessingEnabled = on
            log.append("setVoiceProcessing:\(on)")
        }

        func installInputTap(rate: UInt32, onSamples: @escaping @Sendable ([Int16]) -> Void) throws {
            log.append("installInputTap:\(rate)")
            self.onSamples = onSamples
        }

        func removeInputTap() {
            log.append("removeInputTap")
        }

        func startEngine() throws {
            if failStartEngine {
                throw PlatformError.failed(message: "Audio device unavailable")
            }
            isEngineRunning = true
            log.append("startEngine")
        }

        func stopEngine() {
            isEngineRunning = false
            log.append("stopEngine")
        }

        func startPlayer() {
            isPlayerPlaying = true
            log.append("startPlayer")
        }

        func stopPlayer() {
            isPlayerPlaying = false
            log.append("stopPlayer")
            // Synchronously invoke scheduled completion callbacks just like AVAudioPlayerNode.stop() does.
            let callbacks = pendingCompletions
            pendingCompletions.removeAll()
            for callback in callbacks {
                callback()
            }
        }

        func schedulePlayback(rate: UInt32, samples: [Int16], onFinished: @escaping @Sendable () -> Void) throws {
            log.append("schedulePlayback:\(samples.count)")
            pendingCompletions.append(onFinished)
        }
    }

    private struct AlwaysAuthorizedMic: MicrophonePermissionChecking {
        func ensureAuthorized() async throws {}
    }

    func testAudioResamplerAndTwoRepliesWithPauseBetweenThem() {
        var resampler = PCM16Resampler(inputRate: 48_000, outputRate: 16_000, chunkMilliseconds: 50)
        let stereo = [Float](repeating: 0.5, count: 4800 * 2)
        let chunks = resampler.append(interleavedFloat32: stereo, channels: 2)
        XCTAssertEqual(chunks.count, 2)
        XCTAssertEqual(chunks[0].count, 800)
        XCTAssertGreaterThan(chunks[0][0], 15_000)

        // Two replies with a 5-second silence pause while player sampleTime keeps advancing.
        var accounting = PlaybackAccounting()
        let gen1 = accounting.enqueue(
            rate: 24_000,
            sampleCount: 24_000, // 1000 ms
            at: 10.0,
            playerPosition: PlayerSamplePosition(sampleTime: 0, sampleRate: 48_000)
        )
        // Reply 1 finishes naturally after 1 second (48_000 frames).
        XCTAssertTrue(accounting.markBufferFinished(generation: gen1, at: 11.0))

        // 5 seconds of silence pass while player keeps running (sampleTime advances to 288_000 = 6.0 s).
        _ = accounting.enqueue(
            rate: 24_000,
            sampleCount: 24_000, // 1000 ms
            at: 16.0,
            playerPosition: PlayerSamplePosition(sampleTime: 288_000, sampleRate: 48_000)
        )

        // Interrupted 250 ms into reply 2 (288_000 + 12_000 = 300_000 samples at 48 kHz).
        let heardReply2 = accounting.stop(
            at: 16.25,
            playerPosition: PlayerSamplePosition(sampleTime: 300_000, sampleRate: 48_000)
        )
        XCTAssertEqual(heardReply2, 250, "Second reply must measure from its own start sampleTime, not first play()")
        XCTAssertEqual(accounting.stop(at: 16.5), 0)
    }

    func testAudioControllerNoDeadlockOnStopAndReconfiguresEngineForVoiceProcessing() async throws {
        let driver = FakeAudioDriver()
        final class FakeClock: @unchecked Sendable {
            var now: TimeInterval = 100.0
        }
        let clock = FakeClock()
        let controller = AudioController(driver: driver, permission: AlwaysAuthorizedMic(), clock: { clock.now })

        // Play audio first (engine running, voice processing disabled).
        driver.samplePosition = PlayerSamplePosition(sampleTime: 0, sampleRate: 48_000)
        try controller.play(rate: 24_000, samples: [Int16](repeating: 100, count: 24_000))
        XCTAssertTrue(driver.isEngineRunning)
        XCTAssertTrue(driver.isPlayerPlaying)

        // Starting input while playback is running must stop engine, enable AEC, reconnect player, and restart.
        driver.log.removeAll()
        try await controller.startInput(rate: 16_000) { _ in }
        XCTAssertTrue(driver.isVoiceProcessingEnabled)
        XCTAssertTrue(driver.isEngineRunning)
        XCTAssertTrue(driver.isPlayerPlaying)
        XCTAssertEqual(driver.log, [
            "ensurePlayerAttached",
            "stopPlayer",
            "stopEngine",
            "setVoiceProcessing:true",
            "reconnectPlayerToMixer",
            "installInputTap:16000",
            "startEngine",
            "startPlayer",
        ])

        // Queue new audio and stopPlayback: stopPlayer fires completion synchronously -> must not deadlock.
        driver.samplePosition = PlayerSamplePosition(sampleTime: 48_000, sampleRate: 48_000)
        try controller.play(rate: 24_000, samples: [Int16](repeating: 200, count: 24_000))
        driver.samplePosition = PlayerSamplePosition(sampleTime: 64_800, sampleRate: 48_000) // +350 ms
        clock.now = 100.35
        let heardMs = await controller.stopPlayback()
        XCTAssertEqual(heardMs, 350)

        // If engine fails to start, startInput returns an error instead of swallowing it.
        await controller.stopInput()
        driver.failStartEngine = true
        do {
            try await controller.startInput(rate: 16_000) { _ in }
            XCTFail("Expected startInput to throw when engine fails to start")
        } catch let error as PlatformError {
            if case .failed = error {
                // Expected.
            } else {
                XCTFail("Unexpected PlatformError: \(error)")
            }
        }
    }

    /// With the real player: AVFAudio ends the process if it is asked for its position too early.
    func testStoppingPlaybackBeforeAnySoundIsHarmless() async {
        let driver = SystemAVAudioEngineDriver()
        let controller = AudioController(driver: driver, permission: AlwaysAuthorizedMic())
        let heardMs = await controller.stopPlayback()
        XCTAssertEqual(heardMs, 0)
        XCTAssertNil(driver.currentPlayerPosition())
        driver.startPlayer()
        driver.stopPlayer()
        XCTAssertFalse(driver.isPlayerPlaying)
    }

    /// macOS stops the engine right after voice processing is switched on. Nobody is told but us.
    func testMicrophoneComesBackAfterMacOSStopsTheEngine() async throws {
        final class FakeClock: @unchecked Sendable { var now: TimeInterval = 100 }
        final class Heard: @unchecked Sendable { var chunks: [[Int16]] = [] }
        let (driver, clock, heard) = (FakeAudioDriver(), FakeClock(), Heard())
        let controller = AudioController(driver: driver, permission: AlwaysAuthorizedMic(), clock: { clock.now })
        try await controller.startInput(rate: 24_000) { heard.chunks.append($0) }
        XCTAssertNotNil(driver.configurationChanged)

        driver.isEngineRunning = false
        driver.log.removeAll()
        controller.recover()
        XCTAssertEqual(driver.log, [
            "stopPlayer", "removeInputTap", "reconnectPlayerToMixer", "installInputTap:24000", "startEngine",
        ])
        driver.onSamples?([1, 2])
        XCTAssertEqual(heard.chunks, [[1, 2]])

        // A notification that comes late finds the engine running.
        driver.log.removeAll()
        controller.recover()
        XCTAssertEqual(driver.log, [])

        // If echo cancellation keeps stopping it, it goes, and replies are not listened to.
        for _ in 0..<AudioController.restartsWithVoiceProcessing {
            driver.isEngineRunning = false
            controller.recover()
        }
        XCTAssertFalse(driver.isVoiceProcessingEnabled)
        XCTAssertTrue(driver.isEngineRunning)
        try controller.play(rate: 24_000, samples: [5])
        driver.onSamples?([3, 4])
        XCTAssertEqual(heard.chunks.last, [0, 0])
        _ = await controller.stopPlayback()
        driver.onSamples?([3, 4])
        XCTAssertEqual(heard.chunks.last, [3, 4])

        // It does not try for ever, but time heals.
        for _ in 0..<AudioController.mostRestarts {
            driver.isEngineRunning = false
            controller.recover()
        }
        XCTAssertFalse(driver.isEngineRunning)

        await controller.stopInput()
        clock.now += 60
        controller.recover()
        XCTAssertFalse(driver.isEngineRunning, "Nobody wants the microphone any more")
    }

    /// While voice processing is on, macOS turns down all other apps, whether the engine runs or not.
    func testVoiceProcessingGoesWhenNothingNeedsItAndComesBackWithTheMicrophone() async throws {
        let driver = FakeAudioDriver()
        let controller = AudioController(driver: driver, permission: AlwaysAuthorizedMic(), idleBeforeRelease: 60)
        try await controller.startInput(rate: 24_000) { _ in }
        controller.release()
        XCTAssertTrue(driver.isVoiceProcessingEnabled, "The microphone is on")
        XCTAssertTrue(controller.isVoiceProcessingOn)
        XCTAssertTrue(driver.isEngineRunning)

        await controller.stopInput()
        driver.log.removeAll()
        controller.release()
        XCTAssertEqual(driver.log, ["setVoiceProcessing:false", "reconnectPlayerToMixer"])
        XCTAssertFalse(controller.isVoiceProcessingOn)
        controller.release()
        XCTAssertEqual(driver.log.count, 2, "Once is enough")

        try await controller.startInput(rate: 24_000) { _ in }
        XCTAssertTrue(driver.isVoiceProcessingEnabled)
        XCTAssertTrue(driver.isEngineRunning)

        // A reply goes on when the microphone is muted. Nothing else stops the engine after it.
        try controller.play(rate: 24_000, samples: [1, 2])
        await controller.stopInput()
        controller.release()
        XCTAssertTrue(driver.isVoiceProcessingEnabled, "The reply is still playing")
        XCTAssertTrue(driver.isEngineRunning)
        driver.pendingCompletions.removeFirst()()
        controller.release()
        XCTAssertFalse(driver.isPlayerPlaying)
        XCTAssertFalse(driver.isEngineRunning)
        XCTAssertFalse(driver.isVoiceProcessingEnabled)

        // The microphone does not start, but voice processing already has.
        driver.failStartEngine = true
        do {
            try await controller.startInput(rate: 24_000) { _ in }
            XCTFail("Expected startInput to throw")
        } catch {}
        XCTAssertTrue(driver.isVoiceProcessingEnabled)
        await controller.stopInput()
        controller.release()
        XCTAssertFalse(driver.isVoiceProcessingEnabled)
    }

    /// Switched off while macOS changes to other headphones, voice processing can hang or crash.
    func testVoiceProcessingWaitsUntilTheAudioDevicesHaveSettled() async throws {
        let driver = FakeAudioDriver()
        let controller = AudioController(driver: driver, permission: AlwaysAuthorizedMic(), idleBeforeRelease: 60)
        try await controller.startInput(rate: 24_000) { _ in }
        await controller.stopInput()
        driver.timeSinceDeviceChange = AudioController.quietAfterDeviceChange - 0.05
        controller.release()
        XCTAssertTrue(driver.isVoiceProcessingEnabled)
        driver.timeSinceDeviceChange = AudioController.quietAfterDeviceChange
        try await waitUntil { !driver.isVoiceProcessingEnabled }
    }

    func testEveryEndOfSoundReleasesVoiceProcessingByItself() async throws {
        let driver = FakeAudioDriver()
        let controller = AudioController(driver: driver, permission: AlwaysAuthorizedMic(), idleBeforeRelease: 0.05)
        try await controller.startInput(rate: 24_000) { _ in }
        await controller.stopInput()
        try await waitUntil { !driver.isVoiceProcessingEnabled }

        try await controller.startInput(rate: 24_000) { _ in }
        try controller.play(rate: 24_000, samples: [1, 2])
        await controller.stopInput()
        driver.pendingCompletions.removeFirst()()
        try await waitUntil { !driver.isVoiceProcessingEnabled }

        try await controller.startInput(rate: 24_000) { _ in }
        try controller.play(rate: 24_000, samples: [1, 2])
        await controller.stopInput()
        _ = await controller.stopPlayback()
        try await waitUntil { !driver.isVoiceProcessingEnabled }
    }

    private func waitUntil(_ condition: () -> Bool, line: UInt = #line) async throws {
        let deadline = Date().addingTimeInterval(2)
        while !condition(), Date() < deadline {
            try await Task.sleep(nanoseconds: 5_000_000)
        }
        XCTAssertTrue(condition(), "Nothing happened in two seconds", line: line)
    }

    /// `AVAudioConverter` makes silence out of more than two channels unless told which one to take.
    func testMicrophoneConverterTakesTheVoiceOutOfAnyNumberOfChannels() throws {
        let converter = try XCTUnwrap(MicrophoneConverter(rate: 24_000))
        for channels: AVAudioChannelCount in [1, 2, 3, 5, 7, 9] {
            let layout = try XCTUnwrap(
                AVAudioChannelLayout(layoutTag: kAudioChannelLayoutTag_DiscreteInOrder | channels)
            )
            let format = AVAudioFormat(standardFormatWithSampleRate: 48_000, channelLayout: layout)
            var samples: [Int16] = []
            for part in 0..<25 {
                let buffer = try XCTUnwrap(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: 1920))
                buffer.frameLength = 1920
                let data = try XCTUnwrap(buffer.floatChannelData)
                for channel in 0..<Int(channels) {
                    for i in 0..<1920 {
                        data[channel][i] = channel == 0 ? Float(0.3 * sin(Double(part * 1920 + i) * 0.0576)) : 0
                    }
                }
                let chunks = converter.convert(buffer)
                XCTAssertTrue(chunks.allSatisfy { $0.count == 960 })
                samples += chunks.flatMap { $0 }
            }
            XCTAssertGreaterThan(samples.count, 22_000, "\(channels) channels")
            let power = samples.reduce(0.0) { $0 + pow(Double($1) / 32768, 2) } / Double(max(1, samples.count))
            XCTAssertEqual(power.squareRoot(), 0.212, accuracy: 0.01, "\(channels) channels")
        }
    }

    func testStopInputDuringSuspendedMicrophonePermissionPreventsMicStart() async throws {
        actor SuspendingMicPermission: MicrophonePermissionChecking {
            private var enteredContinuation: CheckedContinuation<Void, Never>?
            private var resumeContinuation: CheckedContinuation<Void, Never>?
            private var isWaiting = false

            func ensureAuthorized() async throws {
                await withCheckedContinuation { cont in
                    isWaiting = true
                    resumeContinuation = cont
                    enteredContinuation?.resume()
                    enteredContinuation = nil
                }
            }

            func waitUntilPrompting() async {
                if isWaiting { return }
                await withCheckedContinuation { cont in
                    enteredContinuation = cont
                }
            }

            func grantPrompt() {
                isWaiting = false
                resumeContinuation?.resume()
                resumeContinuation = nil
            }
        }

        let driver = FakeAudioDriver()
        let permission = SuspendingMicPermission()
        let controller = AudioController(driver: driver, permission: permission)

        let startTask = Task {
            try await controller.startInput(rate: 16_000) { _ in }
        }

        // Wait until startInput is suspended on the permission prompt, then stopInput before it grants.
        await permission.waitUntilPrompting()
        await controller.stopInput()
        await permission.grantPrompt()
        try await startTask.value

        XCTAssertFalse(driver.isEngineRunning, "Audio engine must not start after stopInput ran during prompt")
        XCTAssertFalse(
            driver.log.contains(where: { $0.hasPrefix("installInputTap") }),
            "Input tap must not be installed when stopInput cancelled startInput"
        )
    }

    // MARK: - App Matching & HotKey Conflict Reporting

    func testAppMatchingAndHotKeyConflictReporting() throws {
        let apps = [
            AppCandidate(bundleID: "com.apple.finder", localizedName: "Finder"),
            AppCandidate(bundleID: "com.apple.Notes", localizedName: "Notes", displayName: "Notes"),
            AppCandidate(bundleID: "com.apple.Safari", localizedName: "Safari"),
        ]
        XCTAssertEqual(AppMatchResolver.bestMatch(query: "com.apple.Notes", candidates: apps)?.localizedName, "Notes")
        XCTAssertEqual(AppMatchResolver.bestMatch(query: "finder.app", candidates: apps)?.bundleID, "com.apple.finder")
        XCTAssertEqual(AppMatchResolver.bestMatch(query: "Saf", candidates: apps)?.bundleID, "com.apple.Safari")

        // What speech recognition made of the owner's browser.
        let names = ["Finder", "Notes", "Helium", "Safari", "Calculator", "Calendar", "TextEdit"]
        let installed = names.map { AppCandidate(bundleID: "test.\($0)", localizedName: $0) }
        let similar = AppMatchResolver.similarNames(to: "Iridium", candidates: installed)
        XCTAssertEqual(similar.first, "Helium")
        XCTAssertEqual(similar.count, 5)
        XCTAssertEqual(AppMatchResolver.distance("iridium", "helium"), 4)
        // Every Mac has one, and it is given as a name, not as a path.
        let browser = try XCTUnwrap(SystemAppLauncher(targets: AgentTargetStore()).defaultBrowser())
        XCTAssertFalse(browser.isEmpty || browser.contains("/") || browser.hasSuffix(".app"), browser)

        final class ConflictHotKeyBackend: HotKeyBackend, @unchecked Sendable {
            func setHandler(_ handler: @escaping @Sendable (HotKeySlot) -> Void) {}
            func register(slot: HotKeySlot, keyCode: UInt32, carbonModifiers: UInt32) throws {
                throw CarbonHotKeyError(status: OSStatus(eventHotKeyExistsErr))
            }
            func unregister(slot: HotKeySlot) {}
        }

        let spec = try XCTUnwrap(ShortcutSpec.parse("ctrl+space"))
        XCTAssertEqual(spec.displaySymbols, "⌃Space")
        XCTAssertEqual(spec.accessibleName, "Control Space")

        let controller = HotKeyController(backend: ConflictHotKeyBackend(), layout: MappedKeyboardLayout.usQWERTY)
        XCTAssertThrowsError(try controller.register(slot: .togglePanel, shortcut: "ctrl+space")) { error in
            guard let hkError = error as? HotKeyRegistrationError else {
                return XCTFail("Unexpected error: \(error)")
            }
            XCTAssertEqual(hkError, .alreadyInUse(spec))
            XCTAssertTrue(hkError.localizedDescription.contains("Control Space"))
            XCTAssertTrue(hkError.localizedDescription.contains("already used"))
        }
    }

    /// As macOS does it within one application. It does not say that another one has the keys.
    private final class OneProcessHotKeyBackend: HotKeyBackend, @unchecked Sendable {
        var taken: [HotKeySlot: [UInt32]] = [:]
        func setHandler(_ handler: @escaping @Sendable (HotKeySlot) -> Void) {}
        func register(slot: HotKeySlot, keyCode: UInt32, carbonModifiers: UInt32) throws {
            let keys = [keyCode, carbonModifiers]
            if taken.values.contains(keys) { throw CarbonHotKeyError(status: OSStatus(eventHotKeyExistsErr)) }
            taken[slot] = keys
        }
        func unregister(slot: HotKeySlot) { taken[slot] = nil }
    }

    func testTheMuteShortcutIsTakenOnlyWhileTheBarIsOpen() throws {
        let backend = OneProcessHotKeyBackend()
        let controller = HotKeyController(backend: backend, layout: MappedKeyboardLayout.usQWERTY)
        var general = General()
        func mutes(_ modifiers: ShortcutModifiers) -> Bool {
            controller.isMuteShortcut(keyCode: UInt16(kVK_Space), modifiers: modifiers)
        }

        XCTAssertEqual(controller.register(general, isBarOpen: false), [])
        XCTAssertEqual(Set(backend.taken.keys), [.togglePanel, .emergencyStop])
        XCTAssertFalse(mutes([.option, .shift]))

        XCTAssertNil(controller.barChanged(isOpen: true, general))
        XCTAssertEqual(backend.taken[.toggleMicrophone], [UInt32(kVK_Space), UInt32(optionKey | shiftKey)])
        XCTAssertTrue(mutes([.option, .shift]))
        XCTAssertFalse(mutes([.option]))

        // New settings while it is open.
        XCTAssertEqual(controller.register(general, isBarOpen: true), [])
        XCTAssertNotNil(backend.taken[.toggleMicrophone])

        XCTAssertNil(controller.barChanged(isOpen: false, general))
        XCTAssertEqual(Set(backend.taken.keys), [.togglePanel, .emergencyStop])
        XCTAssertFalse(mutes([.option, .shift]))

        // The settings say at once that two are the same, not only when the bar opens.
        general.shortcut = general.muteShortcut
        let problems = controller.register(general, isBarOpen: false)
        XCTAssertEqual(problems.count, 1)
        XCTAssertTrue(try XCTUnwrap(problems.first).contains("Option Shift Space"))
        XCTAssertNotNil(controller.barChanged(isOpen: true, general))
    }

    func testAShortcutMayTakeTheKeysAnotherGivesUp() {
        let backend = OneProcessHotKeyBackend()
        let controller = HotKeyController(backend: backend, layout: MappedKeyboardLayout.usQWERTY)
        var general = General()
        XCTAssertEqual(controller.register(general, isBarOpen: true), [])
        general.shortcut = general.muteShortcut
        XCTAssertEqual(controller.register(general, isBarOpen: true).count, 1)
        general.muteShortcut = "ctrl+alt+m"
        XCTAssertEqual(controller.register(general, isBarOpen: true), [])
        XCTAssertEqual(backend.taken.count, 3)
    }

    // MARK: - NativeCore Bridge: Shutdown Replies & Event Decode Error Logging

    func testNativeCoreBridgeHandlesShutdownRepliesAndLogsMalformedEventTypeOnly() async throws {
        final class FakeCoreHarness: @unchecked Sendable {
            static let shared = FakeCoreHarness()
            let lock = NSLock()
            var host: FreeSkyHost?
            var replies: [(UInt64, String)] = []
            var shutdownReplyArrived = DispatchSemaphore(value: 0)
            var shutdownReceivedStopCaptureReply = false

            func reset() {
                lock.withLock {
                    host = nil
                    replies.removeAll()
                    shutdownReplyArrived = DispatchSemaphore(value: 0)
                    shutdownReceivedStopCaptureReply = false
                }
            }
        }

        final class MockHostBridge: HostPlatformBridge, @unchecked Sendable {
            func handleRequest(_ request: HostRequest) async -> HostReplyPayload {
                .okNull
            }
            func performInput(_ event: InputEvent) -> InputDispatchStatus { .ok }
            func interruptInput() {}
            func releaseAll() {}
            func playAudio(rate: UInt32, samples: [Int16]) {}
        }

        FakeCoreHarness.shared.reset()
        let interface = FreeSkyCInterface(
            start: { _, _, _, host in
                FakeCoreHarness.shared.lock.withLock { FakeCoreHarness.shared.host = host }
                return OpaquePointer(bitPattern: 0x1234)
            },
            shutdown: { _ in
                // Simulate Rust core sending stop_capture DURING freesky_shutdown and waiting for reply.
                let host = FakeCoreHarness.shared.lock.withLock { FakeCoreHarness.shared.host }
                if let host {
                    #"{"type":"stop_capture"}"#.withCString { host.request(host.context, 777, $0) }
                    let waited = FakeCoreHarness.shared.shutdownReplyArrived.wait(timeout: .now() + 1.0)
                    FakeCoreHarness.shared.lock.withLock {
                        FakeCoreHarness.shared.shutdownReceivedStopCaptureReply = (waited == .success)
                    }
                }
            },
            send: { _, _ in true },
            reply: { _, id, raw in
                guard let raw else { return }
                let text = String(cString: raw)
                FakeCoreHarness.shared.lock.withLock { FakeCoreHarness.shared.replies.append((id, text)) }
                if id == 777 {
                    FakeCoreHarness.shared.shutdownReplyArrived.signal()
                }
            },
            emergencyStop: { _ in },
            pushFrame: { _, _, _, _, _, _, _, _, _, _ in },
            pushAudio: { _, _, _ in },
            humanActivity: { _, _ in }
        )

        final class DecodeLog: @unchecked Sendable {
            let lock = NSLock()
            var types: [String] = []
            func append(_ type: String) { lock.withLock { types.append(type) } }
            var all: [String] { lock.withLock { types } }
        }
        let decodeLog = DecodeLog()

        let core = try NativeCore(
            configDir: "/tmp/freesky-test",
            capabilities: .currentMacOS(),
            host: MockHostBridge(),
            interface: interface,
            onEventDecodeFailure: { eventType in
                decodeLog.append(eventType)
            }
        )

        // Malformed event: must report ONLY the event's `type`, never its payload text/secret.
        let host = try XCTUnwrap(FakeCoreHarness.shared.lock.withLock { FakeCoreHarness.shared.host })
        #"{"type":"future_secret_event","text":"TOP_SECRET_42"}"#.withCString { host.event(host.context, $0) }
        #"not-json"#.withCString { host.event(host.context, $0) }

        XCTAssertEqual(decodeLog.all, ["future_secret_event", "<invalid>"])
        for entry in decodeLog.all {
            XCTAssertFalse(entry.contains("TOP_SECRET_42"))
        }

        // Shutdown must keep handle available while freesky_shutdown runs so stop_capture reply arrives.
        core.shutdown()
        let gotShutdownReply = FakeCoreHarness.shared.lock.withLock { FakeCoreHarness.shared.shutdownReceivedStopCaptureReply }
        XCTAssertTrue(gotShutdownReply, "stop_capture reply must reach freesky_reply during freesky_shutdown")
        XCTAssertFalse(core.send(.activate), "Handle must be cleared after freesky_shutdown returns")
    }

    /// The core cannot do it: its `releaseAll` waits for the event that is still being posted.
    func testEveryStopInterruptsTheInputBeforeTheCoreHearsOfIt() throws {
        final class Order: @unchecked Sendable {
            static let shared = Order()
            private let lock = NSLock()
            private var log: [String] = []
            var host: FreeSkyHost?
            func note(_ entry: String) { lock.withLock { log.append(entry) } }
            func take() -> [String] { lock.withLock { defer { log = [] }; return log } }
        }
        final class Bridge: HostPlatformBridge, @unchecked Sendable {
            func handleRequest(_ request: HostRequest) async -> HostReplyPayload { .okNull }
            func performInput(_ event: InputEvent) -> InputDispatchStatus { .ok }
            func interruptInput() { Order.shared.note("interrupt") }
            func releaseAll() {}
            func playAudio(rate: UInt32, samples: [Int16]) {}
        }
        let interface = FreeSkyCInterface(
            start: { _, _, _, host in
                Order.shared.host = host
                return OpaquePointer(bitPattern: 0x9ABC)
            },
            shutdown: { _ in },
            send: { _, _ in
                Order.shared.note("send")
                return true
            },
            reply: { _, _, _ in },
            emergencyStop: { _ in Order.shared.note("stop") },
            pushFrame: { _, _, _, _, _, _, _, _, _, _ in },
            pushAudio: { _, _, _ in },
            humanActivity: { _, _ in Order.shared.note("activity") }
        )
        let core = try NativeCore(
            configDir: "/tmp/freesky-stop-test", capabilities: .currentMacOS(), host: Bridge(), interface: interface
        )
        defer { core.shutdown() }

        core.emergencyStop()
        XCTAssertEqual(Order.shared.take(), ["interrupt", "stop"])
        core.reportHumanActivity(.emergencyStop)
        XCTAssertEqual(Order.shared.take(), ["interrupt", "activity"])
        for command in [Command.stop, .pause] {
            core.send(command)
            XCTAssertEqual(Order.shared.take(), ["interrupt", "send"])
        }

        // Only the core knows whether this takes the desktop from the agent. It says so with the state.
        core.reportHumanActivity(.pointer)
        XCTAssertEqual(Order.shared.take(), ["activity"])
        core.send(.resume)
        XCTAssertEqual(Order.shared.take(), ["send"])
        let host = try XCTUnwrap(Order.shared.host)
        for (state, expected) in [
            ("human_control", ["interrupt"]), ("listening", ["interrupt"]), ("idle", ["interrupt"]),
            ("executing", []), ("awaiting_confirmation", []),
        ] {
            #"{"type":"state","state":"\#(state)"}"#.withCString { host.event(host.context, $0) }
            XCTAssertEqual(Order.shared.take(), expected, state)
        }
    }

    func testNativeCoreSerializesCaptureAndAudioRequestsWhileLookupsStayConcurrent() async throws {
        final class RoutingHarness: @unchecked Sendable {
            static let shared = RoutingHarness()
            let lock = NSLock()
            var host: FreeSkyHost?
            var repliedIDs: Set<UInt64> = []
            var onLookupReplied: (@Sendable () -> Void)?
            var onAllReplied: (@Sendable () -> Void)?

            func reset() {
                lock.withLock {
                    host = nil
                    repliedIDs.removeAll()
                    onLookupReplied = nil
                    onAllReplied = nil
                }
            }
        }

        actor SlowHostBridge: HostPlatformBridge {
            var captureLog: [String] = []
            var audioLog: [String] = []
            var captureActive = false
            var audioActive = false
            var elementAtCalls = 0

            private var captureEntered: CheckedContinuation<Void, Never>?
            private var captureRelease: CheckedContinuation<Void, Never>?
            private var captureWaiting = false

            private var audioEntered: CheckedContinuation<Void, Never>?
            private var audioRelease: CheckedContinuation<Void, Never>?
            private var audioWaiting = false

            func waitForStartsEntered() async {
                if !captureWaiting {
                    await withCheckedContinuation { captureEntered = $0 }
                }
                if !audioWaiting {
                    await withCheckedContinuation { audioEntered = $0 }
                }
            }

            func releaseStarts() {
                captureRelease?.resume()
                captureRelease = nil
                audioRelease?.resume()
                audioRelease = nil
            }

            func handleRequest(_ request: HostRequest) async -> HostReplyPayload {
                switch request {
                case .startCapture:
                    captureLog.append("start_begin")
                    await withCheckedContinuation { cont in
                        captureWaiting = true
                        captureRelease = cont
                        captureEntered?.resume()
                        captureEntered = nil
                    }
                    captureActive = true
                    captureLog.append("start_end")
                    return .okNull

                case .stopCapture:
                    captureLog.append("stop_begin")
                    captureActive = false
                    captureLog.append("stop_end")
                    return .okNull

                case .startInput:
                    audioLog.append("start_begin")
                    await withCheckedContinuation { cont in
                        audioWaiting = true
                        audioRelease = cont
                        audioEntered?.resume()
                        audioEntered = nil
                    }
                    audioActive = true
                    audioLog.append("start_end")
                    return .okNull

                case .stopInput:
                    audioLog.append("stop_begin")
                    audioActive = false
                    audioLog.append("stop_end")
                    return .okNull

                case .elementAt:
                    elementAtCalls += 1
                    return .okOptional(Element(role: "button", name: "Send"))

                default:
                    return .okNull
                }
            }

            nonisolated func performInput(_ event: InputEvent) -> InputDispatchStatus { .ok }
            nonisolated func interruptInput() {}
            nonisolated func releaseAll() {}
            nonisolated func playAudio(rate: UInt32, samples: [Int16]) {}
        }

        RoutingHarness.shared.reset()
        let lookupExpectation = expectation(description: "element_at replies while capture/audio starts are blocked")
        let allExpectation = expectation(description: "all 5 requests replied")
        RoutingHarness.shared.lock.withLock {
            RoutingHarness.shared.onLookupReplied = { lookupExpectation.fulfill() }
            RoutingHarness.shared.onAllReplied = { allExpectation.fulfill() }
        }
        let bridge = SlowHostBridge()

        let interface = FreeSkyCInterface(
            start: { _, _, _, host in
                RoutingHarness.shared.lock.withLock { RoutingHarness.shared.host = host }
                return OpaquePointer(bitPattern: 0x5678)
            },
            shutdown: { _ in },
            send: { _, _ in true },
            reply: { _, id, _ in
                let callbacks: ((@Sendable () -> Void)?, (@Sendable () -> Void)?) = RoutingHarness.shared.lock.withLock {
                    RoutingHarness.shared.repliedIDs.insert(id)
                    let lookupCB = (id == 5) ? RoutingHarness.shared.onLookupReplied : nil
                    if id == 5 { RoutingHarness.shared.onLookupReplied = nil }
                    let allCB = (RoutingHarness.shared.repliedIDs.count == 5) ? RoutingHarness.shared.onAllReplied : nil
                    if RoutingHarness.shared.repliedIDs.count == 5 { RoutingHarness.shared.onAllReplied = nil }
                    return (lookupCB, allCB)
                }
                callbacks.0?()
                callbacks.1?()
            },
            emergencyStop: { _ in },
            pushFrame: { _, _, _, _, _, _, _, _, _, _ in },
            pushAudio: { _, _, _ in },
            humanActivity: { _, _ in }
        )

        let core = try NativeCore(
            configDir: "/tmp/freesky-order-test",
            capabilities: .currentMacOS(),
            host: bridge,
            interface: interface
        )
        defer { core.shutdown() }

        let host = try XCTUnwrap(RoutingHarness.shared.lock.withLock { RoutingHarness.shared.host })
        // Enqueue start + stop back-to-back on both capture and audio, plus a lookup.
        #"{"type":"start_capture","options":{"max_fps":30,"excluded_apps":[]}}"#.withCString {
            host.request(host.context, 1, $0)
        }
        #"{"type":"stop_capture"}"#.withCString {
            host.request(host.context, 2, $0)
        }
        #"{"type":"start_input","rate":16000}"#.withCString {
            host.request(host.context, 3, $0)
        }
        #"{"type":"stop_input"}"#.withCString {
            host.request(host.context, 4, $0)
        }
        #"{"type":"element_at","at":{"x":10,"y":20}}"#.withCString {
            host.request(host.context, 5, $0)
        }

        await bridge.waitForStartsEntered()

        // element_at must finish immediately without waiting for slow capture/audio starts.
        await fulfillment(of: [lookupExpectation], timeout: 1.0)

        // Neither stop_capture nor stop_input may have run before its start_* finished.
        let captureBeforeRelease = await bridge.captureLog
        let audioBeforeRelease = await bridge.audioLog
        XCTAssertEqual(captureBeforeRelease, ["start_begin"])
        XCTAssertEqual(audioBeforeRelease, ["start_begin"])

        // Release both slow starts and confirm stops execute strictly afterwards.
        await bridge.releaseStarts()
        await fulfillment(of: [allExpectation], timeout: 2.0)

        let finalCaptureLog = await bridge.captureLog
        let finalAudioLog = await bridge.audioLog
        let finalCaptureActive = await bridge.captureActive
        let finalAudioActive = await bridge.audioActive
        XCTAssertEqual(finalCaptureLog, ["start_begin", "start_end", "stop_begin", "stop_end"])
        XCTAssertEqual(finalAudioLog, ["start_begin", "start_end", "stop_begin", "stop_end"])
        XCTAssertFalse(finalCaptureActive, "Capture must end stopped after start_capture -> stop_capture")
        XCTAssertFalse(finalAudioActive, "Microphone must end stopped after start_input -> stop_input")
    }

    /// Chrome's first answer about a new place is the element of the last one.
    func testAPageIsAskedAgainBeforeItsAnswerIsBelieved() {
        final class Page: AXNodeReading, @unchecked Sendable {
            var time: TimeInterval = 100
            var isPage = true
            /// How long the page needs to say what is really there.
            var answerTime: TimeInterval = 0.006
            var lookupCost: TimeInterval = 0.001
            var asked: TimeInterval?
            var looks = 0

            func hitTest(at point: Point, timeout: TimeInterval) -> String? {
                looks += 1
                time += lookupCost
                guard isPage else { return "button" }
                defer { asked = asked ?? time }
                return asked.map { time - $0 >= answerTime } == true ? "button" : "group"
            }

            func answersFromMemory(_ node: String, timeout: TimeInterval) -> Bool { isPage }
            func focusedNode(timeout: TimeInterval) -> String? { nil }
            func readSnapshot(of node: String, timeout: TimeInterval) -> AXNodeSnapshot<String>? {
                node == "button"
                    ? AXNodeSnapshot(id: node, role: "AXButton", title: "Delete account")
                    : AXNodeSnapshot(id: node, role: "AXGroup")
            }
            func readStaticTextValue(of node: String, timeout: TimeInterval) -> String? { nil }
            func readLabelText(of node: String, timeout: TimeInterval) -> String? { nil }
            func readLinkedLabelElements(of node: String, timeout: TimeInterval) -> [String] { [] }
        }
        func look(_ page: Page) -> Element? {
            AccessibilityLookup.elementAt(
                Point(x: 1, y: 1), reader: page, clock: { page.time }, pause: { page.time += $0 }
            )
        }

        let page = Page()
        XCTAssertEqual(look(page)?.name, "Delete account")
        XCTAssertEqual(page.looks, 2)

        let slow = Page()
        slow.answerTime = 0.018
        XCTAssertEqual(look(slow)?.name, "Delete account")
        XCTAssertEqual(slow.looks, 3)

        // No time to ask again: no answer rather than a wrong one. The core asks once more, and by then it is known.
        let busy = Page()
        busy.lookupCost = 0.038
        XCTAssertNil(look(busy))
        busy.lookupCost = 0.001
        XCTAssertEqual(look(busy)?.name, "Delete account")

        // Everything else knows at once.
        let native = Page()
        native.isPage = false
        XCTAssertEqual(look(native)?.name, "Delete account")
        XCTAssertEqual(native.looks, 1)
    }

    func testAnApplicationIsWokenOnceAndNotReliedOnUntilItHasSettled() {
        final class World: @unchecked Sendable {
            var asked: [Int32] = []
            var hears = true
            var started: UInt64 = 1
            var time: TimeInterval = 100
        }
        let world = World()
        let waker = PageWaker(
            started: { _ in world.started },
            ask: { world.asked.append($0); return world.hears },
            clock: { world.time }
        )
        XCTAssertTrue(waker.wake(7))
        world.time += 0.1
        XCTAssertTrue(waker.wake(7), "Whoever woke it, its answers may still be from before")
        world.time += 0.3
        XCTAssertFalse(waker.wake(7))
        XCTAssertEqual(world.asked, [7])

        // Too busy to hear the question: ask again at the next look.
        world.hears = false
        XCTAssertTrue(waker.wake(8))
        world.time += 1
        world.hears = true
        XCTAssertTrue(waker.wake(8))
        world.time += 1
        XCTAssertFalse(waker.wake(8))
        XCTAssertEqual(world.asked, [7, 8, 8])

        // Another process with the same number.
        world.started = 2
        XCTAssertTrue(waker.wake(7))
        XCTAssertEqual(world.asked, [7, 8, 8, 7])
    }

    func testAccessibilityLookupBatchedClimbingAndSingleDeadline() throws {
        final class FakeClock: @unchecked Sendable {
            private let lock = NSLock()
            private var value: TimeInterval = 100.0
            var now: TimeInterval { lock.withLock { value } }
            func advance(by delta: TimeInterval) { lock.withLock { value += delta } }
        }

        final class FakeAXReader: AXNodeReading, @unchecked Sendable {
            typealias NodeID = String
            let lock = NSLock()
            let clock: FakeClock
            var hitTarget: String?
            var snapshots: [String: AXNodeSnapshot<String>] = [:]
            var staticTextValues: [String: String] = [:]
            var labelTexts: [String: String] = [:]
            var callCost: [String: TimeInterval] = [:]
            var readSnapshotCalls: [(node: String, timeout: TimeInterval)] = []
            var readStaticValueCalls: [String] = []

            init(clock: FakeClock) {
                self.clock = clock
            }

            func hitTest(at point: Point, timeout: TimeInterval) -> String? {
                if let cost = lock.withLock({ callCost["hitTest"] }) {
                    clock.advance(by: cost)
                }
                return lock.withLock { hitTarget }
            }

            func answersFromMemory(_ node: String, timeout: TimeInterval) -> Bool { false }

            func focusedNode(timeout: TimeInterval) -> String? { nil }

            func readSnapshot(of node: String, timeout: TimeInterval) -> AXNodeSnapshot<String>? {
                let (snap, cost) = lock.withLock { () -> (AXNodeSnapshot<String>?, TimeInterval?) in
                    readSnapshotCalls.append((node, timeout))
                    return (snapshots[node], callCost["snap:\(node)"])
                }
                if let cost { clock.advance(by: cost) }
                return snap
            }

            func readStaticTextValue(of node: String, timeout: TimeInterval) -> String? {
                let (val, cost) = lock.withLock { () -> (String?, TimeInterval?) in
                    readStaticValueCalls.append(node)
                    return (staticTextValues[node], callCost["val:\(node)"])
                }
                if let cost { clock.advance(by: cost) }
                return val
            }

            func readLabelText(of node: String, timeout: TimeInterval) -> String? {
                lock.withLock { labelTexts[node] }
            }

            func readLinkedLabelElements(of node: String, timeout: TimeInterval) -> [String] { [] }
        }

        // 1. Static text inside AXGroup inside unnamed AXButton climbs to button and inherits inner text.
        do {
            let clock = FakeClock()
            let reader = FakeAXReader(clock: clock)
            let buttonRect = Rect(x: 100, y: 200, w: 90, h: 32)
            reader.hitTarget = "leafText"
            reader.snapshots["leafText"] = AXNodeSnapshot(
                id: "leafText",
                role: "AXStaticText",
                bounds: Rect(x: 112, y: 208, w: 66, h: 16),
                parentID: "wrapperGroup"
            )
            reader.staticTextValues["leafText"] = "Delete"
            reader.snapshots["wrapperGroup"] = AXNodeSnapshot(
                id: "wrapperGroup",
                role: "AXGroup",
                parentID: "deleteButton"
            )
            reader.snapshots["deleteButton"] = AXNodeSnapshot(
                id: "deleteButton",
                role: "AXButton",
                bounds: buttonRect,
                parentID: "mainWindow"
            )

            let found = try XCTUnwrap(AccessibilityLookup.elementAt(Point(x: 120, y: 215), reader: reader, clock: { clock.now }))
            XCTAssertEqual(found.role, "button")
            XCTAssertEqual(found.name, "Delete")
            XCTAssertEqual(found.bounds, buttonRect)
            XCTAssertEqual(reader.readSnapshotCalls.map(\.node), ["leafText", "wrapperGroup", "deleteButton"])
        }

        // 2. Named button keeps its own richer name over inner static text.
        do {
            let clock = FakeClock()
            let reader = FakeAXReader(clock: clock)
            reader.hitTarget = "text"
            reader.snapshots["text"] = AXNodeSnapshot(id: "text", role: "AXStaticText", title: "Delete", parentID: "btn")
            reader.snapshots["btn"] = AXNodeSnapshot(id: "btn", role: "AXButton", title: "Delete 14 files", parentID: "win")

            let found = try XCTUnwrap(AccessibilityLookup.elementAt(Point(x: 1, y: 1), reader: reader, clock: { clock.now }))
            XCTAssertEqual(found.role, "button")
            XCTAssertEqual(found.name, "Delete 14 files")
        }

        // 3. AXImage inside unnamed AXLink climbs to link and inherits description.
        do {
            let clock = FakeClock()
            let reader = FakeAXReader(clock: clock)
            reader.hitTarget = "icon"
            reader.snapshots["icon"] = AXNodeSnapshot(id: "icon", role: "AXImage", description: "Open settings", parentID: "lnk")
            reader.snapshots["lnk"] = AXNodeSnapshot(id: "lnk", role: "AXLink", parentID: "win")

            let found = try XCTUnwrap(AccessibilityLookup.elementAt(Point(x: 1, y: 1), reader: reader, clock: { clock.now }))
            XCTAssertEqual(found.role, "link")
            XCTAssertEqual(found.name, "Open settings")
        }

        // 4. Plain static text inside AXGroup inside AXWindow stops at window boundary and returns the text.
        do {
            let clock = FakeClock()
            let reader = FakeAXReader(clock: clock)
            reader.hitTarget = "bodyText"
            reader.snapshots["bodyText"] = AXNodeSnapshot(id: "bodyText", role: "AXStaticText", title: "Welcome", parentID: "grp")
            reader.snapshots["grp"] = AXNodeSnapshot(id: "grp", role: "AXGroup", parentID: "win")
            reader.snapshots["win"] = AXNodeSnapshot(id: "win", role: "AXWindow", title: "Notes")

            let found = try XCTUnwrap(AccessibilityLookup.elementAt(Point(x: 1, y: 1), reader: reader, clock: { clock.now }))
            XCTAssertEqual(found.role, "text")
            XCTAssertEqual(found.name, "Welcome")
        }

        // 5. Single 45 ms deadline: stops climbing when budget is exhausted and returns best answer known so far.
        do {
            let clock = FakeClock()
            let reader = FakeAXReader(clock: clock)
            reader.hitTarget = "slowLeaf"
            reader.callCost["hitTest"] = 0.020
            reader.callCost["snap:slowLeaf"] = 0.020
            reader.callCost["val:slowLeaf"] = 0.005
            reader.snapshots["slowLeaf"] = AXNodeSnapshot(id: "slowLeaf", role: "AXStaticText", parentID: "parentBtn")
            reader.staticTextValues["slowLeaf"] = "Send"
            reader.snapshots["parentBtn"] = AXNodeSnapshot(id: "parentBtn", role: "AXButton", title: "Send Email")

            let found = try XCTUnwrap(AccessibilityLookup.elementAt(Point(x: 1, y: 1), reader: reader, budget: 0.045, clock: { clock.now }))
            XCTAssertEqual(found.role, "text")
            XCTAssertEqual(found.name, "Send")
            XCTAssertEqual(reader.readSnapshotCalls.map(\.node), ["slowLeaf"], "Must not start parent IPC after deadline expires")
        }

        // 6. Remaining deadline is passed down as the timeout for subsequent calls.
        do {
            let clock = FakeClock()
            let reader = FakeAXReader(clock: clock)
            reader.hitTarget = "leaf"
            reader.callCost["hitTest"] = 0.010
            reader.callCost["snap:leaf"] = 0.015
            reader.snapshots["leaf"] = AXNodeSnapshot(id: "leaf", role: "AXStaticText", title: "Row 1", parentID: "row")
            reader.snapshots["row"] = AXNodeSnapshot(id: "row", role: "AXRow")

            let found = try XCTUnwrap(AccessibilityLookup.elementAt(Point(x: 1, y: 1), reader: reader, budget: 0.045, clock: { clock.now }))
            XCTAssertEqual(found.role, "row")
            XCTAssertEqual(found.name, "Row 1")
            XCTAssertEqual(reader.readSnapshotCalls.count, 2)
            XCTAssertEqual(reader.readSnapshotCalls[0].timeout, 0.035, accuracy: 0.001)
            XCTAssertEqual(reader.readSnapshotCalls[1].timeout, 0.020, accuracy: 0.001)
        }

        // 7. Password field never queries AXValue.
        do {
            let clock = FakeClock()
            let reader = FakeAXReader(clock: clock)
            reader.hitTarget = "pw"
            reader.snapshots["pw"] = AXNodeSnapshot(
                id: "pw",
                role: "AXTextField",
                subrole: "AXSecureTextField",
                titleElementID: "pwLabel"
            )
            reader.labelTexts["pwLabel"] = "Master Password"

            let found = try XCTUnwrap(AccessibilityLookup.elementAt(Point(x: 1, y: 1), reader: reader, clock: { clock.now }))
            XCTAssertEqual(found.role, "password_field")
            XCTAssertEqual(found.name, "Master Password")
            XCTAssertTrue(reader.readStaticValueCalls.isEmpty)
        }
    }

    func testWindowAtSelectorOrderingOverlaysTransparencyAndOwnWindows() throws {
        let ownPID: Int32 = 4242
        let notesPID: Int32 = 1001
        let vaultPID: Int32 = 2002
        let statusBarPID: Int32 = 99

        let appDirectory: [Int32: (bundleID: String, appName: String)] = [
            notesPID: ("com.apple.Notes", "Notes"),
            vaultPID: ("com.1password.1password", "1Password"),
            statusBarPID: ("com.apple.controlcenter", "Control Center"),
        ]
        var resolvedPIDs: [Int32] = []
        let resolve: (Int32) -> (bundleID: String, appName: String)? = { pid in
            resolvedPIDs.append(pid)
            return appDirectory[pid]
        }

        let overlay = DesktopWindowCandidate(
            windowID: 900,
            ownerPID: ownPID,
            ownerName: "FreeSky",
            bounds: Rect(x: 0, y: 0, w: 1512, h: 982),
            layer: 3,
            alpha: 1.0
        )
        let invisibleHelper = DesktopWindowCandidate(
            windowID: 901,
            ownerPID: notesPID,
            ownerName: "Notes",
            bounds: Rect(x: 0, y: 0, w: 1512, h: 982),
            layer: 0,
            alpha: 0.0
        )
        let statusBar = DesktopWindowCandidate(
            windowID: 902,
            ownerPID: statusBarPID,
            ownerName: "Control Center",
            bounds: Rect(x: 0, y: 0, w: 1512, h: 32),
            layer: 25,
            alpha: 1.0
        )
        let ownPanel = DesktopWindowCandidate(
            windowID: 903,
            ownerPID: ownPID,
            ownerName: "FreeSky",
            title: "",
            bounds: Rect(x: 1080, y: 40, w: 420, h: 160),
            layer: 3,
            alpha: 1.0
        )
        let ownConfirmation = DesktopWindowCandidate(
            windowID: 904,
            ownerPID: ownPID,
            ownerName: "FreeSky",
            title: "Confirm action",
            bounds: Rect(x: 550, y: 120, w: 410, h: 220),
            layer: 1000,
            alpha: 1.0
        )
        let vaultFloating = DesktopWindowCandidate(
            windowID: 905,
            ownerPID: vaultPID,
            ownerName: "1Password",
            title: "Quick Access",
            bounds: Rect(x: 300, y: 200, w: 500, h: 300),
            layer: 8,
            alpha: 1.0
        )
        let notesWindow = DesktopWindowCandidate(
            windowID: 906,
            ownerPID: notesPID,
            ownerName: "Notes",
            title: "Scratch",
            bounds: Rect(x: 100, y: 80, w: 900, h: 700),
            layer: 0,
            alpha: 1.0
        )
        let wallpaper = DesktopWindowCandidate(
            windowID: 907,
            ownerPID: 50,
            ownerName: "Dock",
            bounds: Rect(x: 0, y: 0, w: 1512, h: 982),
            layer: -2_147_483_623,
            alpha: 1.0
        )

        let stack = [overlay, invisibleHelper, statusBar, ownConfirmation, ownPanel, vaultFloating, notesWindow, wallpaper]
        let ignored: Set<UInt32> = [overlay.windowID]

        // 1. Point over Notes (covered by click-through overlay and invisible helper) returns Notes.
        let hitNotes = try XCTUnwrap(WindowAtSelector.selectWindow(
            at: Point(x: 150, y: 150),
            from: stack,
            ownPID: ownPID,
            ignoredWindowIDs: ignored,
            resolveAppInfo: resolve
        ))
        XCTAssertEqual(hitNotes.appId, "com.apple.Notes")
        XCTAssertEqual(hitNotes.appName, "Notes")
        XCTAssertEqual(hitNotes.title, "Scratch")
        XCTAssertEqual(hitNotes.bounds, notesWindow.bounds)

        // 2. Point where 1Password floating panel sits above Notes returns 1Password (front to back).
        let hitVault = try XCTUnwrap(WindowAtSelector.selectWindow(
            at: Point(x: 400, y: 300),
            from: stack,
            ownPID: ownPID,
            ignoredWindowIDs: ignored,
            resolveAppInfo: resolve
        ))
        XCTAssertEqual(hitVault.appId, "com.1password.1password")
        XCTAssertEqual(hitVault.title, "Quick Access")

        // 3. Point over FreeSky's own floating panel returns FreeSky with default bundle ID even without NSRunningApplication.
        let hitPanel = try XCTUnwrap(WindowAtSelector.selectWindow(
            at: Point(x: 1200, y: 100),
            from: stack,
            ownPID: ownPID,
            ignoredWindowIDs: ignored,
            resolveAppInfo: resolve
        ))
        XCTAssertEqual(hitPanel.appId, "dev.freesky.FreeSky")
        XCTAssertEqual(hitPanel.bounds, ownPanel.bounds)

        // 4. Point over FreeSky's confirmation panel (screenSaver layer 1000) returns FreeSky.
        let hitConfirm = try XCTUnwrap(WindowAtSelector.selectWindow(
            at: Point(x: 700, y: 200),
            from: stack,
            ownPID: ownPID,
            ignoredWindowIDs: ignored,
            resolveAppInfo: resolve
        ))
        XCTAssertEqual(hitConfirm.appId, "dev.freesky.FreeSky")
        XCTAssertEqual(hitConfirm.title, "Confirm action")

        // 5. Point over empty desktop / status bar only (layer 25 + negative wallpaper) returns nil.
        let hitDesktop = WindowAtSelector.selectWindow(
            at: Point(x: 20, y: 10),
            from: stack,
            ownPID: ownPID,
            ignoredWindowIDs: ignored,
            resolveAppInfo: resolve
        )
        XCTAssertNil(hitDesktop)

        // 6. window_at routes through the concurrent lookup lane.
        XCTAssertEqual(HostRequestLane.lane(for: .windowAt(at: Point(x: 5, y: 6))), .concurrent)
        XCTAssertFalse(resolvedPIDs.contains(statusBarPID), "Filtered chrome layers must not trigger app lookups")
    }

    func testAccessibilityStateResolverCoversControlsAndProtectsPasswords() {
        // Text-like controls: empty vs quoted value.
        XCTAssertEqual(
            AccessibilityStateResolver.resolve(
                neutralRole: "text_field", rawRole: "AXTextField", resolvedName: "Name",
                value: .string("   "), selected: false, expanded: nil
            ),
            "empty"
        )
        XCTAssertEqual(
            AccessibilityStateResolver.resolve(
                neutralRole: "text_field", rawRole: "AXTextField", resolvedName: "Name",
                value: .string("Ada Lovelace"), selected: false, expanded: nil
            ),
            "\"Ada Lovelace\""
        )
        XCTAssertEqual(
            AccessibilityStateResolver.resolve(
                neutralRole: "combo_box", rawRole: "AXComboBox", resolvedName: "Country",
                value: .string("Switzerland"), selected: false, expanded: nil
            ),
            "\"Switzerland\""
        )

        // Checkboxes, switches, radios, disclosures, sliders, tabs.
        XCTAssertEqual(
            AccessibilityStateResolver.resolve(
                neutralRole: "checkbox", rawRole: "AXCheckBox", resolvedName: "Remember",
                value: .number(1), selected: false, expanded: nil
            ),
            "on"
        )
        XCTAssertEqual(
            AccessibilityStateResolver.resolve(
                neutralRole: "switch", rawRole: "AXCheckBox", resolvedName: "Dark mode",
                value: .bool(false), selected: false, expanded: nil
            ),
            "off"
        )
        XCTAssertEqual(
            AccessibilityStateResolver.resolve(
                neutralRole: "checkbox", rawRole: "AXCheckBox", resolvedName: "Select all",
                value: .number(2), selected: false, expanded: nil
            ),
            "mixed"
        )
        XCTAssertEqual(
            AccessibilityStateResolver.resolve(
                neutralRole: "disclosure", rawRole: "AXDisclosureTriangle", resolvedName: "Advanced",
                value: nil, selected: false, expanded: true
            ),
            "open"
        )
        XCTAssertEqual(
            AccessibilityStateResolver.resolve(
                neutralRole: "slider", rawRole: "AXSlider", resolvedName: "Volume",
                value: .number(75), selected: false, expanded: nil
            ),
            "75"
        )
        XCTAssertEqual(
            AccessibilityStateResolver.resolve(
                neutralRole: "tab", rawRole: "AXTab", resolvedName: "General",
                value: nil, selected: true, expanded: nil
            ),
            "selected"
        )

        // macOS pop-up buttons emit selected value when it differs from the button's name.
        XCTAssertEqual(
            AccessibilityStateResolver.resolve(
                neutralRole: "button", rawRole: "AXPopUpButton", resolvedName: "Language",
                value: .string("English"), selected: false, expanded: nil
            ),
            "\"English\""
        )
        XCTAssertNil(
            AccessibilityStateResolver.resolve(
                neutralRole: "button", rawRole: "AXPopUpButton", resolvedName: "English",
                value: .string("English"), selected: false, expanded: nil
            )
        )

        // Password fields must never request or emit state.
        XCTAssertFalse(AccessibilityStateResolver.needsValueRead(neutralRole: "password_field", rawRole: "AXTextField"))
        XCTAssertNil(
            AccessibilityStateResolver.resolve(
                neutralRole: "password_field", rawRole: "AXTextField", resolvedName: "Password",
                value: .string("hunter2"), selected: false, expanded: nil
            )
        )
    }

    func testCoordinateAlignmentMatchesGlobalPointsAndFixesWindowLocalBounds() {
        // Normal macOS / Chrome AXWindow reports global logical points matching CGWindowBounds.
        let globalWin = Rect(x: 120, y: 80, w: 1100, h: 760)
        XCTAssertEqual(CoordinateAlignment.offset(axWindow: globalWin, cgWindow: globalWin), .zero)

        // Secondary monitor to the left of primary display has negative global X; no offset applied.
        let leftMonitorWin = Rect(x: -1440, y: 40, w: 1200, h: 800)
        XCTAssertEqual(CoordinateAlignment.offset(axWindow: leftMonitorWin, cgWindow: leftMonitorWin), .zero)

        // Toolkit reporting window-local (0, 0) bounds matching CGWindow size is shifted to global coordinates.
        let localWin = Rect(x: 0, y: 0, w: 1100, h: 760)
        let offset = CoordinateAlignment.offset(axWindow: localWin, cgWindow: globalWin)
        XCTAssertEqual(offset, Point(x: 120, y: 80))
        XCTAssertEqual(
            CoordinateAlignment.translate(Rect(x: 40, y: 60, w: 100, h: 30), by: offset),
            Rect(x: 160, y: 140, w: 100, h: 30)
        )
    }

    func testAccessibilityTreeCollectorClipsWebAreaReadsStatesProtectsPasswordsAndDetectsScroll() throws {
        final class FakeTreeReader: AXTreeReading, @unchecked Sendable {
            typealias NodeID = String
            var snapshots: [String: AXNodeSnapshot<String>] = [:]
            var children: [String: [String]] = [:]
            var controlValues: [String: AXNodeValue] = [:]
            var staticText: [String: String] = [:]
            var scrollBars: [String: ScrollBarSnapshot] = [:]
            var valueReads: [String] = []

            func hitTest(at point: Point, timeout: TimeInterval) -> String? { nil }
            func answersFromMemory(_ node: String, timeout: TimeInterval) -> Bool { false }
            func focusedNode(timeout: TimeInterval) -> String? { nil }
            func readSnapshot(of node: String, timeout: TimeInterval) -> AXNodeSnapshot<String>? { snapshots[node] }
            func readStaticTextValue(of node: String, timeout: TimeInterval) -> String? { staticText[node] }
            func readLabelText(of node: String, timeout: TimeInterval) -> String? { nil }
            func readLinkedLabelElements(of node: String, timeout: TimeInterval) -> [String] { [] }
            func readChildren(of node: String, timeout: TimeInterval) -> [String] { children[node] ?? [] }
            func readControlValue(of node: String, timeout: TimeInterval) -> AXNodeValue? {
                valueReads.append(node)
                return controlValues[node]
            }
            func readScrollBarInfo(of node: String, timeout: TimeInterval) -> ScrollBarSnapshot? { scrollBars[node] }
        }

        // 1. Browser window with AXWebArea viewport clipping, states, unnamed button label, password safety, and off-screen items.
        do {
            let reader = FakeTreeReader()
            let winRect = Rect(x: 100, y: 50, w: 1000, h: 700)
            let webRect = Rect(x: 100, y: 120, w: 1000, h: 630)
            reader.children["win"] = ["web"]
            reader.snapshots["web"] = AXNodeSnapshot(id: "web", role: "AXWebArea", bounds: webRect)
            reader.children["web"] = ["above", "heading", "nameField", "pwField", "unnamedBtn", "partialBtn", "below"]

            reader.snapshots["above"] = AXNodeSnapshot(id: "above", role: "AXButton", title: "Top Nav", bounds: Rect(x: 120, y: 40, w: 100, h: 30))
            reader.snapshots["heading"] = AXNodeSnapshot(id: "heading", role: "AXHeading", title: "Profile", bounds: Rect(x: 120, y: 140, w: 200, h: 28))
            reader.snapshots["nameField"] = AXNodeSnapshot(id: "nameField", role: "AXTextField", title: "Name", bounds: Rect(x: 120, y: 190, w: 220, h: 28))
            reader.controlValues["nameField"] = .string("Ada")
            reader.snapshots["pwField"] = AXNodeSnapshot(
                id: "pwField", role: "AXTextField", subrole: "AXSecureTextField", title: "Password",
                bounds: Rect(x: 120, y: 230, w: 220, h: 28)
            )
            reader.controlValues["pwField"] = .string("top-secret")
            reader.snapshots["unnamedBtn"] = AXNodeSnapshot(id: "unnamedBtn", role: "AXButton", bounds: Rect(x: 120, y: 280, w: 90, h: 30))
            reader.children["unnamedBtn"] = ["btnLabel"]
            reader.snapshots["btnLabel"] = AXNodeSnapshot(id: "btnLabel", role: "AXStaticText", bounds: Rect(x: 130, y: 286, w: 70, h: 18))
            reader.staticText["btnLabel"] = "Continue"
            // Partially clipped at bottom of webRect (y: 730..780 vs webRect bottom 750).
            reader.snapshots["partialBtn"] = AXNodeSnapshot(id: "partialBtn", role: "AXButton", title: "Next", bounds: Rect(x: 120, y: 730, w: 100, h: 50))
            reader.snapshots["below"] = AXNodeSnapshot(id: "below", role: "AXButton", title: "Footer", bounds: Rect(x: 120, y: 900, w: 100, h: 30))

            let collected = AccessibilityTreeCollector.collect(
                root: "win",
                windowBounds: winRect,
                limit: 100,
                reader: reader,
                clock: { 100.0 }
            )

            XCTAssertFalse(collected.contains(where: { $0.name == "Top Nav" }), "Off-screen element above viewport must be skipped")
            XCTAssertFalse(collected.contains(where: { $0.name == "Footer" }), "Off-screen element below viewport must be skipped")
            XCTAssertTrue(collected.contains(where: { $0.role == "heading" && $0.name == "Profile" }))
            XCTAssertEqual(collected.first(where: { $0.name == "Name" })?.state, "\"Ada\"")
            XCTAssertNil(collected.first(where: { $0.name == "Password" })?.state)
            XCTAssertFalse(reader.valueReads.contains("pwField"), "Password fields must never call readControlValue")
            XCTAssertTrue(collected.contains(where: { $0.role == "button" && $0.name == "Continue" }))
            let partial = try XCTUnwrap(collected.first(where: { $0.name == "Next" }))
            let partialBounds = try XCTUnwrap(partial.bounds)
            XCTAssertEqual(partialBounds, Rect(x: 120, y: 730, w: 100, h: 20), "Partially visible button must clip to viewport")
            XCTAssertTrue(webRect.contains(partialBounds.center), "Click target center must stay inside viewport")
            XCTAssertTrue(collected.contains(where: { $0.name == Element.goesOnAbove }))
            XCTAssertTrue(collected.contains(where: { $0.name == Element.goesOnBelow }))
        }

        // 2. Virtualized AppKit scroll view detects scroll-beyond from vertical AXScrollBar alone.
        do {
            let reader = FakeTreeReader()
            let winRect = Rect(x: 0, y: 0, w: 600, h: 400)
            reader.children["win"] = ["item1", "vbar", "hbar"]
            reader.snapshots["item1"] = AXNodeSnapshot(id: "item1", role: "AXButton", title: "Open", bounds: Rect(x: 20, y: 40, w: 80, h: 28))
            reader.snapshots["vbar"] = AXNodeSnapshot(id: "vbar", role: "AXScrollBar", bounds: Rect(x: 584, y: 0, w: 16, h: 400))
            reader.scrollBars["vbar"] = ScrollBarSnapshot(
                isVertical: true, enabled: true, value: 0.4,
                barBounds: Rect(x: 584, y: 0, w: 16, h: 400),
                thumbBounds: Rect(x: 584, y: 120, w: 16, h: 100)
            )
            reader.snapshots["hbar"] = AXNodeSnapshot(id: "hbar", role: "AXScrollBar", bounds: Rect(x: 0, y: 384, w: 600, h: 16))
            reader.scrollBars["hbar"] = ScrollBarSnapshot(isVertical: false, enabled: true, value: 0.5)

            let collected = AccessibilityTreeCollector.collect(
                root: "win",
                windowBounds: winRect,
                limit: 100,
                reader: reader,
                clock: { 100.0 }
            )
            XCTAssertTrue(collected.contains(where: { $0.name == Element.goesOnAbove }))
            XCTAssertTrue(collected.contains(where: { $0.name == Element.goesOnBelow }))
        }
    }

    func testVisibleWindowsSelectorAndAXWindowMatcher() {
        let ownPID: Int32 = 900
        let safariPID: Int32 = 100
        let notesPID: Int32 = 200
        let hiddenPID: Int32 = 300

        let candidates = [
            // Own window & menu bar chrome skipped.
            DesktopWindowCandidate(windowID: 1, ownerPID: ownPID, ownerName: "FreeSky", bounds: Rect(x: 0, y: 0, w: 400, h: 120), layer: 3),
            DesktopWindowCandidate(windowID: 2, ownerPID: 50, ownerName: "Control Center", bounds: Rect(x: 0, y: 0, w: 1512, h: 25), layer: 25),
            // Background Notes window in front of Safari in z-order (e.g. floating), non-overlapping.
            DesktopWindowCandidate(windowID: 10, ownerPID: notesPID, ownerName: "Notes", title: "Scratch", bounds: Rect(x: 800, y: 40, w: 600, h: 700), layer: 0, bundleID: "com.apple.Notes"),
            // Active Safari window on the left.
            DesktopWindowCandidate(windowID: 20, ownerPID: safariPID, ownerName: "Safari", title: "Docs", bounds: Rect(x: 0, y: 40, w: 780, h: 700), layer: 0, bundleID: "com.apple.Safari"),
            // Completely covered by Safari -> omitted.
            DesktopWindowCandidate(windowID: 30, ownerPID: hiddenPID, ownerName: "Finder", title: "Home", bounds: Rect(x: 40, y: 80, w: 500, h: 400), layer: 0, bundleID: "com.apple.finder"),
        ]

        let selected = VisibleWindowsSelector.select(
            from: candidates,
            activePID: safariPID,
            activeWindowID: 20,
            ownPID: ownPID
        )
        XCTAssertEqual(selected.map(\.windowID), [20, 10], "Active window comes first, side-by-side kept, occluded skipped")

        let axWindows = [
            AXWindowDescriptor(id: "ax-other", windowID: 99, title: "Other", bounds: Rect(x: 0, y: 40, w: 780, h: 700)),
            AXWindowDescriptor(id: "ax-exact", windowID: 20, title: "Docs", bounds: Rect(x: 0, y: 40, w: 780, h: 700)),
        ]
        XCTAssertEqual(
            AXWindowMatcher.match(targetWindowID: 20, targetTitle: "", targetBounds: Rect(x: 0, y: 40, w: 780, h: 700), among: axWindows)?.id,
            "ax-exact"
        )
        // Bounds fallback when windowID is unavailable.
        let noIDWindows = [
            AXWindowDescriptor(id: "ax-a", windowID: nil, title: "A", bounds: Rect(x: 800, y: 40, w: 600, h: 700)),
            AXWindowDescriptor(id: "ax-b", windowID: nil, title: "B", bounds: Rect(x: 0, y: 40, w: 780, h: 700)),
        ]
        XCTAssertEqual(
            AXWindowMatcher.match(targetWindowID: 20, targetTitle: "", targetBounds: Rect(x: 1, y: 40, w: 780, h: 700), among: noIDWindows)?.id,
            "ax-b"
        )
    }
}
