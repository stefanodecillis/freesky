import Carbon
import CoreGraphics
import XCTest
@testable import FreeSkyKit

final class InputAndTakeoverTests: XCTestCase {
    private final class FakeInputBackend: InputPostingBackend, @unchecked Sendable {
        enum RecordedEvent: Equatable {
            case move(Point, dragging: MouseButton?, modifiers: UInt64)
            case button(MouseButton, down: Bool, Point, clickCount: UInt8, modifiers: UInt64)
            case scroll(dx: Double, dy: Double)
            case key(keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: UInt64)
            case text(String)
        }

        var isPermitted: Bool = true
        var events: [RecordedEvent] = []

        func postPointerMove(to point: Point, dragging: MouseButton?, modifiers: CGEventFlags) -> Bool {
            events.append(.move(point, dragging: dragging, modifiers: modifiers.rawValue))
            return true
        }

        func postMouseButton(
            button: MouseButton,
            down: Bool,
            at point: Point,
            clickCount: UInt8,
            modifiers: CGEventFlags
        ) -> Bool {
            events.append(.button(button, down: down, point, clickCount: clickCount, modifiers: modifiers.rawValue))
            return true
        }

        func postScroll(dx: Double, dy: Double) -> Bool {
            events.append(.scroll(dx: dx, dy: dy))
            return true
        }

        func postKey(keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: CGEventFlags) -> Bool {
            events.append(.key(keyCode: keyCode, down: down, isModifier: isModifier, modifiers: modifiers.rawValue))
            return true
        }

        func postUnicodeText(_ text: String) -> Bool {
            events.append(.text(text))
            return true
        }
    }

    func testKeyCodeResolutionAcrossAZERTYAndQWERTZLayouts() {
        let azerty = MappedKeyboardLayout(
            unshifted: [
                "a": UInt16(kVK_ANSI_Q),
                "z": UInt16(kVK_ANSI_W),
                "q": UInt16(kVK_ANSI_A),
                "w": UInt16(kVK_ANSI_Z),
            ],
            shifted: [
                "1": UInt16(kVK_ANSI_1),
            ]
        )
        let qwertz = MappedKeyboardLayout(
            unshifted: [
                "z": UInt16(kVK_ANSI_Y),
                "y": UInt16(kVK_ANSI_Z),
            ]
        )

        // mod+z on AZERTY uses physical W key (kVK_ANSI_W).
        let azertyBackend = FakeInputBackend()
        let azertyInput = InputController(backend: azertyBackend, layout: azerty)
        XCTAssertEqual(azertyInput.perform(.key(key: "mod", down: true)), .ok)
        XCTAssertEqual(azertyInput.perform(.key(key: "z", down: true)), .ok)
        XCTAssertEqual(azertyInput.perform(.key(key: "z", down: false)), .ok)
        XCTAssertEqual(azertyInput.perform(.key(key: "mod", down: false)), .ok)

        XCTAssertEqual(azertyBackend.events, [
            .key(keyCode: UInt16(kVK_Command), down: true, isModifier: true, modifiers: CGEventFlags.maskCommand.rawValue),
            .key(keyCode: UInt16(kVK_ANSI_W), down: true, isModifier: false, modifiers: CGEventFlags.maskCommand.rawValue),
            .key(keyCode: UInt16(kVK_ANSI_W), down: false, isModifier: false, modifiers: CGEventFlags.maskCommand.rawValue),
            .key(keyCode: UInt16(kVK_Command), down: false, isModifier: true, modifiers: 0),
        ])

        // mod+z on QWERTZ uses physical Y key (kVK_ANSI_Y).
        let qwertzBackend = FakeInputBackend()
        let qwertzInput = InputController(backend: qwertzBackend, layout: qwertz)
        XCTAssertEqual(qwertzInput.perform(.key(key: "mod", down: true)), .ok)
        XCTAssertEqual(qwertzInput.perform(.key(key: "z", down: true)), .ok)
        XCTAssertEqual(qwertzBackend.events[1], .key(
            keyCode: UInt16(kVK_ANSI_Y),
            down: true,
            isModifier: false,
            modifiers: CGEventFlags.maskCommand.rawValue
        ))

        // Shifted number on AZERTY sets maskShift.
        XCTAssertEqual(azerty.resolve(keyName: "1"), ResolvedKey(keyCode: UInt16(kVK_ANSI_1), needsShift: true))

        // Every standard KEY_NAMES entry resolves.
        for name in KeyNames.all {
            XCTAssertNotNil(MappedKeyboardLayout.usQWERTY.resolve(keyName: name), "Missing key name: \(name)")
        }
    }

