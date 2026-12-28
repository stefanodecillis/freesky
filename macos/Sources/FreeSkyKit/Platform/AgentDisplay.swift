import CFreeSky
import CoreGraphics
import Foundation

/// A display that only the agent uses: it is in the window server, and on no desk. Everything on it is
/// drawn and never covered, as on any other display, and the user neither sees it nor gets there.
public final class AgentDisplay: @unchecked Sendable {
    public static let width: Double = 1440
    public static let height: Double = 900

    /// Whether this macOS offers such a display at all.
    public static var isAvailable: Bool { FSAgentDisplayIsAvailable() }

    private static let lock = NSLock()
    private nonisolated(unsafe) static var existing: DisplayId?

    /// The display of this kind that exists now. FreeSky's own windows must never go there.
    public static var currentID: DisplayId? { lock.withLock { existing } }

    public let id: DisplayId
    private let handle: UnsafeMutableRawPointer

    /// `nil` if macOS refuses. Nothing has changed then.
    public init?() {
        var id: UInt32 = 0
        guard let handle = FSAgentDisplayCreate(UInt32(Self.width), UInt32(Self.height), "FreeSky", &id) else {
            return nil
        }
        self.handle = handle
        self.id = id
        Self.lock.withLock { Self.existing = id }
    }

    deinit {
        Self.lock.withLock { if Self.existing == id { Self.existing = nil } }
        FSAgentDisplayRelease(handle)
    }
}

/// Where the agent's display goes among the real ones.
public enum AgentDisplayPlacement {
    /// Diagonal to the box around all real displays, so that it shares an edge with none of them and
    /// the user's pointer finds no way across. Of the four corners the first at which a real display
    /// ends too, because macOS keeps displays together.
    public static func origin(real: [Rect], width: Double = AgentDisplay.width, height: Double = AgentDisplay.height) -> Point {
        guard let first = real.first else { return Point(x: -width, y: -height) }
        let box = real.dropFirst().reduce(first, union)
        let (left, top, right, bottom) = (box.x, box.y, box.x + box.w, box.y + box.h)
        // The corner of the box, and where the display then begins.
        let corners = [
            (Point(x: left, y: top), Point(x: left - width, y: top - height)),
            (Point(x: right, y: top), Point(x: right, y: top - height)),
            (Point(x: left, y: bottom), Point(x: left - width, y: bottom)),
            (Point(x: right, y: bottom), Point(x: right, y: bottom)),
        ]
        let touching = corners.first { corner, _ in real.contains { hasCorner($0, at: corner) } }
        return (touching ?? corners[0]).1
    }

    /// Whether two displays lie side by side somewhere, where a pointer could cross.
    public static func sharesEdge(_ a: Rect, _ b: Rect) -> Bool {
        let overlapX = min(a.x + a.w, b.x + b.w) - max(a.x, b.x)
        let overlapY = min(a.y + a.h, b.y + b.h) - max(a.y, b.y)
        let besideX = a.x + a.w == b.x || b.x + b.w == a.x
        let besideY = a.y + a.h == b.y || b.y + b.h == a.y
        return (besideX && overlapY > 0) || (besideY && overlapX > 0)
    }

    private static func hasCorner(_ rect: Rect, at point: Point) -> Bool {
        [rect.x, rect.x + rect.w].contains(point.x) && [rect.y, rect.y + rect.h].contains(point.y)
    }

    private static func union(_ a: Rect, _ b: Rect) -> Rect {
        let (x, y) = (min(a.x, b.x), min(a.y, b.y))
        return Rect(x: x, y: y, w: max(a.x + a.w, b.x + b.w) - x, h: max(a.y + a.h, b.y + b.h) - y)
    }
}

/// Which desktop the agent is on, and where its own lies. Capture, input, Accessibility and the
/// application launcher all ask here, so that they always mean the same place.
public final class AgentDesktopState: @unchecked Sendable {
    public struct Own: Equatable, Sendable {
        public let displayID: DisplayId
        /// The whole display.
        public let bounds: Rect
        /// Below its menu bar, which shows what the user has in theirs. The agent sees and reaches only this.
        public let work: Rect

        public init(displayID: DisplayId, bounds: Rect, menuBar: Double) {
            self.displayID = displayID
            self.bounds = bounds
            let bar = min(max(0, menuBar), bounds.h)
            work = Rect(x: bounds.x, y: bounds.y + bar, w: bounds.w, h: bounds.h - bar)
        }

        /// A window belongs to the display its middle is on.
        public func holds(_ window: Rect) -> Bool {
            bounds.contains(window.center)
        }
    }

    private let lock = NSLock()
    private var side = Desktop.user
    private var display: Own?

    public init() {}

    public var current: Desktop {
        get { lock.withLock { side } }
        set { lock.withLock { side = newValue } }
    }

    /// The agent's desktop, if there is one, wherever the agent is.
    public var own: Own? {
        get { lock.withLock { display } }
        set { lock.withLock { display = newValue } }
    }

    public var isAway: Bool { lock.withLock { side == .own } }

    /// The agent's desktop while the agent is on it. `nil` on the user's.
    public var place: Own? { lock.withLock { side == .own ? display : nil } }

    /// The agent is there, and the desktop is not: whatever is asked can only be refused.
    public var isLost: Bool { lock.withLock { side == .own && display == nil } }
}
