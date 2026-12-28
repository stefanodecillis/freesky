import ApplicationServices
import CoreGraphics
import Foundation

public protocol InputPostingBackend: Sendable {
    var isPermitted: Bool { get }
    func postPointerMove(to point: Point, dragging: MouseButton?, modifiers: CGEventFlags) -> Bool
    func postMouseButton(button: MouseButton, down: Bool, at point: Point, clickCount: UInt8, modifiers: CGEventFlags) -> Bool
    func postScroll(dx: Double, dy: Double) -> Bool
    func postKey(keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: CGEventFlags) -> Bool
    func postUnicodeText(_ text: String) -> Bool
    /// Before a release that is not the end of a click: what is held is let go without effect.
    func cancelPress()
    /// The agent is being stopped: a wait before a key ends, and that key is not sent. Called while
    /// another call may still be waiting. Holds until `cancelPress` or the next wait.
    func interruptWait()
    /// The last event was refused inside an application because the user is using that application
    /// themselves now, or its window is gone. The core tells the model so, instead of "not accepted".
    var wasRefusedThere: Bool { get }
    /// The last event failed because it cannot be done from inside an application at all.
    var wasNotFromInside: Bool { get }
}

extension InputPostingBackend {
    public func cancelPress() {}
    public func interruptWait() {}
    public var wasRefusedThere: Bool { false }
    public var wasNotFromInside: Bool { false }
}

/// Posts atomic `InputEvent`s synchronously on the calling thread and tracks held buttons/keys
/// so `releaseAll()` releases exactly what is held.
public final class InputController: @unchecked Sendable {
    /// Stored in `eventSourceUserData` on every injected CGEvent so the takeover monitor ignores our own events.
    public static let injectedEventTag: Int64 = 0x4652_4545_534B_5931 // "FREESKY1"

    private struct HeldKey: Equatable {
        let name: String
        let resolved: ResolvedKey
    }

    private let backend: any InputPostingBackend
    private let layout: any KeyboardLayoutProviding
    private let onPress: (@Sendable (Point) -> Void)?
    private let lock = NSLock()
    private var heldButtons: [MouseButton] = []
    private var heldKeys: [HeldKey] = []
    private var lastPointerLocation: Point = .zero

    /// `onPress` hears of every button that goes down, to show it.
    public init(
        backend: any InputPostingBackend,
        layout: any KeyboardLayoutProviding,
        onPress: (@Sendable (Point) -> Void)? = nil
    ) {
        self.backend = backend
        self.layout = layout
        self.onPress = onPress
    }

    public func perform(_ event: InputEvent) -> InputDispatchStatus {
        guard backend.isPermitted else {
            return .notPermitted
        }

        return lock.withLock {
            switch event {
            case .pointerMove(let to):
                let dragging = heldButtons.last
                let modifiers = activeModifierFlagsLocked()
                let ok = backend.postPointerMove(to: to, dragging: dragging, modifiers: modifiers)
                if ok {
                    lastPointerLocation = to
                }
                return ok ? .ok : failure

            case .button(let button, let down, let at, let clickCount):
                let modifiers = activeModifierFlagsLocked()
                // If releasing a held button at a different point without an intervening move,
                // emit a drag event first so macOS registers the drag gesture.
                if !down, heldButtons.contains(button), at != lastPointerLocation {
                    _ = backend.postPointerMove(to: at, dragging: button, modifiers: modifiers)
                }
                let ok = backend.postMouseButton(
                    button: button,
                    down: down,
                    at: at,
                    clickCount: max(1, clickCount),
                    modifiers: modifiers
                )
                if ok {
                    lastPointerLocation = at
                    if down {
                        if !heldButtons.contains(button) {
                            heldButtons.append(button)
                        }
                        onPress?(at)
                    } else {
                        heldButtons.removeAll { $0 == button }
                    }
                }
                return ok ? .ok : failure

            case .scroll(let dx, let dy):
                return backend.postScroll(dx: dx, dy: dy) ? .ok : failure

            case .key(let keyName, let down):
                guard let resolved = layout.resolve(keyName: keyName) else {
                    return .failed
                }
                let normalized = keyName.lowercased()
                let heldEntry = HeldKey(name: normalized, resolved: resolved)
                if down {
                    if !heldKeys.contains(heldEntry) {
                        heldKeys.append(heldEntry)
                    }
                } else {
                    heldKeys.removeAll { $0.name == normalized }
                }

                var flags = activeModifierFlagsLocked()
                if resolved.needsShift && !resolved.isModifier {
                    flags.insert(.maskShift)
                }
                let ok = backend.postKey(
                    keyCode: resolved.keyCode,
                    down: down,
                    isModifier: resolved.isModifier,
                    modifiers: flags
                )
                if !ok && down {
                    heldKeys.removeAll { $0.name == normalized }
                }
                return ok ? .ok : failure

            case .text(let grapheme):
                guard !grapheme.isEmpty else { return .ok }
                return backend.postUnicodeText(grapheme) ? .ok : failure
            }
        }
    }

