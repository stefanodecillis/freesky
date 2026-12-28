import CoreGraphics
import Foundation

/// The window a click at some point would reach.
public struct HitWindow: Equatable, Sendable {
    public let windowID: UInt32
    public let pid: Int32
    public let layer: Int
    /// Top left corner in global coordinates.
    public let origin: Point
    /// The system service that draws the content (open and save panels). It takes no posted clicks.
    public let hostPID: Int32?
    /// Where it lies, if the window server says so. Tells on which desktop it is.
    public let bounds: Rect?

    public init(
        windowID: UInt32, pid: Int32, layer: Int = 0, origin: Point = .zero, hostPID: Int32? = nil, bounds: Rect? = nil
    ) {
        self.windowID = windowID
        self.pid = pid
        self.layer = layer
        self.origin = origin
        self.hostPID = hostPID
        self.bounds = bounds
    }

    public static let popUpMenuLayer = 101
    var isMenu: Bool { layer == Self.popUpMenuLayer }
}

public enum MousePhase: Equatable, Sendable {
    case moved
    case dragged
    case down
    case up
}

/// What the owner's pointer is borrowed for.
public enum BorrowedAction: Equatable, Sendable {
    case click(MouseButton, clickCount: UInt8, modifiers: CGEventFlags)
    case scroll(dx: Double, dy: Double)
}

/// Everything the agent's input needs from macOS.
public protocol AgentInputSystem: Sendable {
    var isPermitted: Bool { get }
    var ownPID: Int32 { get }
    func hitWindow(at point: Point) -> HitWindow?
    /// Permission and password prompts of macOS. Only a person may answer them.
    func isSystemPrompt(pid: Int32) -> Bool
    /// Makes the application behave as if it was active with this window in front, while the
    /// owner's application stays where it is. Does nothing if that is already so.
    func prepare(pid: Int32, windowID: UInt32?)
    /// Ends what `prepare` began, unless the application really is in front.
    func letGo(of target: AgentTarget)
    /// The process that takes the keys: the application, or the service behind its open panel.
    func keyboardPID(for pid: Int32) -> Int32

    func sendMouse(
        _ phase: MousePhase, button: MouseButton, to window: HitWindow, at point: Point,
        clickCount: UInt8, modifiers: CGEventFlags
    ) -> Bool
    func sendScroll(dx: Double, dy: Double, to window: HitWindow, at point: Point) -> Bool
    func sendKey(keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: CGEventFlags, to pid: Int32) -> Bool
    func sendText(_ text: String, to pid: Int32) -> Bool

    /// Presses the control at the point through Accessibility, if it belongs to this window.
    func press(at point: Point, button: MouseButton, in window: HitWindow) -> Bool
    func ownerHoldsButton() -> Bool
    /// Remembers the state before a press, for `fileDragBegan`.
    func expectDrag()
    /// Whether the application made files or other content of the drag since `expectDrag`.
    func fileDragBegan() -> Bool
    /// Keeps movements of the real mouse from the applications, until `releaseMouse` or until this
    /// has not been asked for a moment. A button of the owner calls `onPress` first, then counts.
    func holdMouse(onPress: @escaping @Sendable () -> Void)
    /// Lets go once the application has had the time to take what was dropped.
    func releaseMouse()
    /// Uses the real pointer for a few milliseconds and puts it back.
    func borrowPointer(at point: Point, for action: BorrowedAction) -> Bool

    /// The application the user has in front.
    var frontmostPID: Int32? { get }
    /// The window that would take this application's keys.
    func keyWindow(of pid: Int32) -> KeyWindow?
}

/// The window of an application that takes its keys.
public struct KeyWindow: Equatable, Sendable {
    public let bounds: Rect
    /// The service that draws it and takes the keys in its place, if it is a panel for opening or saving.
    public let hostPID: Int32?

    public init(bounds: Rect, hostPID: Int32? = nil) {
        self.bounds = bounds
        self.hostPID = hostPID
    }
}

/// Asked only on the agent's own desktop. Who knows nothing of it is never asked.
extension AgentInputSystem {
    public var frontmostPID: Int32? { nil }
    public func keyWindow(of pid: Int32) -> KeyWindow? { nil }
}

public enum DeliveryRoute: Equatable, Sendable {
    /// Events go straight to the window.
    case posted
    /// The control is pressed through Accessibility, else with the borrowed pointer.
    case pressed

    /// The Dock (20), the menu bar (24) and what lies around them take no posted events.
    static let chromeLayers = 20...25

    public static func choose(for window: HitWindow) -> DeliveryRoute {
        window.hostPID != nil || chromeLayers.contains(window.layer) ? .pressed : .posted
    }
}

