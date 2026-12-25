import Carbon
import CFreeSky
import XCTest
@testable import FreeSkyKit

final class PlatformSubsystemsTests: XCTestCase {
    // MARK: - Permissions

    private actor FakePermissionBackend: PermissionSystemBackend {
        var statuses: [Permission: PermissionStatus]
        var grantOnRequest: Set<Permission>
        var openedSettings: [Permission] = []
        var requestCount: [Permission: Int] = [:]

        init(statuses: [Permission: PermissionStatus], grantOnRequest: Set<Permission> = []) {
            self.statuses = statuses
            self.grantOnRequest = grantOnRequest
        }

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

        // Not determined -> request succeeds.
        let screenResult = await coordinator.request(.screenCapture)
        XCTAssertEqual(screenResult, .granted)

        // Denied -> opens System Settings directly without re-prompting.
        let axResult = await coordinator.request(.accessibility)
        XCTAssertEqual(axResult, .denied)
        let opened = await backend.openedSettings
        XCTAssertEqual(opened, [.accessibility])

        // Already granted -> does not prompt or open settings.
        let micResult = await coordinator.request(.microphone)
        XCTAssertEqual(micResult, .granted)
        let micRequests = await backend.requestCount[.microphone]
        XCTAssertNil(micRequests)

        // Settings URLs point to the right Privacy panes.
        XCTAssertTrue(PermissionCoordinator.settingsURL(for: .screenCapture).absoluteString.contains("Privacy_ScreenCapture"))
        XCTAssertTrue(PermissionCoordinator.settingsURL(for: .accessibility).absoluteString.contains("Privacy_Accessibility"))
        XCTAssertTrue(PermissionCoordinator.settingsURL(for: .microphone).absoluteString.contains("Privacy_Microphone"))
    }

    // MARK: - Screen Capture Manager

    private final class FakeStreamHandle: DisplayStreamHandle, @unchecked Sendable {
        let displayID: DisplayId
        private let lock = NSLock()
        private(set) var stopped = false
        private(set) var lastExcluded: Set<String>
        let emit: @Sendable (CapturedFrame) -> Void

        init(displayID: DisplayId, excluded: Set<String>, onFrame: @escaping @Sendable (CapturedFrame) -> Void) {
            self.displayID = displayID
            self.lastExcluded = excluded
            self.emit = onFrame
        }

        func updateExcluded(_ set: Set<String>) {
            lock.withLock { lastExcluded = set }
        }

        var currentExcluded: Set<String> {
            lock.withLock { lastExcluded }
        }

        func stop() async {
            lock.withLock { stopped = true }
        }
    }

    private actor FakeCaptureBackend: CaptureBackend {
        var displayList: [DisplayInfo]
        var streams: [DisplayId: FakeStreamHandle] = [:]
        var filterUpdateCount = 0

        init(displays: [DisplayInfo]) {
            self.displayList = displays
        }

        func setDisplays(_ list: [DisplayInfo]) {
            self.displayList = list
        }

        func displays() async throws -> [DisplayInfo] {
            displayList
        }

        func startStream(
            for display: DisplayInfo,
            options: CaptureOptions,
            excludedBundleIDs: Set<String>,
            onFrame: @escaping @Sendable (CapturedFrame) -> Void
        ) async throws -> any DisplayStreamHandle {
            let handle = FakeStreamHandle(displayID: display.id, excluded: excludedBundleIDs, onFrame: onFrame)
            streams[display.id] = handle
            return handle
        }

        func updateFilter(
            stream: any DisplayStreamHandle,
            display: DisplayInfo,
            excludedBundleIDs: Set<String>
        ) async throws {
            filterUpdateCount += 1
            (stream as? FakeStreamHandle)?.updateExcluded(excludedBundleIDs)
        }
    }

    func testCaptureManagerMultiDisplayExclusionAndDynamicDisplays() async throws {
        let d1 = DisplayInfo(id: 1, name: "Built-in", bounds: Rect(x: 0, y: 0, w: 1512, h: 982), scale: 2, primary: true)
        let d2 = DisplayInfo(id: 2, name: "External", bounds: Rect(x: 1512, y: 0, w: 2560, h: 1440), scale: 2, primary: false)
        let backend = FakeCaptureBackend(displays: [d1])
        let manager = ScreenCaptureManager(backend: backend, ownBundleID: "io.github.freesky.FreeSky")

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
        XCTAssertEqual(stream1?.currentExcluded, ["io.github.freesky.FreeSky", "com.1password.1password"])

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
        XCTAssertEqual(stream1?.stopped, true)

        await manager.stopCapture()
        let activeStopped = await manager.activeDisplayIDs
        XCTAssertTrue(activeStopped.isEmpty)
    }

