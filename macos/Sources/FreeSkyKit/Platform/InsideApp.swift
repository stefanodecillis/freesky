import Foundation

/// The window of an application that the agent works in, behind whatever the user has in front.
public struct InsideWindow: Equatable, Sendable {
    public let pid: Int32
    public var windowID: UInt32
    public let appID: String
    public let appName: String

    public init(pid: Int32, windowID: UInt32, appID: String, appName: String) {
        self.pid = pid
        self.windowID = windowID
        self.appID = appID
        self.appName = appName
    }
}

/// Where the agent works: on the whole screen, or inside one application. Capture, input and
/// Accessibility all ask here, so that they always mean the same window.
public final class AgentPlace: @unchecked Sendable {
    /// The one display the core is told of while the agent is inside an application: its window.
    public static let displayID: DisplayId = 0x494E_5344

    private let lock = NSLock()
    private var window: InsideWindow?
    private var shown: (window: UInt32, bounds: Rect)?
    private var judged: (point: Point, window: UInt32)?

    public init() {}

    /// `nil` on the whole screen.
    public var inside: InsideWindow? {
        get { lock.withLock { window } }
        set {
            lock.withLock {
                // What was shown and judged of another window says nothing about this one.
                if newValue?.windowID != window?.windowID {
                    shown = nil
                    judged = nil
                }
                window = newValue
            }
        }
    }

    /// Where the window was when the core was last told of it. The points the core sends are counted
    /// from there, and the window may have been moved since. `nil` until the core has been told of
    /// the window the agent works in now.
    public var pictured: Rect? { lock.withLock { shown?.bounds } }

    /// The core is told where a window is. Nothing, if the agent works in another one by now.
    public func show(_ bounds: Rect, of window: UInt32) {
        lock.withLock {
            guard self.window?.windowID == window else { return }
            shown = (window, bounds)
        }
    }

    public var isInside: Bool { lock.withLock { window != nil } }

    /// A point of the last picture, counted from the corner of the window. `nil` on the whole screen,
    /// and while the core has no picture of the window the agent works in now.
    public func local(_ point: Point) -> Point? {
        lock.withLock { shown.map { Point(x: point.x - $0.bounds.x, y: point.y - $0.bounds.y) } }
    }

    /// The core has asked what is at a point, and was answered about this window of the application:
    /// the one the agent works in, or a sheet of it.
    public func judge(_ point: Point, as window: UInt32) {
        lock.withLock { judged = (point, window) }
    }

    /// The window the core was answered about at this point, `nil` if it has not asked there.
    public func judgement(at point: Point) -> UInt32? {
        lock.withLock { judged.flatMap { $0.point == point ? $0.window : nil } }
    }
}

/// A window of an application as it lists them itself.
public struct AppWindow: Equatable, Sendable {
    public let id: UInt32
    public let bounds: Rect
    public let isMinimised: Bool
    /// On the desktop the user has before them, not on another one.
    public let isOnScreen: Bool

    public init(id: UInt32, bounds: Rect, isMinimised: Bool = false, isOnScreen: Bool = true) {
        self.id = id
        self.bounds = bounds
        self.isMinimised = isMinimised
        self.isOnScreen = isOnScreen
    }

    var isUsable: Bool { !isMinimised && isOnScreen }
}

public struct FoundApp: Equatable, Sendable {
    public let name: String
    public let bundleID: String
    public let url: URL
    /// `nil` if it does not run.
    public let pid: Int32?

    public init(name: String, bundleID: String, url: URL, pid: Int32?) {
        self.name = name
        self.bundleID = bundleID
        self.url = url
        self.pid = pid
    }
}

public enum InsideMouse: Equatable, Sendable {
    case moved, down, up, dragged
}

