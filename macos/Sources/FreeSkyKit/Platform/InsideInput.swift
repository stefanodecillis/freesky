import CoreGraphics
import Foundation

/// The agent's hands inside one application: clicks go to its window by number, keys to its process.
/// The user's pointer is never used, and no window is raised. What cannot be done this way fails, and
/// the agent goes back to the whole screen for it, where everything works.
public final class InsideInputBackend: InputPostingBackend, @unchecked Sendable {
    /// If the user has this very application in front and has touched mouse or keyboard within this
    /// time, they are using it, and the agent keeps its hands off.
    static let usersTime: TimeInterval = 2
    /// Windows need to hear about a passing pointer, but not 125 times a second.
    static let hoverInterval: TimeInterval = 0.03
    /// After the move and before the press far outside, so that the target has taken the pointer in.
    static let moveSettle: TimeInterval = 0.015
    /// Between the press far outside and the click, so that a browser takes them for two.
    static let primerGap: TimeInterval = 0.1
    /// A shortcut may open something, and what follows is meant for that.
    static let settleTime: TimeInterval = 0.3
    /// So long the letters and the Enter that choose from a list may take to follow its click.
    static let listTime: TimeInterval = 4
    /// Far outside every window: a press there wakes a browser's page without touching anything.
    static let nowhere = (screen: Point(x: -1, y: -1), local: Point(x: -10_000, y: -10_000))
    static let keyWindowRetry: TimeInterval = 0.05
    static let returnKeys: Set<UInt16> = [36, 76]
    /// Lists that open a menu when pressed. A menu takes the keyboard of the whole Mac while it is open.
    static let listRoles: Set<String> = ["AXPopUpButton"]
    /// These open a menu too, and nothing can be chosen from them by typing.
    static let menuRoles: Set<String> = ["AXMenuButton", "AXMenuBarItem", "AXMenuItem", "AXMenu"]

    private enum Held {
        case click(window: UInt32, local: Point)
        /// A list was given the keyboard instead of a press.
        case list
    }

    private let system: any InsideSystem
    private let place: AgentPlace
    private let lock = NSLock()
    private var held: Held?
    private var lastHover: TimeInterval = -1
    private var settledAt: TimeInterval = 0
    private var listUntil: TimeInterval = 0
    private var keyReceivers: Set<UInt16> = []
    private var swallowed: Set<UInt16> = []
    private var prepared: (window: UInt32, at: TimeInterval)?
    private let refusalLock = NSLock()
    private var refused = false
    private var notFromInside = false
    private var interrupted = false

    public init(system: any InsideSystem, place: AgentPlace) {
        self.system = system
        self.place = place
    }

    public var isPermitted: Bool { true }
    public var wasRefusedThere: Bool { refusalLock.withLock { refused } }
    public var wasNotFromInside: Bool { refusalLock.withLock { notFromInside && !refused } }

    private func begin() { refusalLock.withLock { refused = false; notFromInside = false } }

    /// Always false: what is asked for cannot be done from inside, and the model has to hear why.
    private func elsewhere() -> Bool {
        refusalLock.withLock { notFromInside = true }
        return false
    }

    private struct Aim {
        let inside: InsideWindow
        let bounds: Rect
        let local: Point
        var screen: Point { Point(x: bounds.x + local.x, y: bounds.y + local.y) }
    }

    /// The window the agent works in, as it is now. `nil`, and a refusal, if it is gone or the user is
    /// using the application themselves.
    private func window() -> (inside: InsideWindow, bounds: Rect)? {
        guard let inside = place.inside else { return nil }
        // Never FreeSky itself, and never where macOS asks for a password or a permission.
        guard !system.isOffLimits(pid: inside.pid, bundleID: inside.appID) else { return nil }
        guard let bounds = system.bounds(of: inside.windowID),
              !(system.frontmostPID == inside.pid && system.userIdle < Self.usersTime) else {
            refusalLock.withLock { refused = true }
            return nil
        }
        return (inside, bounds)
    }

    /// Where a point of the picture is now. The window may have moved since the picture was taken, so
    /// the point is counted from the window's corner, never from the screen's.
    private func aim(_ point: Point) -> Aim? {
        guard let (inside, bounds) = window(), let local = place.local(point) else { return nil }
        guard local.x >= 0, local.y >= 0, local.x < bounds.w, local.y < bounds.h else {
            // Not in this window.
            _ = elsewhere()
            return nil
        }
        return Aim(inside: inside, bounds: bounds, local: local)
    }

    private func prepare(_ inside: InsideWindow, window: UInt32) {
        let now = system.now
        if let prepared, prepared.window == window, now - prepared.at < 0.25, now >= prepared.at { return }
        system.prepare(pid: inside.pid, window: window)
        prepared = (window, system.now)
    }

    // MARK: Pointer