/// Gives the agent a pointer and a keyboard of its own. The owner's pointer stays where it is, and
/// their keys go where they always go: events are sent to the process of the target window only.
public final class AgentInputBackend: InputPostingBackend, @unchecked Sendable {
    /// Windows need to hear about a passing pointer, but not 125 times a second.
    static let hoverInterval: TimeInterval = 0.03
    /// A shortcut may open a panel, and what follows is meant for that. Nobody types faster.
    static let settleTime: TimeInterval = 0.3
    /// The panels for opening and saving take longer: while "Go to the folder" opens, it selects its
    /// old path anew after up to 0.45 s, and what was typed before that is gone.
    static let panelSettleTime: TimeInterval = 0.8
    /// So long it may take until an application has begun to drag files.
    static let dragBeginTime: TimeInterval = 0.25
    /// A press that moved further than this was meant as a drag.
    static let pressSlack: Double = 6

    private struct Press {
        let button: MouseButton
        let window: HitWindow
        let route: DeliveryRoute
        let at: Point
        var dragged = false
        /// Since when the real mouse is held back for this drag.
        var holdingSince: TimeInterval?
    }

    private let system: any AgentInputSystem
    private let targets: AgentTargetStore
    private let desktop: AgentDesktopState?
    private let clock: @Sendable () -> TimeInterval
    private let pause: @Sendable (TimeInterval) -> Void
    private let lock = NSLock()
    private var settledAt: TimeInterval = 0
    private let interruptLock = NSLock()
    private var interrupted = false
    private var pointer: Point = .zero
    private var lastHover: TimeInterval = -1
    private var press: Press?
    /// Who got the key down also gets the key up, whatever the target is by then.
    private var keyReceivers: [UInt16: Int32] = [:]
    /// Why the last event failed, see `wasRefusedThere`.
    private let refusalLock = NSLock()
    private var refusedThere = false

    public var wasRefusedThere: Bool { refusalLock.withLock { refusedThere } }

    private func refuseThere() { refusalLock.withLock { refusedThere = true } }
    private func begin() { refusalLock.withLock { refusedThere = false } }

    /// The window that takes the keys of an application on the agent's own desktop, asked not long ago.
    private var keyWindow: (pid: Int32, window: KeyWindow?, at: TimeInterval)?

    /// On its own desktop the agent's hands reach less far, see `isInReach`. Without `desktop` there is
    /// only the user's.
    public init(
        system: any AgentInputSystem,
        targets: AgentTargetStore,
        desktop: AgentDesktopState? = nil,
        clock: @escaping @Sendable () -> TimeInterval = { ProcessInfo.processInfo.systemUptime },
        pause: @escaping @Sendable (TimeInterval) -> Void = { Thread.sleep(forTimeInterval: $0) }
    ) {
        self.system = system
        self.targets = targets
        self.desktop = desktop
        self.clock = clock
        self.pause = pause
    }

    public var isPermitted: Bool { system.isPermitted }

    public func postPointerMove(to point: Point, dragging: MouseButton?, modifiers: CGEventFlags) -> Bool {
        begin()
        return lock.withLock {
            pointer = point
            if let button = dragging {
                return drag(button, to: point, modifiers: modifiers)
            }
            hover(at: point, modifiers: modifiers)
            return true
        }
    }

    private func drag(_ button: MouseButton, to point: Point, modifiers: CGEventFlags) -> Bool {
        guard var press else { return false }
        if !press.dragged, hypot(point.x - press.at.x, point.y - press.at.y) > Self.pressSlack {
            press.dragged = true
            // On its own desktop the agent never holds the user's mouse back: they are working with it.
            if press.route == .posted, !isAway {
                guard !system.ownerHoldsButton() else { return false }
                press.holdingSince = clock()
            }
        }
        var givenUp = false
        defer { self.press = givenUp ? nil : press }
        guard press.route == .posted else { return true }
        // Files follow the real pointer wherever it is, so there they cannot be dragged at all.
        if isAway, system.fileDragBegan() {
            givenUp = true
            takeBack(press)
            return false
        }
        // macOS lets files follow the real pointer, and a hand on the mouse would end the drag there.
        if let since = press.holdingSince {
            if system.fileDragBegan() || clock() - since < Self.dragBeginTime {
                system.holdMouse { [weak self] in self?.takeBackDrag() }
            } else {
                system.releaseMouse()
                press.holdingSince = nil
            }
        }
        return system.sendMouse(
            .dragged, button: button, to: press.window, at: point, clickCount: 1, modifiers: modifiers
        )
    }

    /// Goes back to where the drag began and lets go there, so that nothing is dropped on the way.
    private func takeBackDrag() {
        lock.withLock {
            guard let press, press.route == .posted, press.dragged else { return }
            self.press = nil
            takeBack(press)
        }
    }

