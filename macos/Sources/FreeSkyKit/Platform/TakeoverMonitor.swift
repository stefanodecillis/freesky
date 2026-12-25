import Carbon
import CoreGraphics
import Foundation

public struct TapEvent: Equatable, Sendable {
    public enum Kind: Equatable, Sendable {
        case pointer
        case keyboard(keyCode: UInt16, isKeyDown: Bool, isAutoRepeat: Bool)
        case modifierChanged
        case tapDisabled
        case other
    }

    public let kind: Kind
    public let eventSourceUserData: Int64
    public let timestamp: TimeInterval

    public init(kind: Kind, eventSourceUserData: Int64 = 0, timestamp: TimeInterval) {
        self.kind = kind
        self.eventSourceUserData = eventSourceUserData
        self.timestamp = timestamp
    }
}

public enum TakeoverDecision: Equatable, Sendable {
    case ignore
    case reenableTap
    case activity(HumanActivity)
}

/// Pure, clock-injectable takeover and double-Escape detector.
public struct TakeoverDetector: Sendable {
    public static let escapeKeyCode: UInt16 = UInt16(kVK_Escape)
    public static let doubleEscapeWindow: TimeInterval = 1.0

    public let ownEventTag: Int64
    private var lastEscapeTimestamp: TimeInterval?

    public init(ownEventTag: Int64 = InputController.injectedEventTag) {
        self.ownEventTag = ownEventTag
    }

    public mutating func process(_ event: TapEvent) -> TakeoverDecision {
        if event.kind == .tapDisabled {
            return .reenableTap
        }
        if event.eventSourceUserData == ownEventTag {
            return .ignore
        }

        switch event.kind {
        case .tapDisabled:
            return .reenableTap

        case .pointer:
            // Preserve a pending first Escape so a panicked mouse twitch does not cancel double-Escape.
            return .activity(.pointer)

        case .modifierChanged:
            lastEscapeTimestamp = nil
            return .activity(.keyboard)

        case .keyboard(let keyCode, let isKeyDown, let isAutoRepeat):
            guard isKeyDown else {
                return .ignore
            }
            if keyCode == Self.escapeKeyCode {
                guard !isAutoRepeat else {
                    return .ignore
                }
                if let previous = lastEscapeTimestamp,
                   event.timestamp >= previous,
                   event.timestamp - previous <= Self.doubleEscapeWindow {
                    lastEscapeTimestamp = nil
                    return .activity(.emergencyStop)
                }
                lastEscapeTimestamp = event.timestamp
                return .activity(.keyboard)
            }
            lastEscapeTimestamp = nil
            return .activity(.keyboard)

        case .other:
            return .ignore
        }
    }

    public mutating func reset() {
        lastEscapeTimestamp = nil
    }
}

public protocol TakeoverMonitoring: AnyObject, Sendable {
    func start(
        onActivity: @escaping @Sendable (HumanActivity) -> Void,
        onEmergencyStop: @escaping @Sendable () -> Void
    ) throws
    func stop()
}

public enum TakeoverMonitorState: Equatable, Sendable {
    case idle
    case running
    case waitingForPermission
    case failed
}

public protocol TakeoverControlling: AnyObject, Sendable {
    var state: TakeoverMonitorState { get }
    @discardableResult
    func ensureRunning(inputControlGranted: Bool) -> TakeoverMonitorState
    func stop()
}

/// Manages the lifecycle of a `TakeoverMonitoring` event tap so it can be tried at launch,
/// retried when Accessibility is granted, and verified before every session activation.
public final class TakeoverCoordinator: TakeoverControlling, @unchecked Sendable {
    private let monitor: any TakeoverMonitoring
    private let onActivity: @Sendable (HumanActivity) -> Void
    private let onEmergencyStop: @Sendable () -> Void
    private let lock = NSLock()
    private var currentState: TakeoverMonitorState = .idle

    public init(
        monitor: any TakeoverMonitoring,
        onActivity: @escaping @Sendable (HumanActivity) -> Void,
        onEmergencyStop: @escaping @Sendable () -> Void
    ) {
        self.monitor = monitor
        self.onActivity = onActivity
        self.onEmergencyStop = onEmergencyStop
    }

    public var state: TakeoverMonitorState {
        lock.withLock { currentState }
    }

    @discardableResult
    public func ensureRunning(inputControlGranted: Bool) -> TakeoverMonitorState {
        lock.withLock {
            if currentState == .running {
                return .running
            }
            do {
                try monitor.start(onActivity: onActivity, onEmergencyStop: onEmergencyStop)
                currentState = .running
            } catch {
                currentState = inputControlGranted ? .failed : .waitingForPermission
            }
            return currentState
        }
    }

    public func stop() {
        lock.withLock {
            monitor.stop()
            currentState = .idle
        }
    }
}

/// Listen-only CGEventTap running on its own thread. Calls `onEmergencyStop` directly
/// from the tap thread on double Escape and re-enables itself if macOS disables it.
public final class SystemTakeoverMonitor: TakeoverMonitoring, @unchecked Sendable {
    private final class TapState: @unchecked Sendable {
        var detector = TakeoverDetector()
        var tapPort: CFMachPort?
        var lastPointerReport: TimeInterval = -1
        let onActivity: @Sendable (HumanActivity) -> Void
        let onEmergencyStop: @Sendable () -> Void