    public func postPointerMove(to point: Point, dragging: MouseButton?, modifiers: CGEventFlags) -> Bool {
        begin()
        return lock.withLock {
            if dragging != nil {
                guard case .click(let window, _)? = held, let aim = aim(point) else { return false }
                return system.mouse(.dragged, pid: aim.inside.pid, window: window, at: aim.screen, local: aim.local, clickState: 1, phase: 3)
            }
            let now = system.now
            guard now - lastHover >= Self.hoverInterval || now < lastHover else { return true }
            lastHover = now
            // A passing pointer is no reason to refuse anything.
            guard let aim = aim(point) else {
                begin()
                return true
            }
            let window = system.window(of: aim.inside.pid, at: aim.screen) ?? aim.inside.windowID
            _ = system.mouse(.moved, pid: aim.inside.pid, window: window, at: aim.screen, local: local(aim, in: window), clickState: 0, phase: 0)
            return true
        }
    }

    /// A sheet of the application has its own corner.
    private func local(_ aim: Aim, in window: UInt32) -> Point {
        guard window != aim.inside.windowID, let bounds = system.bounds(of: window) else { return aim.local }
        return Point(x: aim.screen.x - bounds.x, y: aim.screen.y - bounds.y)
    }

    public func postMouseButton(
        button: MouseButton, down: Bool, at point: Point, clickCount: UInt8, modifiers: CGEventFlags
    ) -> Bool {
        begin()
        return lock.withLock {
            // A context menu would take the user's keyboard while it is open.
            guard button == .left else { return elsewhere() }
            return down ? press(at: point, clickCount: clickCount) : release(at: point, clickCount: clickCount)
        }
    }

    private func press(at point: Point, clickCount: UInt8) -> Bool {
        held = nil
        listUntil = 0
        guard let aim = aim(point) else { return false }
        let role = system.role(at: aim.screen, pid: aim.inside.pid)
        if let role, Self.menuRoles.contains(role) { return elsewhere() }
        if let role, Self.listRoles.contains(role) {
            // Not pressed: its menu would hold the keyboard of the whole Mac. It gets the application's
            // keyboard instead, and what is typed next chooses from it.
            prepare(aim.inside, window: aim.inside.windowID)
            guard system.focus(at: aim.screen, pid: aim.inside.pid) else { return elsewhere() }
            held = .list
            listUntil = system.now + Self.listTime
            return true
        }
        let window = system.window(of: aim.inside.pid, at: aim.screen) ?? aim.inside.windowID
        // A sheet has come or gone since the core looked at this place: it has to look again.
        if let judged = place.judgement(at: point), judged != window { return false }
        let local = local(aim, in: window)
        prepare(aim.inside, window: window)
        let pid = aim.inside.pid
        if clickCount <= 1 {
            guard system.mouse(.moved, pid: pid, window: window, at: aim.screen, local: local, clickState: 0, phase: 2) else { return false }
            system.wait(Self.moveSettle)
            let far = Self.nowhere
            _ = system.mouse(.down, pid: pid, window: window, at: far.screen, local: far.local, clickState: 1, phase: 1)
            system.wait(0.001)
            _ = system.mouse(.up, pid: pid, window: window, at: far.screen, local: far.local, clickState: 1, phase: 2)
            system.wait(Self.primerGap)
        }
        guard system.mouse(.down, pid: pid, window: window, at: aim.screen, local: local, clickState: Int(max(1, clickCount)), phase: 3) else {
            return false
        }
        held = .click(window: window, local: local)
        return true
    }

    private func release(at point: Point, clickCount: UInt8) -> Bool {
        defer { held = nil }
        switch held {
        case nil: return false
        case .list: return true
        case .click(let window, let pressed):
            guard let (inside, bounds) = self.window() else { return false }
            let local = place.local(point).map { there -> Point in
                // Let go where the agent means, also after a drag.
                guard window == inside.windowID else { return pressed }
                return there
            } ?? pressed
            let screen = window == inside.windowID
                ? Point(x: bounds.x + local.x, y: bounds.y + local.y)
                : (system.bounds(of: window).map { Point(x: $0.x + local.x, y: $0.y + local.y) } ?? Point(x: bounds.x + local.x, y: bounds.y + local.y))
            return system.mouse(.up, pid: inside.pid, window: window, at: screen, local: local, clickState: Int(max(1, clickCount)), phase: 3)
        }
    }

    public func postScroll(dx: Double, dy: Double) -> Bool {
        begin()
        return lock.withLock {
            guard let (inside, bounds) = window() else { return false }
            // In the middle of the window, unless the pointer was last somewhere in it.
            let local = Point(x: bounds.w / 2, y: bounds.h / 2)
            let screen = Point(x: bounds.x + local.x, y: bounds.y + local.y)
            return system.scroll(dx: dx, dy: dy, pid: inside.pid, window: inside.windowID, at: screen, local: local)
        }
    }

    // MARK: Keyboard

