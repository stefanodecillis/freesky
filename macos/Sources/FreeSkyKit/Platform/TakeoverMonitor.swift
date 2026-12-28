import Carbon
import CoreGraphics
import Foundation

public enum PointerUse: Equatable, Sendable {
    case moved
    case pressed
    case dragged
    case scrolled
}

public struct TapEvent: Equatable, Sendable {
    public enum Kind: Equatable, Sendable {
        case pointer(PointerUse)
        case keyboard(keyCode: UInt16, isKeyDown: Bool, isAutoRepeat: Bool)
        case modifierChanged
        case tapDisabled
        case other
    }

    public let kind: Kind
    public let eventSourceUserData: Int64
    /// The process that made the event; 0 for the hardware.
    public let sourcePID: Int32
    /// Held while a key goes down.
    public let modifiers: ShortcutModifiers
    public let location: Point
    public let timestamp: TimeInterval

    public init(
        kind: Kind,
        eventSourceUserData: Int64 = 0,
        sourcePID: Int32 = 0,
        modifiers: ShortcutModifiers = [],
        location: Point = .zero,
        timestamp: TimeInterval
    ) {
        self.kind = kind
        self.eventSourceUserData = eventSourceUserData
        self.sourcePID = sourcePID
        self.modifiers = modifiers
        self.location = location
        self.timestamp = timestamp
    }
}

/// What the owner is doing it to. Asked only when an event could count.
public protocol TakeoverSurroundings: Sendable {
    /// The application the agent works in, if it has one yet.
    var targetPID: Int32? { get }
    var frontmostPID: Int32? { get }
    /// The owner types to FreeSky itself, whatever application is in front.
    var ownWindowHasKeyboard: Bool { get }
    func pidUnderPointer(at point: Point) -> Int32?
    /// Muting is meant for FreeSky, whatever application is in front.
    func isMuteShortcut(keyCode: UInt16, modifiers: ShortcutModifiers) -> Bool
}

public enum TakeoverDecision: Equatable, Sendable {
    case ignore
    case reenableTap
    case activity(HumanActivity)
}

/// Pure, clock-injectable takeover and double-Escape detector.
///
/// With a pointer and a keyboard of its own, the agent goes on whatever the owner does. What they do in the
/// application it works in is reported all the same: after a click it has asked for, it waits until they
/// are done there. Moving the mouse never counts, a click, drag or scroll counts there, and a key counts
/// while that application is in front, unless it mutes FreeSky. Escape twice stops, whatever is in front.
/// Without surroundings the pointer is shared, and then everything the owner does counts.
public struct TakeoverDetector: Sendable {
    public static let escapeKeyCode: UInt16 = UInt16(kVK_Escape)
    public static let doubleEscapeWindow: TimeInterval = 1.0

    public let ownEventTag: Int64
    public let ownPID: Int32
    private let surroundings: (any TakeoverSurroundings)?
    private var lastEscapeTimestamp: TimeInterval?
    /// A drag belongs to where it began.
    private var pressCounted = false

    public init(
        ownEventTag: Int64 = InputController.injectedEventTag,
        ownPID: Int32 = ProcessInfo.processInfo.processIdentifier,
        surroundings: (any TakeoverSurroundings)? = nil
    ) {
        self.ownEventTag = ownEventTag
        self.ownPID = ownPID
        self.surroundings = surroundings
    }

    private func isOurs(_ event: TapEvent) -> Bool {
        event.eventSourceUserData == ownEventTag || event.sourcePID == ownPID
    }

    /// Where the owner has pressed or scrolled, in whatever application.
    public func touch(_ event: TapEvent) -> (at: Point, scrolled: Bool)? {
        guard !isOurs(event), case .pointer(let use) = event.kind else { return nil }
        return switch use {
        case .pressed: (event.location, false)
        case .scrolled: (event.location, true)
        case .moved, .dragged: nil
        }
    }

    /// A key that the user has pressed themselves, whatever it is and wherever it goes.
    public func isUsersKey(_ event: TapEvent) -> Bool {
        guard !isOurs(event), case .keyboard(_, true, false) = event.kind else { return false }
        return true
    }