    func testHeldKeyAndButtonBookkeepingReleaseAllReleasesExactlyWhatIsHeld() {
        let backend = FakeInputBackend()
        let input = InputController(backend: backend, layout: MappedKeyboardLayout.usQWERTY)

        XCTAssertEqual(input.perform(.key(key: "mod", down: true)), .ok)
        XCTAssertEqual(input.perform(.key(key: "shift", down: true)), .ok)
        XCTAssertEqual(input.perform(.key(key: "a", down: true)), .ok)
        XCTAssertEqual(input.perform(.button(button: .left, down: true, at: Point(x: 50, y: 60), clickCount: 1)), .ok)
        // Release 'a' normally before releaseAll.
        XCTAssertEqual(input.perform(.key(key: "a", down: false)), .ok)

        XCTAssertEqual(input.currentHeldButtons, [.left])
        XCTAssertEqual(input.currentHeldKeyNames, ["mod", "shift"])

        backend.events.removeAll()
        input.releaseAll()

        // Must release left button, then shift, then mod (and NOT 'a').
        let modShift = CGEventFlags([.maskCommand, .maskShift]).rawValue
        XCTAssertEqual(backend.events, [
            .button(.left, down: false, Point(x: 50, y: 60), clickCount: 1, modifiers: modShift),
            .key(keyCode: UInt16(kVK_Shift), down: false, isModifier: true, modifiers: CGEventFlags.maskCommand.rawValue),
            .key(keyCode: UInt16(kVK_Command), down: false, isModifier: true, modifiers: 0),
        ])
        XCTAssertTrue(input.currentHeldButtons.isEmpty)
        XCTAssertTrue(input.currentHeldKeyNames.isEmpty)

        // Calling releaseAll again posts nothing.
        backend.events.removeAll()
        input.releaseAll()
        XCTAssertTrue(backend.events.isEmpty)
    }

    func testDragEmitsDraggedMoveAndClickCountAndPermissionCheck() {
        let backend = FakeInputBackend()
        let input = InputController(backend: backend, layout: MappedKeyboardLayout.usQWERTY)

        XCTAssertEqual(input.perform(.pointerMove(to: Point(x: 10, y: 10))), .ok)
        XCTAssertEqual(input.perform(.button(button: .left, down: true, at: Point(x: 10, y: 10), clickCount: 1)), .ok)
        XCTAssertEqual(input.perform(.pointerMove(to: Point(x: 80, y: 90))), .ok)
        XCTAssertEqual(input.perform(.button(button: .left, down: false, at: Point(x: 80, y: 90), clickCount: 1)), .ok)
        XCTAssertEqual(input.perform(.button(button: .left, down: true, at: Point(x: 80, y: 90), clickCount: 3)), .ok)

        XCTAssertEqual(backend.events, [
            .move(Point(x: 10, y: 10), dragging: nil, modifiers: 0),
            .button(.left, down: true, Point(x: 10, y: 10), clickCount: 1, modifiers: 0),
            .move(Point(x: 80, y: 90), dragging: .left, modifiers: 0),
            .button(.left, down: false, Point(x: 80, y: 90), clickCount: 1, modifiers: 0),
            .button(.left, down: true, Point(x: 80, y: 90), clickCount: 3, modifiers: 0),
        ])

        // Scroll sign convention: positive dy reads further down -> negative Quartz lines.
        XCTAssertLessThan(SystemInputBackend.scrollLines(fromNotches: 1.0), 0)
        XCTAssertGreaterThan(SystemInputBackend.scrollLines(fromNotches: -1.0), 0)
        XCTAssertEqual(SystemInputBackend.scrollLines(fromNotches: 0.0), 0)

        // Missing permission returns .notPermitted and posts nothing.
        backend.isPermitted = false
        backend.events.removeAll()
        XCTAssertEqual(input.perform(.text(grapheme: "é")), .notPermitted)
        XCTAssertTrue(backend.events.isEmpty)
    }