    /// Keys go to a process, not to a window, so they are sent only while the window the agent works
    /// in is the one that takes them.
    private func receiver() -> InsideWindow? {
        guard let (inside, _) = window() else { return nil }
        // An application that is slow to answer is asked once more. Without an answer nothing is sent:
        // nobody knows where it would arrive.
        var key = system.keyWindow(of: inside.pid)
        if key == nil {
            // An application that was started in the background has none until it is told that it is active.
            prepare(inside, window: inside.windowID)
            system.wait(Self.keyWindowRetry)
            key = system.keyWindow(of: inside.pid)
        }
        // Still none: if this is its only window, there is nowhere else for the keys to arrive.
        if key == nil, system.windows(of: inside.pid).map(\.id) == [inside.windowID] { key = inside.windowID }
        guard let key else { return nil }
        guard key == inside.windowID else {
            // A window of the user's in the same application has its keyboard now.
            refusalLock.withLock { refused = true }
            return nil
        }
        prepare(inside, window: inside.windowID)
        return inside
    }

    public func postKey(keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: CGEventFlags) -> Bool {
        begin()
        return lock.withLock {
            if !down {
                if swallowed.remove(keyCode) != nil { return true }
                guard keyReceivers.remove(keyCode) != nil, let inside = place.inside else { return false }
                return system.key(keyCode: keyCode, down: false, isModifier: isModifier, modifiers: modifiers.rawValue, pid: inside.pid)
            }
            // The Enter after the letters that chose from a list: there is nothing left to confirm, and
            // in a form it would send the form.
            if Self.returnKeys.contains(keyCode), system.now < listUntil, modifiers.isEmpty {
                listUntil = 0
                swallowed.insert(keyCode)
                return true
            }
            if !isModifier {
                listUntil = 0
                guard settle() else { return false }
            }
            guard let inside = receiver() else { return false }
            if !isModifier, modifiers.contains(.maskCommand) {
                settledAt = system.now + Self.settleTime
                // An earlier stop was about an earlier wait.
                refusalLock.withLock { interrupted = false }
            }
            keyReceivers.insert(keyCode)
            return system.key(keyCode: keyCode, down: true, isModifier: isModifier, modifiers: modifiers.rawValue, pid: inside.pid)
        }
    }

    public func postUnicodeText(_ text: String) -> Bool {
        begin()
        return lock.withLock {
            guard settle(), let inside = receiver() else { return false }
            return system.text(text, pid: inside.pid)
        }
    }

    public func cancelPress() {
        lock.withLock { held = nil }
        refusalLock.withLock { interrupted = false }
    }

    public func interruptWait() {
        refusalLock.withLock { interrupted = true }
    }

    /// False if the agent was stopped while this waited. A stop that came when nothing waited is about
    /// nothing here: the core interrupts whenever the user does something, and the user is to go on
    /// working while the agent is inside.
    private func settle() -> Bool {
        var left = min(settledAt - system.now, Self.settleTime)
        while left > 0 {
            if stopped() { return false }
            let slice = min(left, 0.02)
            system.wait(slice)
            left -= slice
            if left <= 0, stopped() { return false }
        }
        return true
    }

    /// A stop ends the wait it met, and only that one.
    private func stopped() -> Bool {
        guard refusalLock.withLock({ interrupted }) else { return false }
        refusalLock.withLock { interrupted = false }
        settledAt = 0
        return true
    }
}

/// Sends every event to the hands of the place the agent is in: the whole screen, as always, or one
/// application. On the whole screen nothing is different from what it was without this.
public final class PlaceInputBackend: InputPostingBackend, @unchecked Sendable {
    private let whole: any InputPostingBackend
    private let inside: any InputPostingBackend
    private let place: AgentPlace

    public init(whole: any InputPostingBackend, inside: any InputPostingBackend, place: AgentPlace) {
        self.whole = whole
        self.inside = inside
        self.place = place
    }

    private var hands: any InputPostingBackend { place.isInside ? inside : whole }

    public var isPermitted: Bool { whole.isPermitted }
    public var wasRefusedThere: Bool { place.isInside && inside.wasRefusedThere }
    public var wasNotFromInside: Bool { place.isInside && inside.wasNotFromInside }

    public func postPointerMove(to point: Point, dragging: MouseButton?, modifiers: CGEventFlags) -> Bool {
        hands.postPointerMove(to: point, dragging: dragging, modifiers: modifiers)
    }

    public func postMouseButton(button: MouseButton, down: Bool, at point: Point, clickCount: UInt8, modifiers: CGEventFlags) -> Bool {
        hands.postMouseButton(button: button, down: down, at: point, clickCount: clickCount, modifiers: modifiers)
    }

    public func postScroll(dx: Double, dy: Double) -> Bool { hands.postScroll(dx: dx, dy: dy) }

    public func postKey(keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: CGEventFlags) -> Bool {
        hands.postKey(keyCode: keyCode, down: down, isModifier: isModifier, modifiers: modifiers)
    }

    public func postUnicodeText(_ text: String) -> Bool { hands.postUnicodeText(text) }

    /// Both: the agent may have changed places since the press.
    public func cancelPress() {
        whole.cancelPress()
        inside.cancelPress()
    }

    public func interruptWait() {
        whole.interruptWait()
        inside.interruptWait()
    }
}