    public mutating func process(_ event: TapEvent) -> TakeoverDecision {
        if event.kind == .tapDisabled {
            return .reenableTap
        }
        if isOurs(event) {
            return .ignore
        }

        switch event.kind {
        case .tapDisabled:
            return .reenableTap

        case .pointer(let use):
            // Preserve a pending first Escape so a panicked mouse twitch does not cancel double-Escape.
            return pointerCounts(use, at: event.location) ? .activity(.pointer) : .ignore

        case .modifierChanged:
            lastEscapeTimestamp = nil
            // On its own it does nothing to an application, and the agent's keyboard does not feel it.
            return surroundings == nil ? .activity(.keyboard) : .ignore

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
                return keyboardDecision()
            }
            lastEscapeTimestamp = nil
            if let surroundings, surroundings.isMuteShortcut(keyCode: keyCode, modifiers: event.modifiers) {
                return .ignore
            }
            return keyboardDecision()

        case .other:
            return .ignore
        }
    }

    private mutating func pointerCounts(_ use: PointerUse, at location: Point) -> Bool {
        guard let surroundings else { return true }
        switch use {
        case .moved:
            return false
        case .dragged:
            return pressCounted
        case .pressed:
            pressCounted = isInTarget(location, surroundings)
            return pressCounted
        case .scrolled:
            return isInTarget(location, surroundings)
        }
    }

    private func isInTarget(_ location: Point, _ surroundings: any TakeoverSurroundings) -> Bool {
        guard let target = surroundings.targetPID else { return false }
        // Better one pause too many than a hand that is not noticed.
        guard let under = surroundings.pidUnderPointer(at: location) else { return true }
        return under == target
    }

    private func keyboardDecision() -> TakeoverDecision {
        guard let surroundings else { return .activity(.keyboard) }
        guard let target = surroundings.targetPID, !surroundings.ownWindowHasKeyboard,
              (surroundings.frontmostPID ?? target) == target else {
            return .ignore
        }
        return .activity(.keyboard)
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
        var detector: TakeoverDetector
        var tapPort: CFMachPort?
        var lastPointerReport: TimeInterval = -1
        let onActivity: @Sendable (HumanActivity) -> Void
        let onEmergencyStop: @Sendable () -> Void
        let onTouch: @Sendable (Point, Bool) -> Void
        let onKey: @Sendable () -> Void

        init(
            detector: TakeoverDetector,
            onActivity: @escaping @Sendable (HumanActivity) -> Void,
            onEmergencyStop: @escaping @Sendable () -> Void,
            onTouch: @escaping @Sendable (Point, Bool) -> Void,
            onKey: @escaping @Sendable () -> Void
        ) {
            self.detector = detector
            self.onActivity = onActivity
            self.onEmergencyStop = onEmergencyStop
            self.onTouch = onTouch
            self.onKey = onKey
        }
    }

    private let surroundings: (any TakeoverSurroundings)?
    private let onTouch: @Sendable (Point, Bool) -> Void
    private let onKey: @Sendable () -> Void
    private let lock = NSLock()
    private var thread: Thread?
    private var runLoop: CFRunLoop?
    private var tapPort: CFMachPort?
    private var runLoopSource: CFRunLoopSource?
    private var retainedState: Unmanaged<TapState>?

    /// `onTouch` hears of every press and every scroll of the owner, `onKey` of every key they press,
    /// both on the thread of the tap.
    public init(
        surroundings: (any TakeoverSurroundings)? = nil,
        onKey: @escaping @Sendable () -> Void = {},
        onTouch: @escaping @Sendable (Point, Bool) -> Void = { _, _ in }
    ) {
        self.surroundings = surroundings
        self.onKey = onKey
        self.onTouch = onTouch
    }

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
            let state = TapState(
                detector: TakeoverDetector(surroundings: self.surroundings),
                onActivity: onActivity,
                onEmergencyStop: onEmergencyStop,
                onTouch: self.onTouch,
                onKey: self.onKey
            )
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
        case .mouseMoved:
            kind = .pointer(.moved)
        case .leftMouseDown, .rightMouseDown, .otherMouseDown:
            kind = .pointer(.pressed)
        case .leftMouseDragged, .rightMouseDragged, .otherMouseDragged:
            kind = .pointer(.dragged)
        case .scrollWheel:
            kind = .pointer(.scrolled)
        case .keyDown:
            let keyCode = UInt16(cgEvent.getIntegerValueField(.keyboardEventKeycode))
            let isAutoRepeat = cgEvent.getIntegerValueField(.keyboardEventAutorepeat) != 0
            kind = .keyboard(keyCode: keyCode, isKeyDown: true, isAutoRepeat: isAutoRepeat)
        case .flagsChanged:
            kind = .modifierChanged
        default:
            kind = .other
        }

        // A hand on the trackpad scrolls 120 times a second, and once is enough to notice it.
        if type == .scrollWheel, now - state.lastPointerReport < 0.05 {
            return Unmanaged.passUnretained(cgEvent)
        }
        let event = TapEvent(
            kind: kind,
            eventSourceUserData: cgEvent.getIntegerValueField(.eventSourceUserData),
            sourcePID: Int32(truncatingIfNeeded: cgEvent.getIntegerValueField(.eventSourceUnixProcessID)),
            modifiers: ShortcutModifiers(cgEvent.flags),
            location: Point(x: cgEvent.location.x, y: cgEvent.location.y),
            timestamp: now
        )
        if let touch = state.detector.touch(event) { state.onTouch(touch.at, touch.scrolled) }
        if state.detector.isUsersKey(event) { state.onKey() }
        let decision = state.detector.process(event)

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
