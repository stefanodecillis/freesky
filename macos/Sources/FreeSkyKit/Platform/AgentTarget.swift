import Foundation

/// The application and window the agent works in. The owner may have something else in front.
public struct AgentTarget: Equatable, Sendable {
    public let pid: Int32
    public let windowID: UInt32?

    public init(pid: Int32, windowID: UInt32? = nil) {
        self.pid = pid
        self.windowID = windowID
    }
}

/// Shared between input, Accessibility, the app launcher and the takeover monitor, so that all of
/// them mean the same application: the one that is judged is the one that gets the keys.
public final class AgentTargetStore: @unchecked Sendable {
    private let lock = NSLock()
    private let isAlive: @Sendable (Int32) -> Bool
    private var target: AgentTarget?
    private var judgedWindowOf: Int32?
    private var judgedFocusOf: Int32?
    private var judgedPoints: [(point: Point, pid: Int32, windowID: UInt32)] = []

    public init(isAlive: @escaping @Sendable (Int32) -> Bool = { kill($0, 0) == 0 || errno == EPERM }) {
        self.isAlive = isAlive
    }

    public var current: AgentTarget? {
        lock.withLock { living() }
    }

    private func living() -> AgentTarget? {
        guard let target else { return nil }
        guard isAlive(target.pid) else {
            self.target = nil
            return nil
        }
        return target
    }

    public func set(_ new: AgentTarget) {
        lock.withLock {
            target = new
            judgedWindowOf = nil
            judgedFocusOf = nil
        }
    }

    /// Forgets the target and returns what it was.
    @discardableResult
    public func clear() -> AgentTarget? {
        lock.withLock {
            defer {
                target = nil
                judgedWindowOf = nil
                judgedFocusOf = nil
            }
            return target
        }
    }

    /// The core was told about the active window of this application.
    public func noteWindow(of pid: Int32) {
        lock.withLock { judgedWindowOf = pid }
    }

    /// The core was told about the focused element of this application. It asks for that only to
    /// judge an action.
    public func noteFocus(of pid: Int32) {
        lock.withLock { judgedFocusOf = pid }
    }

    /// The target for a key. Without one, only the application whose window and focus the core just
    /// judged may become it. When the target quits in the middle of a sentence there is none, so
    /// the rest of the sentence goes nowhere instead of into what comes forward.
    public func adoptForKeyboard() -> AgentTarget? {
        lock.withLock {
            if let target = living() { return target }
            guard let pid = judgedFocusOf, pid == judgedWindowOf, isAlive(pid) else { return nil }
            judgedWindowOf = nil
            judgedFocusOf = nil
            target = AgentTarget(pid: pid)
            return target
        }
    }

    /// The core was told that this window lies under the point, or that nothing is known.
    public func note(_ window: (windowID: UInt32, pid: Int32)?, under point: Point) {
        lock.withLock {
            judgedPoints.removeAll { $0.point == point }
            guard let window else { return }
            judgedPoints.append((point, window.pid, window.windowID))
            // The two ends of a drag, and those of the action before.
            judgedPoints.removeFirst(max(0, judgedPoints.count - 4))
        }
    }

    /// Whether this is the window that the core judged for a press at the point.
    public func isJudged(_ window: HitWindow, under point: Point) -> Bool {
        lock.withLock {
            judgedPoints.contains { $0.point == point && $0.pid == window.pid && $0.windowID == window.windowID }
        }
    }
}