/// Everything that working inside an application needs from macOS. The rules are in
/// `InsideController` and `InsideInputBackend`, and are tested with a stand-in for this.
public protocol InsideSystem: Sendable {
    func find(_ name: String) async throws -> FoundApp
    /// FreeSky itself, or a process in whose windows macOS asks for a password or a permission. The
    /// agent works in neither, on the whole screen or here.
    func isOffLimits(pid: Int32?, bundleID: String) -> Bool
    var frontmostPID: Int32? { get }
    func isRunning(_ pid: Int32) -> Bool
    /// Without bringing it forward, as far as the application lets that be.
    func launch(_ app: FoundApp) async throws -> Int32
    /// Hands the front place to an application that had it.
    func activate(_ pid: Int32)
    /// The user has just pressed a mouse button or holds Command: an application that comes forward
    /// now was asked for by them. Not their ordinary typing.
    var userHasJustChosen: Bool { get }
    /// Seconds since the user last touched mouse or keyboard.
    var userIdle: TimeInterval { get }

    /// The windows a person would call so, the one that has the application's keyboard first.
    func windows(of pid: Int32) -> [AppWindow]
    /// The window that takes the application's keys.
    func keyWindow(of pid: Int32) -> UInt32?
    /// Presses the menu item that has Command+N. False if there is none to press.
    func openNewWindow(in pid: Int32) -> Bool
    /// `nil` if the window is gone.
    func bounds(of window: UInt32) -> Rect?
    func title(of window: UInt32, pid: Int32) -> String
    /// The window of this application that a click at the point would reach: a sheet or a panel of
    /// its own may lie over the window the agent works in.
    func window(of pid: Int32, at point: Point) -> UInt32?

    /// Tells the application that it is active with this window, and waits until it has taken that.
    /// What is really in front does not change, and neither does the order of the windows.
    func prepare(pid: Int32, window: UInt32)
    /// Ends what `prepare` began.
    func letGo(pid: Int32, window: UInt32)
    func mouse(
        _ kind: InsideMouse, pid: Int32, window: UInt32, at point: Point, local: Point, clickState: Int, phase: Int
    ) -> Bool
    func scroll(dx: Double, dy: Double, pid: Int32, window: UInt32, at point: Point, local: Point) -> Bool
    func key(keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: UInt64, pid: Int32) -> Bool
    func text(_ text: String, pid: Int32) -> Bool
    /// What the application has at the point, by its Accessibility role.
    func role(at point: Point, pid: Int32) -> String?
    /// Gives a control the keyboard without pressing it.
    func focus(at point: Point, pid: Int32) -> Bool

    var now: TimeInterval { get }
    func pause(_ seconds: TimeInterval) async
    /// On the thread that asks, for the few milliseconds between two events.
    func wait(_ seconds: TimeInterval)
}

/// The applications the user has excluded from FreeSky, as the settings have them now. Until the
/// settings are known, every application counts as excluded.
public final class ExcludedApps: @unchecked Sendable {
    private let lock = NSLock()
    private var ids: Set<String>?

    public init() {}

    public func set(_ apps: [String]) {
        lock.withLock { ids = Set(apps.map { $0.lowercased() }) }
    }

    public func contains(_ bundleID: String) -> Bool {
        lock.withLock { ids.map { $0.contains(bundleID.lowercased()) } ?? true }
    }
}

/// What the host asks for.
public protocol InsideControlling: Sendable {
    func workInside(_ app: String) async throws -> WindowInfo
    func leave() async
}

/// Applications that come forward because the agent has opened them. The front place goes back to
/// whoever had it, in the moment macOS says so, so this cannot wait for anybody.
final class FrontKeeper: @unchecked Sendable {
    private let lock = NSLock()
    private var expected: [String: (until: TimeInterval, back: Int32?)] = [:]
    private var users: Int32?

    func expect(_ bundleID: String, until: TimeInterval, giveBackTo pid: Int32?) {
        lock.withLock { expected[bundleID] = (until, pid) }
    }

    func forget(_ bundleID: String) {
        lock.withLock { expected[bundleID] = nil }
    }

    /// `nil` if nobody has asked for this application: then it was the user.
    func claim(_ bundleID: String, now: TimeInterval) -> Int32?? {
        lock.withLock {
            guard let entry = expected[bundleID] else { return nil }
            guard now <= entry.until else {
                expected[bundleID] = nil
                return nil
            }
            return .some(entry.back)
        }
    }

    /// The application the user had in front last, other than the one the agent works in.
    var usersFront: Int32? {
        get { lock.withLock { users } }
        set { lock.withLock { users = newValue } }
    }
}

