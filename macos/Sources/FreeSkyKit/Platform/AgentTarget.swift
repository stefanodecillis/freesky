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
    /// How long an application that was looked at counts as the one the next key is meant for.
    public static let judgedLifetime: TimeInterval = 3.0

    private let lock = NSLock()
    private let isAlive: @Sendable (Int32) -> Bool
    private let clock: @Sendable () -> TimeInterval
    private var target: AgentTarget?
    private var judged: (pid: Int32, at: TimeInterval)?

    public init(
        isAlive: @escaping @Sendable (Int32) -> Bool = { kill($0, 0) == 0 || errno == EPERM },
        clock: @escaping @Sendable () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }
    ) {
        self.isAlive = isAlive
        self.clock = clock
    }

    public var current: AgentTarget? {
        lock.withLock {
            guard let target else { return nil }
            guard isAlive(target.pid) else {
                self.target = nil
                return nil
            }
            return target
        }
    }

    public func set(_ new: AgentTarget) {
        lock.withLock {
            target = new
            judged = nil
        }
    }

    /// Forgets the target and returns what it was.
    @discardableResult
    public func clear() -> AgentTarget? {
        lock.withLock {
            defer { target = nil; judged = nil }
            return target
        }
    }

    /// Without a target the frontmost application is described and judged. The key that follows
    /// goes there, even if the owner switches to another application in between.
    public func noteJudged(pid: Int32) {
        lock.withLock {
            if target == nil {
                judged = (pid, clock())
            }
        }
    }

    /// The target for a key: the current one, else the application judged a moment ago, else the
    /// frontmost one, which then becomes the target.
    public func adoptForKeyboard(frontmost: @autoclosure () -> Int32?) -> AgentTarget? {
        if let current { return current }
        let recent: Int32? = lock.withLock {
            guard let judged, clock() - judged.at <= Self.judgedLifetime, isAlive(judged.pid) else { return nil }
            return judged.pid
        }
        guard let pid = recent ?? frontmost() else { return nil }
        let adopted = AgentTarget(pid: pid)
        set(adopted)
        return adopted
    }
}