    private func takeBack(_ press: Press) {
        for phase in [MousePhase.dragged, .up] {
            _ = system.sendMouse(
                phase, button: press.button, to: press.window, at: press.at, clickCount: 1, modifiers: []
            )
        }
        if press.holdingSince != nil { system.releaseMouse() }
    }

    public func postMouseButton(
        button: MouseButton, down: Bool, at point: Point, clickCount: UInt8, modifiers: CGEventFlags
    ) -> Bool {
        begin()
        return lock.withLock {
            pointer = point
            return down
                ? pressDown(button, at: point, clickCount: clickCount, modifiers: modifiers)
                : pressUp(button, at: point, clickCount: clickCount, modifiers: modifiers)
        }
    }

    private func pressDown(_ button: MouseButton, at point: Point, clickCount: UInt8, modifiers: CGEventFlags) -> Bool {
        guard let window = system.hitWindow(at: point), mayTouch(window), isInReach(window, at: point),
              targets.isJudged(window, under: point) else {
            return false
        }
        let route = DeliveryRoute.choose(for: window)
        // A press can give the keys to another window.
        keyWindow = nil
        if window.layer == 20 {
            // The Dock brings another application forward, and that is where the work goes on.
            targets.clear()
        } else if window.isMenu {
            // A menu belongs to the window it was opened from.
            targets.set(AgentTarget(pid: window.pid, windowID: targets.current?.windowID))
        } else {
            targets.set(AgentTarget(pid: window.pid, windowID: window.windowID))
        }
        press = Press(button: button, window: window, route: route, at: point)
        guard route == .posted else { return true }

        // Not for a menu, which would close, nor between the two clicks of a double click.
        if !window.isMenu, window.layer >= 0, clickCount <= 1 {
            system.prepare(pid: window.pid, windowID: window.windowID)
        }
        system.expectDrag()
        _ = system.sendMouse(.moved, button: button, to: window, at: point, clickCount: 0, modifiers: modifiers)
        let sent = system.sendMouse(
            .down, button: button, to: window, at: point, clickCount: clickCount, modifiers: modifiers
        )
        if !sent { press = nil }
        return sent
    }

    private func pressUp(_ button: MouseButton, at point: Point, clickCount: UInt8, modifiers: CGEventFlags) -> Bool {
        guard let press else { return false }
        self.press = nil
        if press.route == .posted {
            // What takes the drop was judged as well, and it must still be there.
            if press.dragged {
                guard let target = system.hitWindow(at: point), mayTouch(target), isInReach(target, at: point),
                      targets.isJudged(target, under: point) else {
                    takeBack(press)
                    return false
                }
            }
            defer { if press.holdingSince != nil { system.releaseMouse() } }
            return system.sendMouse(
                .up, button: button, to: press.window, at: point, clickCount: clickCount, modifiers: modifiers
            )
        }
        guard !press.dragged, isStillThere(press) else { return false }
        if clickCount <= 1, modifiers.isEmpty, system.press(at: press.at, button: button, in: press.window) {
            return true
        }
        // The user's pointer is not the agent's to borrow while they work beside it.
        guard !isAway, !system.ownerHoldsButton(), isStillThere(press) else { return false }
        return system.borrowPointer(
            at: press.at, for: .click(button, clickCount: clickCount, modifiers: modifiers)
        )
    }

    /// Something may have come up over the window since the button went down.
    private func isStillThere(_ press: Press) -> Bool {
        guard let now = system.hitWindow(at: press.at) else { return false }
        return now.windowID == press.window.windowID && now.pid == press.window.pid && mayTouch(now)
    }

    public func postScroll(dx: Double, dy: Double) -> Bool {
        begin()
        return lock.withLock {
            guard let window = system.hitWindow(at: pointer), mayTouch(window), isInReach(window, at: pointer) else {
                return false
            }
            if targets.current == nil, window.layer < 20 {
                targets.set(AgentTarget(pid: window.pid, windowID: window.windowID))
            }
            if DeliveryRoute.choose(for: window) == .posted {
                return system.sendScroll(dx: dx, dy: dy, to: window, at: pointer)
            }
            guard !isAway, !system.ownerHoldsButton() else { return false }
            return system.borrowPointer(at: pointer, for: .scroll(dx: dx, dy: dy))
        }
    }