/// Goes inside one application and leaves it again. It is the user's own application with their own
/// windows: none of them is closed, moved, resized or raised, and the front place stays with whatever
/// the user has there.
public actor InsideController: InsideControlling {
    /// The core waits 15 s (`INSIDE_TIMEOUT` in `crates/freesky-ffi/src/host.rs`).
    static let launchWait: TimeInterval = 9
    static let newWindowWait: TimeInterval = 4
    /// An application that is started without coming forward often shows no window by itself.
    static let firstWindowWait: TimeInterval = 2
    /// An application that was launched may come forward a moment after its first window.
    static let frontWait: TimeInterval = 2
    static let poll: TimeInterval = 0.05
    static let watchPoll: TimeInterval = 0.25

    private let system: any InsideSystem
    private let place: AgentPlace
    private let targets: AgentTargetStore
    private let letGo: @Sendable (AgentTarget) -> Void
    private let onChange: @Sendable () -> Void
    private let isExcluded: @Sendable (String) -> Bool
    private let keeper = FrontKeeper()
    private let watches: Bool
    private var watch: Task<Void, Never>?
    /// Where the agent was working on the whole screen when it went inside.
    private var outside: AgentTarget?
    /// Counts every going in and every leaving. Whoever has waited looks at it afterwards.
    private var visit: UInt64 = 0
    private var lastBounds: Rect?

    /// `letGo` ends what the agent's keyboard began in an application on the whole screen. `onChange`
    /// is told when the window the agent works in is another one, or has moved: its picture has to
    /// follow. `isExcluded` says whether the user has excluded an application, by its identifier.
    /// Without `watches` nobody looks between two requests.
    public init(
        system: any InsideSystem,
        place: AgentPlace,
        targets: AgentTargetStore,
        letGo: @escaping @Sendable (AgentTarget) -> Void = { _ in },
        onChange: @escaping @Sendable () -> Void = {},
        isExcluded: @escaping @Sendable (String) -> Bool = { _ in false },
        watches: Bool = true
    ) {
        self.system = system
        self.place = place
        self.targets = targets
        self.letGo = letGo
        self.onChange = onChange
        self.isExcluded = isExcluded
        self.watches = watches
    }

    public func workInside(_ name: String) async throws -> WindowInfo {
        visit += 1
        let asked = visit
        let app = try await system.find(name)
        // Before anything is started or opened.
        guard !system.isOffLimits(pid: app.pid, bundleID: app.bundleID) else {
            throw PlatformError.failed(message: "\(app.name) is not for FreeSky to work in. Only the user may use it.")
        }
        guard !isExcluded(app.bundleID) else {
            throw PlatformError.failed(message: "The user has excluded \(app.name) from FreeSky.")
        }
        let usersFront = system.frontmostPID
        let elsewhere = "Use it on the whole screen."
        let pid: Int32
        var window: AppWindow?
        if let running = app.pid {
            pid = running
            window = usable(pid)
            if window == nil {
                // Minimised windows are the user's to bring back. A new one is the agent's own.
                keeper.expect(app.bundleID, until: system.now + Self.newWindowWait + Self.frontWait, giveBackTo: usersFront)
                if system.openNewWindow(in: pid) {
                    _ = await waited(Self.newWindowWait) { window = self.usable(pid); return window != nil }
                }
            }
        } else {
            keeper.expect(app.bundleID, until: system.now + Self.launchWait + Self.frontWait, giveBackTo: usersFront)
            let began = system.now
            pid = try await system.launch(app)
            var askedForOne = false
            _ = await waited(Self.launchWait) {
                window = self.usable(pid)
                if window == nil, !askedForOne, self.system.now - began >= Self.firstWindowWait {
                    // As a user would who finds it without one.
                    askedForOne = true
                    _ = self.system.openNewWindow(in: pid)
                }
                return window != nil
            }
        }
        // No longer than it needs: afterwards whoever brings it forward is the user.
        keeper.expect(app.bundleID, until: system.now + Self.frontWait, giveBackTo: usersFront)
        // The core may have given up and gone elsewhere meanwhile.
        guard visit == asked else {
            throw PlatformError.failed(message: "\(app.name) was no longer asked for when it was ready.")
        }
        guard let window else {
            throw PlatformError.failed(
                message: "\(app.name) has no window to work in on this desktop, and did not open a new one. \(elsewhere)"
            )
        }
        if place.inside == nil, let old = targets.clear() {
            outside = old
            letGo(old)
        }
        // What was started may be another process than what was found.
        guard !system.isOffLimits(pid: pid, bundleID: app.bundleID) else {
            throw PlatformError.failed(message: "\(app.name) is not for FreeSky to work in. Only the user may use it.")
        }
        place.inside = InsideWindow(pid: pid, windowID: window.id, appID: app.bundleID, appName: app.name)
        place.show(window.bounds, of: window.id)
        lastBounds = window.bounds
        targets.set(AgentTarget(pid: pid, windowID: window.id))
        if usersFront != pid { keeper.usersFront = usersFront }
        keepWatch()
        return WindowInfo(appId: app.bundleID, appName: app.name, title: system.title(of: window.id, pid: pid), bounds: window.bounds)
    }

    /// The window that has the application's keyboard, if a person could work in it, else any that they could.
    private func usable(_ pid: Int32) -> AppWindow? {
        let windows = system.windows(of: pid).filter(\.isUsable)
        let key = system.keyWindow(of: pid)
        return windows.first { $0.id == key } ?? windows.first
    }

    public func leave() {
        visit += 1
        watch?.cancel()
        watch = nil
        guard let inside = place.inside else { return }
        place.inside = nil
        lastBounds = nil
        if targets.clear() != nil { system.letGo(pid: inside.pid, window: inside.windowID) }
        if let old = outside, system.isRunning(old.pid) { targets.set(old) }
        outside = nil
    }

    /// macOS says that an application has come forward. Called from the main thread, and must not wait.
    public nonisolated func activated(pid: Int32, bundleID: String) {
        // What the user has asked for themselves stays in front.
        guard !system.userHasJustChosen else {
            keeper.forget(bundleID)
            if place.inside?.pid != pid { keeper.usersFront = pid }
            return
        }
        if let back = keeper.claim(bundleID, now: system.now) {
            // The agent has started it, or had it open a window. The front place belongs to whoever had it.
            if let back, back != pid, system.isRunning(back) { system.activate(back) }
            return
        }
        guard let inside = place.inside, inside.pid == pid else {
            keeper.usersFront = pid
            return
        }
        // The application the agent works in has come forward by itself, as some do for a shortcut.
        if let back = keeper.usersFront, back != pid, system.isRunning(back) { system.activate(back) }
    }

    // MARK: Following the window

    private func keepWatch() {
        guard watches else { return }
        watch?.cancel()
        watch = Task { [weak self] in
            while !Task.isCancelled, let self {
                await self.follow()
                await self.system.pause(Self.watchPoll)
            }
        }
    }

    /// The agent's own steps can give the application another key window: a new window, a dialog. Its
    /// picture and its clicks follow there. Not while the user has the application in front: then the
    /// other window is one they have chosen, and theirs.
    func follow() {
        guard var inside = place.inside else { return }
        var changed = false
        if system.frontmostPID != inside.pid {
            let windows = system.windows(of: inside.pid).filter(\.isUsable)
            let key = system.keyWindow(of: inside.pid)
            // The window that takes its keys now. An application in the background may name none: then,
            // if the window the agent worked in is gone, the one that has come in its place.
            let next = windows.first { $0.id == key } ?? (system.bounds(of: inside.windowID) == nil ? windows.first : nil)
            if let next, next.id != inside.windowID {
                inside.windowID = next.id
                place.inside = inside
                targets.set(AgentTarget(pid: inside.pid, windowID: next.id))
                changed = true
            }
        }
        let bounds = system.bounds(of: inside.windowID)
        if bounds != lastBounds {
            lastBounds = bounds
            changed = true
        }
        if changed { onChange() }
    }

    private func waited(_ limit: TimeInterval, for done: () -> Bool) async -> Bool {
        let end = system.now + limit
        while !done() {
            guard system.now < end else { return false }
            await system.pause(Self.poll)
        }
        return true
    }
}