    private var failure: InputDispatchStatus {
        backend.wasRefusedThere ? .notThere : backend.wasNotFromInside ? .notFromInside : .failed
    }

    /// Without the lock, which the call that waits is holding.
    public func interruptWait() {
        backend.interruptWait()
    }

    public func releaseAll() {
        lock.withLock {
            backend.cancelPress()
            let releasePoint = lastPointerLocation
            let buttonsToRelease = heldButtons.reversed()
            heldButtons.removeAll()
            let modifiersWhileReleasingButtons = activeModifierFlagsLocked()
            for button in buttonsToRelease {
                _ = backend.postMouseButton(
                    button: button,
                    down: false,
                    at: releasePoint,
                    clickCount: 1,
                    modifiers: modifiersWhileReleasingButtons
                )
            }

            while let key = heldKeys.popLast() {
                let flags = activeModifierFlagsLocked()
                _ = backend.postKey(
                    keyCode: key.resolved.keyCode,
                    down: false,
                    isModifier: key.resolved.isModifier,
                    modifiers: flags
                )
            }
        }
    }

    public var currentHeldButtons: [MouseButton] {
        lock.withLock { heldButtons }
    }

    public var currentHeldKeyNames: [String] {
        lock.withLock { heldKeys.map(\.name) }
    }

    private func activeModifierFlagsLocked() -> CGEventFlags {
        var flags: CGEventFlags = []
        for entry in heldKeys where entry.resolved.isModifier {
            flags.insert(entry.resolved.modifierFlag)
        }
        return flags
    }
}

/// Moves the one pointer the owner uses too. Only for a macOS without the functions that
/// `AgentInputBackend` needs. Compiled here; never invoked by unit tests.
public final class SystemInputBackend: InputPostingBackend, @unchecked Sendable {
    /// Positive `dy` in FreeSky moves content up (reads further down), which is negative wheel lines in Quartz.
    public static let linesPerWheelNotch: Double = 3.0

    /// Shared event source configured so synthetic input never suppresses local hardware
    /// mouse/keyboard events (preserving immediate takeover and double-Escape detection).
    private let eventSource: CGEventSource?

    public init() {
        let source = CGEventSource(stateID: .hidSystemState)
        if let source {
            source.userData = InputController.injectedEventTag
            source.localEventsSuppressionInterval = 0.0
            let permitAllLocal: CGEventFilterMask = [
                .permitLocalMouseEvents,
                .permitLocalKeyboardEvents,
                .permitSystemDefinedEvents,
            ]
            source.setLocalEventsFilterDuringSuppressionState(
                permitAllLocal,
                state: .eventSuppressionStateSuppressionInterval
            )
            source.setLocalEventsFilterDuringSuppressionState(
                permitAllLocal,
                state: .eventSuppressionStateRemoteMouseDrag
            )
        }
        self.eventSource = source
    }

    public var isPermitted: Bool {
        AXIsProcessTrusted() || CGPreflightPostEventAccess()
    }

    public static func scrollLines(fromNotches value: Double) -> Int32 {
        guard value != 0 else { return 0 }
        let scaled = (-value * linesPerWheelNotch).rounded()
        if scaled == 0 {
            return value > 0 ? -1 : 1
        }
        return Int32(clamping: Int(scaled))
    }