        init(
            onActivity: @escaping @Sendable (HumanActivity) -> Void,
            onEmergencyStop: @escaping @Sendable () -> Void
        ) {
            self.onActivity = onActivity
            self.onEmergencyStop = onEmergencyStop
        }
    }

    private let lock = NSLock()
    private var thread: Thread?
    private var runLoop: CFRunLoop?
    private var tapPort: CFMachPort?
    private var runLoopSource: CFRunLoopSource?
    private var retainedState: Unmanaged<TapState>?

    public init() {}

    deinit {
        stop()
    }

    public func start(
        onActivity: @escaping @Sendable (HumanActivity) -> Void,
        onEmergencyStop: @escaping @Sendable () -> Void
    ) throws {
        let alreadyRunning = lock.withLock { thread != nil }
        guard !alreadyRunning else { return }

        let ready = DispatchSemaphore(value: 0)
        final class StartResult: @unchecked Sendable {
            var error: PlatformError?
        }
        let result = StartResult()

        let worker = Thread { [weak self] in
            guard let self else {
                ready.signal()
                return
            }
            let state = TapState(onActivity: onActivity, onEmergencyStop: onEmergencyStop)
            let retained = Unmanaged.passRetained(state)

            let eventTypes: [CGEventType] = [
                .mouseMoved,
                .leftMouseDown,
                .rightMouseDown,
                .otherMouseDown,
                .leftMouseDragged,
                .rightMouseDragged,
                .otherMouseDragged,
                .scrollWheel,
                .keyDown,
                .flagsChanged,
            ]
            var mask: CGEventMask = 0
            for type in eventTypes {
                mask |= (1 << type.rawValue)
            }

            guard let tap = CGEvent.tapCreate(
                tap: .cgSessionEventTap,
                place: .headInsertEventTap,
                options: .listenOnly,
                eventsOfInterest: mask,
                callback: SystemTakeoverMonitor.tapCallback,
                userInfo: retained.toOpaque()
            ) else {
                retained.release()
                result.error = .permissionDenied(permission: .inputControl)
                ready.signal()
                return
            }

            state.tapPort = tap
            let source = CFMachPortCreateRunLoopSource(kCFAllocatorDefault, tap, 0)
            let currentLoop = CFRunLoopGetCurrent()

            self.lock.withLock {
                self.tapPort = tap
                self.runLoopSource = source
                self.runLoop = currentLoop
                self.retainedState = retained
            }

            CFRunLoopAddSource(currentLoop, source, .commonModes)
            CGEvent.tapEnable(tap: tap, enable: true)
            ready.signal()

            CFRunLoopRun()

            if let source {
                CFRunLoopRemoveSource(currentLoop, source, .commonModes)
            }
            CFMachPortInvalidate(tap)
            self.lock.withLock {
                self.tapPort = nil
                self.runLoopSource = nil
                self.runLoop = nil
                self.thread = nil
                self.retainedState = nil
            }
            retained.release()
        }
        worker.name = "io.github.freesky.takeover-tap"
        worker.qualityOfService = .userInteractive

        lock.withLock {
            thread = worker
        }
        worker.start()
        ready.wait()

        if let error = result.error {
            lock.withLock { thread = nil }
            throw error
        }
    }

    public func stop() {
        let loopToStop: CFRunLoop? = lock.withLock {
            if let tap = tapPort {
                CGEvent.tapEnable(tap: tap, enable: false)
            }
            return runLoop
        }
        if let loopToStop {
            CFRunLoopStop(loopToStop)
        }
    }

    private static let tapCallback: CGEventTapCallBack = { _, type, cgEvent, userInfo in
        guard let userInfo else { return Unmanaged.passUnretained(cgEvent) }
        let state = Unmanaged<TapState>.fromOpaque(userInfo).takeUnretainedValue()
        let now = ProcessInfo.processInfo.systemUptime

        let kind: TapEvent.Kind
        switch type {
        case .tapDisabledByTimeout, .tapDisabledByUserInput:
            kind = .tapDisabled
        case .mouseMoved, .leftMouseDown, .rightMouseDown, .otherMouseDown,
             .leftMouseDragged, .rightMouseDragged, .otherMouseDragged, .scrollWheel:
            kind = .pointer
        case .keyDown:
            let keyCode = UInt16(cgEvent.getIntegerValueField(.keyboardEventKeycode))
            let isAutoRepeat = cgEvent.getIntegerValueField(.keyboardEventAutorepeat) != 0
            kind = .keyboard(keyCode: keyCode, isKeyDown: true, isAutoRepeat: isAutoRepeat)
        case .flagsChanged:
            kind = .modifierChanged
        default:
            kind = .other
        }

        let userData = cgEvent.getIntegerValueField(.eventSourceUserData)
        let decision = state.detector.process(
            TapEvent(kind: kind, eventSourceUserData: userData, timestamp: now)
        )

        switch decision {
        case .ignore:
            break
        case .reenableTap:
            if let tap = state.tapPort {
                CGEvent.tapEnable(tap: tap, enable: true)
            }
        case .activity(.emergencyStop):
            state.onEmergencyStop()
            state.onActivity(.emergencyStop)
        case .activity(.pointer):
            // Coalesce high-frequency mouseMoved bursts while delivering clicks immediately.
            if type == .mouseMoved && now - state.lastPointerReport < 0.05 {
                break
            }
            state.lastPointerReport = now
            state.onActivity(.pointer)
        case .activity(.keyboard):
            state.onActivity(.keyboard)
        }

        return Unmanaged.passUnretained(cgEvent)
    }
}