    // MARK: - Accessibility Mapping

    func testAccessibilityRoleAndNameMapping() {
        XCTAssertEqual(AccessibilityRoleMapper.map(role: "AXTextField", subrole: "AXSecureTextField"), "password_field")
        XCTAssertEqual(AccessibilityRoleMapper.map(role: "AXButton", subrole: nil), "button")
        XCTAssertEqual(AccessibilityRoleMapper.map(role: "AXTextField", subrole: nil), "text_field")
        XCTAssertEqual(AccessibilityRoleMapper.map(role: "AXLink", subrole: nil), "link")
        XCTAssertEqual(AccessibilityRoleMapper.map(role: "AXMenuItem", subrole: nil), "menu_item")
        XCTAssertEqual(AccessibilityRoleMapper.map(role: "AXCheckBox", subrole: nil), "checkbox")
        XCTAssertEqual(AccessibilityRoleMapper.map(role: "AXWebArea", subrole: nil), "web_area")

        // Precedence: title -> description -> linked label.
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
        // Password fields must never fall back to static value.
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

    // MARK: - Audio Resampling & Playback Accounting

    func testAudioResamplerAndPlaybackHeardMilliseconds() {
        var resampler = PCM16Resampler(inputRate: 48_000, outputRate: 16_000, chunkMilliseconds: 50)
        // 4800 stereo frames = 100 ms at 48 kHz -> 1600 mono samples at 16 kHz -> two 800-sample (50 ms) chunks.
        let stereo = [Float](repeating: 0.5, count: 4800 * 2)
        let chunks = resampler.append(interleavedFloat32: stereo, channels: 2)
        XCTAssertEqual(chunks.count, 2)
        XCTAssertEqual(chunks[0].count, 800)
        XCTAssertGreaterThan(chunks[0][0], 15_000)

        var accounting = PlaybackAccounting()
        accounting.enqueue(rate: 24_000, sampleCount: 24_000, at: 10.0) // 1000 ms
        accounting.enqueue(rate: 24_000, sampleCount: 12_000, at: 10.2) // +500 ms = 1500 ms total
        XCTAssertEqual(accounting.stop(at: 10.65), 650)
        // Subsequent stop while silent returns 0.
        XCTAssertEqual(accounting.stop(at: 10.80), 0)

        // Heard time is capped at total queued duration.
        accounting.enqueue(rate: 16_000, sampleCount: 8_000, at: 20.0) // 500 ms
        XCTAssertEqual(accounting.stop(at: 25.0), 500)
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

    // MARK: - NativeCore FFI Bridge (With Mock C Symbols)

    func testNativeCoreBridgeHandlesCallbacksAndReplies() async throws {
        final class FakeCoreHarness: @unchecked Sendable {
            static let shared = FakeCoreHarness()
            let lock = NSLock()
            var host: FreeSkyHost?
            var sentCommands: [String] = []
            var replies: [(UInt64, String)] = []
            var emergencyStops = 0
            var framesReceived = 0
            var audioSamples = 0
            var activities: [Int32] = []
            var shutdownCount = 0
            var lastCursorWasNaN = false

            func reset() {
                lock.withLock {
                    host = nil
                    sentCommands.removeAll()
                    replies.removeAll()
                    emergencyStops = 0
                    framesReceived = 0
                    audioSamples = 0
                    activities.removeAll()
                    shutdownCount = 0
                    lastCursorWasNaN = false
                }
            }
        }

        final class MockHostBridge: HostPlatformBridge, @unchecked Sendable {
            let lock = NSLock()
            var performedInputs: [InputEvent] = []
            var releaseAllCalls = 0
            var playedSamples = 0

            func handleRequest(_ request: HostRequest) async -> HostReplyPayload {
                switch request {
                case .displays:
                    return .ok([DisplayInfo(id: 1, name: "Main", bounds: Rect(x: 0, y: 0, w: 1440, h: 900), scale: 2, primary: true)])
                default:
                    return .okNull
                }
            }

            func performInput(_ event: InputEvent) -> InputDispatchStatus {
                lock.withLock { performedInputs.append(event) }
                return .ok
            }

            func releaseAll() {
                lock.withLock { releaseAllCalls += 1 }
            }

            func playAudio(rate: UInt32, samples: [Int16]) {
                lock.withLock { playedSamples += samples.count }
            }
        }

        FakeCoreHarness.shared.reset()
        let interface = FreeSkyCInterface(
            start: { _, _, host in
                FakeCoreHarness.shared.lock.withLock { FakeCoreHarness.shared.host = host }
                return OpaquePointer(bitPattern: 0x1234)
            },
            shutdown: { _ in
                FakeCoreHarness.shared.lock.withLock { FakeCoreHarness.shared.shutdownCount += 1 }
            },
            send: { _, raw in
                guard let raw else { return false }
                FakeCoreHarness.shared.lock.withLock { FakeCoreHarness.shared.sentCommands.append(String(cString: raw)) }
                return true
            },
            reply: { _, id, raw in
                guard let raw else { return }
                FakeCoreHarness.shared.lock.withLock { FakeCoreHarness.shared.replies.append((id, String(cString: raw))) }
            },
            emergencyStop: { _ in
                FakeCoreHarness.shared.lock.withLock { FakeCoreHarness.shared.emergencyStops += 1 }
            },
            pushFrame: { _, _, _, _, _, _, _, _, cx, cy in
                FakeCoreHarness.shared.lock.withLock {
                    FakeCoreHarness.shared.framesReceived += 1
                    FakeCoreHarness.shared.lastCursorWasNaN = cx.isNaN && cy.isNaN
                }
            },
            pushAudio: { _, _, count in
                FakeCoreHarness.shared.lock.withLock { FakeCoreHarness.shared.audioSamples += count }
            },
            humanActivity: { _, kind in
                FakeCoreHarness.shared.lock.withLock { FakeCoreHarness.shared.activities.append(kind) }
            }
        )

        let bridge = MockHostBridge()
        let core = try NativeCore(
            configDir: "/tmp/freesky-test",
            capabilities: .currentMacOS(),
            host: bridge,
            interface: interface
        )

        XCTAssertTrue(core.send(.activate))
        core.emergencyStop()
        core.pushFrame(CapturedFrame(display: 1, seq: 1, width: 1, height: 1, stride: 4, pixels: Data(count: 4), cursor: nil))
        core.pushAudio([10, -10, 20])
        core.reportHumanActivity(.keyboard)

        let host = try XCTUnwrap(FakeCoreHarness.shared.lock.withLock { FakeCoreHarness.shared.host })
        let inputStatus = #"{"type":"text","grapheme":"a"}"#.withCString { host.input(host.context, $0) }
        XCTAssertEqual(inputStatus, Int32(FREESKY_INPUT_OK))
        host.release_all(host.context)
        [Int16(1), Int16(2)].withUnsafeBufferPointer { buf in
            host.play(host.context, 24_000, buf.baseAddress, buf.count)
        }

        // Trigger async host request and wait briefly for reply.
        #"{"type":"displays"}"#.withCString { host.request(host.context, 99, $0) }
        #"{"type":"state","state":"listening"}"#.withCString { host.event(host.context, $0) }

        var iterator = core.events.makeAsyncIterator()
        let firstEvent = await iterator.next()
        XCTAssertEqual(firstEvent, .state(state: .listening))

        for _ in 0..<20 {
            let count = FakeCoreHarness.shared.lock.withLock { FakeCoreHarness.shared.replies.count }
            if count > 0 { break }
            try await Task.sleep(nanoseconds: 10_000_000)
        }

        let snapshot = FakeCoreHarness.shared.lock.withLock {
            (
                FakeCoreHarness.shared.sentCommands,
                FakeCoreHarness.shared.replies,
                FakeCoreHarness.shared.emergencyStops,
                FakeCoreHarness.shared.framesReceived,
                FakeCoreHarness.shared.lastCursorWasNaN,
                FakeCoreHarness.shared.audioSamples,
                FakeCoreHarness.shared.activities
            )
        }
        XCTAssertEqual(snapshot.0, [#"{"type":"activate"}"#])
        XCTAssertEqual(snapshot.1.first?.0, 99)
        XCTAssertTrue(snapshot.1.first?.1.contains("\"Built-in\"") == false && snapshot.1.first?.1.contains("\"Main\"") == true)
        XCTAssertEqual(snapshot.2, 1)
        XCTAssertEqual(snapshot.3, 1)
        XCTAssertTrue(snapshot.4)
        XCTAssertEqual(snapshot.5, 3)
        XCTAssertEqual(snapshot.6, [Int32(FREESKY_KEYBOARD)])

        XCTAssertEqual(bridge.lock.withLock { bridge.performedInputs }, [.text(grapheme: "a")])
        XCTAssertEqual(bridge.lock.withLock { bridge.releaseAllCalls }, 1)
        XCTAssertEqual(bridge.lock.withLock { bridge.playedSamples }, 2)

        core.shutdown()
        XCTAssertEqual(FakeCoreHarness.shared.lock.withLock { FakeCoreHarness.shared.shutdownCount }, 1)
    }
}
