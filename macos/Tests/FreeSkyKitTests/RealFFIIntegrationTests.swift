import XCTest
@testable import FreeSkyKit

#if FREESKY_LINK_CORE
/// Exercises the real linked `libfreesky_ffi.a` through `NativeCore` using pure fake host
/// callbacks only (no screen capture, no input events, no microphone, no Keychain, no window).
final class RealFFIIntegrationTests: XCTestCase {
    private final class FakeHostBridge: HostPlatformBridge, @unchecked Sendable {
        let lock = NSLock()
        var requestedDisplays = 0
        var capturing = false
        var stoppedCapture = false
        var inputs: [InputEvent] = []

        func handleRequest(_ request: HostRequest) async -> HostReplyPayload {
            switch request {
            case .permission:
                return .ok(PermissionStatus.granted)
            case .requestPermission:
                return .ok(PermissionStatus.granted)
            case .displays:
                lock.withLock { requestedDisplays += 1 }
                return .ok([
                    DisplayInfo(
                        id: 1,
                        name: "Virtual",
                        bounds: Rect(x: 0, y: 0, w: 64, h: 64),
                        scale: 1,
                        primary: true
                    )
                ])
            case .startCapture:
                lock.withLock { capturing = true }
                return .okNull
            case .stopCapture:
                lock.withLock {
                    capturing = false
                    stoppedCapture = true
                }
                return .okNull
            case .activeWindow, .windowAt, .elementAt, .focusedElement, .defaultBrowser:
                return .okNull
            case .elements:
                return .ok([Element]())
            case .inSight:
                return .ok([WindowInSight]())
            case .held:
                return .ok([String]())
            case .getSecret:
                return .okNull
            case .stopPlayback:
                return .ok(UInt32(0))
            case .openApp, .startInput, .stopInput, .setSecret, .deleteSecret, .workInside, .leaveApp:
                return .okNull
            }
        }

        func performInput(_ event: InputEvent) -> InputDispatchStatus {
            lock.withLock { inputs.append(event) }
            return .ok
        }

        func interruptInput() {}
        func releaseAll() {}
        func playAudio(rate: UInt32, samples: [Int16]) {}
    }

    private func writeLocalConfig(to dir: URL) throws {
        let toml = """
        [agent]
        provider = "local"
        model = "test"

        [[providers]]
        id = "local"
        style = "openai"
        base_url = "http://127.0.0.1:1/v1"
        keyless = true
        """
        try toml.write(to: dir.appendingPathComponent("config.toml"), atomically: true, encoding: .utf8)
    }

    func testRealRustCoreActivatePushFrameStopAndShutdown() async throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("freesky-swift-ffi-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }
        try writeLocalConfig(to: tempDir)

        let host = FakeHostBridge()
        let core = try NativeCore(
            configDir: tempDir.path,
            capabilities: Capabilities(
                desktop: "macOS test",
                detectsTakeover: true,
                globalEscape: true,
                hidesOwnWindows: true,
                excludesApps: true,
                overlays: true
            ),
            host: host
        )

        final class EventBucket: @unchecked Sendable {
            let lock = NSLock()
            var items: [Event] = []
            func append(_ event: Event) { lock.withLock { items.append(event) } }
            func contains(_ predicate: (Event) -> Bool) -> Bool {
                lock.withLock { items.contains(where: predicate) }
            }
        }
        let bucket = EventBucket()
        let reader = Task {
            for await event in core.events {
                bucket.append(event)
            }
        }

        XCTAssertTrue(core.send(.activate))

        let listeningDeadline = Date().addingTimeInterval(5.0)
        while Date() < listeningDeadline {
            if bucket.contains({ $0 == .state(state: .listening) }) { break }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertTrue(bucket.contains { $0 == .state(state: .listening) })
        // Listening alone must not start screen capture.
        try await Task.sleep(nanoseconds: 50_000_000)
        XCTAssertFalse(host.lock.withLock { host.capturing })

        XCTAssertTrue(core.send(.instruct(text: "look")))
        let captureDeadline = Date().addingTimeInterval(5.0)
        while Date() < captureDeadline {
            if host.lock.withLock({ host.capturing }) { break }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertTrue(host.lock.withLock { host.capturing })

        // Push a BGRA frame with NaN (unknown) cursor and trigger emergency stop.
        let pixels = Data(count: 64 * 64 * 4)
        core.pushFrame(CapturedFrame(
            display: 1,
            seq: 1,
            width: 64,
            height: 64,
            stride: 256,
            pixels: pixels,
            cursor: nil
        ))
        core.emergencyStop()

        let stopDeadline = Date().addingTimeInterval(5.0)
        while Date() < stopDeadline {
            if host.lock.withLock({ host.stoppedCapture }) { break }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertTrue(host.lock.withLock { host.stoppedCapture })

        // The real core keeps an entry and tells what it has kept.
        let kept = Event.memory(entries: [MemoryEntry(id: 1, text: "Uses Helium")])
        XCTAssertTrue(core.send(.saveMemory(id: nil, text: " Uses  Helium ")))
        let memDeadline = Date().addingTimeInterval(3.0)
        while Date() < memDeadline {
            if bucket.contains({ $0 == kept }) { break }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTAssertTrue(bucket.contains { $0 == kept })

        core.shutdown()
        await reader.value
    }

    func testShutdownWhileCapturingAnswersStopCaptureWithoutTimeout() async throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("freesky-swift-ffi-midstop-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }
        try writeLocalConfig(to: tempDir)

        let host = FakeHostBridge()
        let core = try NativeCore(
            configDir: tempDir.path,
            capabilities: .currentMacOS(),
            host: host
        )

        XCTAssertTrue(core.send(.activate))
        XCTAssertTrue(core.send(.instruct(text: "look")))
        let deadline = Date().addingTimeInterval(5.0)
        while Date() < deadline {
            if host.lock.withLock({ host.capturing }) { break }
            try await Task.sleep(nanoseconds: 5_000_000)
        }
        XCTAssertTrue(host.lock.withLock { host.capturing })

        // Shut down directly while capturing: handle must stay set during freesky_shutdown so
        // stop_capture replies immediately without waiting out the core's 1-second timeout.
        let started = Date()
        core.shutdown()
        let elapsed = Date().timeIntervalSince(started)

        XCTAssertTrue(host.lock.withLock { host.stoppedCapture })
        XCTAssertFalse(host.lock.withLock { host.capturing })
        XCTAssertLessThan(elapsed, 0.5, "Shutdown waited too long (\(elapsed) s), suggesting stop_capture reply was dropped")
    }

    func testImmediateStartAndShutdownDoesNotCrash() throws {
        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("freesky-swift-ffi-immediate-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let host = FakeHostBridge()
        let core = try NativeCore(
            configDir: tempDir.path,
            capabilities: .currentMacOS(),
            host: host
        )
        core.shutdown()
    }
}
#endif