    public func postKey(keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: CGEventFlags) -> Bool {
        begin()
        return lock.withLock {
            let receiver: Int32
            if !down, let held = keyReceivers.removeValue(forKey: keyCode) {
                receiver = held
            } else {
                if down, !isModifier, !settle() { return false }
                guard let pid = keyboardReceiver() else { return false }
                receiver = pid
            }
            if down { keyReceivers[keyCode] = receiver }
            let inPanel = receiver != targets.current?.pid
            if down, !isModifier, inPanel || modifiers.contains(.maskCommand) {
                settledAt = clock() + (inPanel ? Self.panelSettleTime : Self.settleTime)
                // An earlier stop was about an earlier wait.
                interruptLock.withLock { interrupted = false }
            }
            return system.sendKey(
                keyCode: keyCode, down: down, isModifier: isModifier, modifiers: modifiers, to: receiver
            )
        }
    }

    public func postUnicodeText(_ text: String) -> Bool {
        begin()
        return lock.withLock {
            guard settle(), let receiver = keyboardReceiver() else { return false }
            return system.sendText(text, to: receiver)
        }
    }

    /// The agent was stopped. A press that only happens at the release must not happen now, and what
    /// is being dragged goes back.
    public func cancelPress() {
        takeBackDrag()
        lock.withLock {
            if press?.route == .pressed { press = nil }
        }
        interruptLock.withLock { interrupted = false }
    }

    /// The task is over: the next one starts from what is in front then.
    public func finish() {
        guard let old = targets.clear() else { return }
        system.letGo(of: old)
    }

    public func interruptWait() {
        interruptLock.withLock { interrupted = true }
    }

    /// False if the agent was stopped meanwhile, or just before this began.
    private func settle() -> Bool {
        // Never longer than this, whatever the clock does.
        var left = min(settledAt - clock(), Self.panelSettleTime)
        while left > 0 {
            if interruptLock.withLock({ interrupted }) { return false }
            let slice = min(left, 0.02)
            pause(slice)
            left -= slice
            if left <= 0, interruptLock.withLock({ interrupted }) { return false }
        }
        return true
    }

    private func keyboardReceiver() -> Int32? {
        guard let target = targets.adoptForKeyboard(), mayReach(target.pid) else { return nil }
        // Also what draws the panel: macOS can show its own prompts within an application.
        let receiver: Int32
        if isAway {
            // The same window decides whether a key may go and who gets it. An application can have
            // a panel open on the user's desktop, and its service must not get the agent's keys.
            guard let window = keyWindowThere(of: target.pid) else {
                refuseThere()
                return nil
            }
            receiver = window.hostPID ?? target.pid
        } else {
            receiver = system.keyboardPID(for: target.pid)
        }
        guard mayReach(receiver) else { return nil }
        system.prepare(pid: target.pid, windowID: nil)
        return receiver
    }

    private func mayReach(_ pid: Int32) -> Bool {
        pid != system.ownPID && !system.isSystemPrompt(pid: pid)
    }

    private func mayTouch(_ window: HitWindow) -> Bool {
        mayReach(window.pid) && window.hostPID.map(mayReach) ?? true
    }

    private var isAway: Bool { desktop?.isAway ?? false }

    /// On its own desktop the agent touches only what is there for it: windows of applications that lie
    /// on that display, below its menu bar. The Dock, the menu bar and the desktop itself are the
    /// user's also there, and so is everything on any other display.
    private func isInReach(_ window: HitWindow, at point: Point) -> Bool {
        guard let desktop, desktop.isAway else { return true }
        let isThere = desktop.place.map { own in
            own.work.contains(point) && window.bounds.map(own.holds) ?? false
                && (window.isMenu || (0..<DeliveryRoute.chromeLayers.lowerBound).contains(window.layer))
        } ?? false
        if !isThere { refuseThere() }
        return isThere
    }

    /// Keys go to an application, not to a window. So on its own desktop the agent types only if the
    /// window that takes them lies there, and never into an application the user has in front: what
    /// it types would land in their work. `nil` if no key may go.
    private func keyWindowThere(of pid: Int32) -> KeyWindow? {
        // Asked for every key: the user can bring it forward between two letters.
        guard let own = desktop?.place, system.frontmostPID != pid else { return nil }
        let now = clock()
        let window: KeyWindow?
        // Text comes letter by letter, and each question to the application takes its time.
        if let known = keyWindow, known.pid == pid, now - known.at < 0.25, now >= known.at {
            window = known.window
        } else {
            window = system.keyWindow(of: pid)
            keyWindow = (pid, window, now)
        }
        return window.flatMap { own.holds($0.bounds) ? $0 : nil }
    }

    private func hover(at point: Point, modifiers: CGEventFlags) {
        let now = clock()
        guard now - lastHover >= Self.hoverInterval else { return }
        lastHover = now
        guard let window = system.hitWindow(at: point), mayTouch(window), isInReach(window, at: point),
              DeliveryRoute.choose(for: window) == .posted else {
            return
        }
        _ = system.sendMouse(.moved, button: .left, to: window, at: point, clickCount: 0, modifiers: modifiers)
    }
}