    func testTakeoverOwnEventFilteringAndDoubleEscape() {
        var detector = TakeoverDetector()

        // Own events are always ignored, even double Escape.
        XCTAssertEqual(
            detector.process(TapEvent(kind: .pointer(.moved), eventSourceUserData: InputController.injectedEventTag, timestamp: 1.0)),
            .ignore
        )
        XCTAssertEqual(
            detector.process(TapEvent(
                kind: .keyboard(keyCode: TakeoverDetector.escapeKeyCode, isKeyDown: true, isAutoRepeat: false),
                eventSourceUserData: InputController.injectedEventTag,
                timestamp: 1.1
            )),
            .ignore
        )
        XCTAssertEqual(
            detector.process(TapEvent(
                kind: .keyboard(keyCode: TakeoverDetector.escapeKeyCode, isKeyDown: true, isAutoRepeat: false),
                eventSourceUserData: InputController.injectedEventTag,
                timestamp: 1.2
            )),
            .ignore
        )

        // Tap disabled asks to re-enable immediately.
        XCTAssertEqual(detector.process(TapEvent(kind: .tapDisabled, timestamp: 1.3)), .reenableTap)

        // Single Escape reports keyboard; auto-repeat does not trigger emergency stop.
        XCTAssertEqual(
            detector.process(TapEvent(
                kind: .keyboard(keyCode: TakeoverDetector.escapeKeyCode, isKeyDown: true, isAutoRepeat: false),
                timestamp: 2.0
            )),
            .activity(.keyboard)
        )
        XCTAssertEqual(
            detector.process(TapEvent(
                kind: .keyboard(keyCode: TakeoverDetector.escapeKeyCode, isKeyDown: true, isAutoRepeat: true),
                timestamp: 2.2
            )),
            .ignore
        )
        // A mouse twitch between the two Escapes does not break double Escape.
        XCTAssertEqual(detector.process(TapEvent(kind: .pointer(.moved), timestamp: 2.4)), .activity(.pointer))
        // Second Escape within 1.0 s triggers emergencyStop.
        XCTAssertEqual(
            detector.process(TapEvent(
                kind: .keyboard(keyCode: TakeoverDetector.escapeKeyCode, isKeyDown: true, isAutoRepeat: false),
                timestamp: 2.95
            )),
            .activity(.emergencyStop)
        )

        // A third Escape right afterwards starts a fresh pair instead of double-triggering.
        XCTAssertEqual(
            detector.process(TapEvent(
                kind: .keyboard(keyCode: TakeoverDetector.escapeKeyCode, isKeyDown: true, isAutoRepeat: false),
                timestamp: 3.1
            )),
            .activity(.keyboard)
        )

        // More than 1.0 s later is NOT emergencyStop, but starts a fresh window.
        XCTAssertEqual(
            detector.process(TapEvent(
                kind: .keyboard(keyCode: TakeoverDetector.escapeKeyCode, isKeyDown: true, isAutoRepeat: false),
                timestamp: 4.15
            )),
            .activity(.keyboard)
        )
        // Intervening non-Escape key resets pending Escape.
        XCTAssertEqual(
            detector.process(TapEvent(
                kind: .keyboard(keyCode: UInt16(kVK_ANSI_A), isKeyDown: true, isAutoRepeat: false),
                timestamp: 4.3
            )),
            .activity(.keyboard)
        )
        XCTAssertEqual(
            detector.process(TapEvent(
                kind: .keyboard(keyCode: TakeoverDetector.escapeKeyCode, isKeyDown: true, isAutoRepeat: false),
                timestamp: 4.5
            )),
            .activity(.keyboard)
        )
        // Second Escape at exact 1.0 s boundary triggers emergencyStop.
        XCTAssertEqual(
            detector.process(TapEvent(
                kind: .keyboard(keyCode: TakeoverDetector.escapeKeyCode, isKeyDown: true, isAutoRepeat: false),
                timestamp: 5.5
            )),
            .activity(.emergencyStop)
        )
    }

    func testTakeoverCoordinatorRetriesAfterPermissionGrantAndReportsFailure() {
        final class FakeTakeoverMonitor: TakeoverMonitoring, @unchecked Sendable {
            private let lock = NSLock()
            var shouldFail = true
            var startAttempts = 0
            var stopCalls = 0

            func start(
                onActivity: @escaping @Sendable (HumanActivity) -> Void,
                onEmergencyStop: @escaping @Sendable () -> Void
            ) throws {
                try lock.withLock {
                    startAttempts += 1
                    if shouldFail {
                        throw PlatformError.permissionDenied(permission: .inputControl)
                    }
                }
            }

            func stop() {
                lock.withLock { stopCalls += 1 }
            }
        }

        // 1. Launch without Accessibility -> waitingForPermission -> grant Accessibility -> retries and runs.
        // Until then nothing is tried: macOS would put a dialog of its own on the screen, also right after an update.
        let monitor = FakeTakeoverMonitor()
        let coordinator = TakeoverCoordinator(
            monitor: monitor,
            onActivity: { _ in },
            onEmergencyStop: {}
        )
        XCTAssertEqual(coordinator.ensureRunning(inputControlGranted: false), .waitingForPermission)
        XCTAssertEqual(monitor.startAttempts, 0)

        monitor.shouldFail = false
        XCTAssertEqual(coordinator.ensureRunning(inputControlGranted: true), .running)
        XCTAssertEqual(monitor.startAttempts, 1)

        // Already running: does not restart tap.
        XCTAssertEqual(coordinator.ensureRunning(inputControlGranted: true), .running)
        XCTAssertEqual(monitor.startAttempts, 1)

        coordinator.stop()
        XCTAssertEqual(coordinator.state, .idle)
        XCTAssertEqual(monitor.stopCalls, 1)

        // 2. If tap still cannot start although input control is granted -> .failed.
        let brokenMonitor = FakeTakeoverMonitor()
        let brokenCoordinator = TakeoverCoordinator(
            monitor: brokenMonitor,
            onActivity: { _ in },
            onEmergencyStop: {}
        )
        XCTAssertEqual(brokenCoordinator.ensureRunning(inputControlGranted: true), .failed)
    }
}