    public func postPointerMove(to point: Point, dragging: MouseButton?, modifiers: CGEventFlags) -> Bool {
        let type: CGEventType
        let cgButton: CGMouseButton
        switch dragging {
        case nil:
            type = .mouseMoved
            cgButton = .left
        case .left:
            type = .leftMouseDragged
            cgButton = .left
        case .right:
            type = .rightMouseDragged
            cgButton = .right
        case .middle:
            type = .otherMouseDragged
            cgButton = .center
        }
        guard let source = makeEventSource(),
              let event = CGEvent(
                  mouseEventSource: source,
                  mouseType: type,
                  mouseCursorPosition: CGPoint(x: point.x, y: point.y),
                  mouseButton: cgButton
              ) else {
            return false
        }
        event.flags = modifiers
        tagAndPost(event)
        return true
    }

    public func postMouseButton(
        button: MouseButton,
        down: Bool,
        at point: Point,
        clickCount: UInt8,
        modifiers: CGEventFlags
    ) -> Bool {
        let type: CGEventType
        let cgButton: CGMouseButton
        let buttonNumber: Int64
        switch button {
        case .left:
            type = down ? .leftMouseDown : .leftMouseUp
            cgButton = .left
            buttonNumber = 0
        case .right:
            type = down ? .rightMouseDown : .rightMouseUp
            cgButton = .right
            buttonNumber = 1
        case .middle:
            type = down ? .otherMouseDown : .otherMouseUp
            cgButton = .center
            buttonNumber = 2
        }
        guard let source = makeEventSource(),
              let event = CGEvent(
                  mouseEventSource: source,
                  mouseType: type,
                  mouseCursorPosition: CGPoint(x: point.x, y: point.y),
                  mouseButton: cgButton
              ) else {
            return false
        }
        event.setIntegerValueField(.mouseEventClickState, value: Int64(max(1, clickCount)))
        event.setIntegerValueField(.mouseEventButtonNumber, value: buttonNumber)
        event.flags = modifiers
        tagAndPost(event)
        return true
    }

    public func postScroll(dx: Double, dy: Double) -> Bool {
        let vertical = Self.scrollLines(fromNotches: dy)
        let horizontal = Self.scrollLines(fromNotches: dx)
        guard let source = makeEventSource(),
              let event = CGEvent(
                  scrollWheelEvent2Source: source,
                  units: .line,
                  wheelCount: 2,
                  wheel1: vertical,
                  wheel2: horizontal,
                  wheel3: 0
              ) else {
            return false
        }
        tagAndPost(event)
        return true
    }

    public func postKey(keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: CGEventFlags) -> Bool {
        guard let source = makeEventSource(),
              let event = CGEvent(keyboardEventSource: source, virtualKey: keyCode, keyDown: down) else {
            return false
        }
        if isModifier {
            event.type = .flagsChanged
        }
        event.flags = modifiers
        tagAndPost(event)
        return true
    }

    public func postUnicodeText(_ text: String) -> Bool {
        let units = Array(text.utf16)
        guard !units.isEmpty, let source = makeEventSource() else { return false }

        // CGEventKeyboardSetUnicodeString safely supports chunks up to 20 UTF-16 code units.
        let chunkSize = 16
        var offset = 0
        while offset < units.count {
            let end = min(offset + chunkSize, units.count)
            let chunk = Array(units[offset..<end])
            guard let down = CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: true),
                  let up = CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: false) else {
                return false
            }
            down.flags = []
            up.flags = []
            chunk.withUnsafeBufferPointer { buffer in
                guard let base = buffer.baseAddress else { return }
                down.keyboardSetUnicodeString(stringLength: buffer.count, unicodeString: base)
                up.keyboardSetUnicodeString(stringLength: buffer.count, unicodeString: base)
            }
            tagAndPost(down)
            tagAndPost(up)
            offset = end
        }
        return true
    }

    private func makeEventSource() -> CGEventSource? {
        eventSource
    }

    private func tagAndPost(_ event: CGEvent) {
        event.setIntegerValueField(.eventSourceUserData, value: InputController.injectedEventTag)
        event.post(tap: .cghidEventTap)
    }
}
