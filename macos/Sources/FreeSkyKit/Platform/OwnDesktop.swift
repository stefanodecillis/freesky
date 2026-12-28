import Foundation

/// An ordinary window of some application, as the window server lists it.
public struct DesktopWindow: Equatable, Hashable, Sendable {
    public let id: UInt32
    public let pid: Int32
    public let bounds: Rect

    public init(id: UInt32, pid: Int32, bounds: Rect) {
        self.id = id
        self.pid = pid
        self.bounds = bounds
    }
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

/// Everything the agent's own desktop needs from macOS. The rules are in `OwnDesktopController`, and
/// are tested with a stand-in for this.
public protocol OwnDesktopSystem: Sendable {
    /// `nil` if macOS refuses.
    func createDisplay() -> DisplayId?
    func removeDisplay()
    /// `nil` as long as, or as soon as, macOS does not count it among the displays.
    func bounds(of display: DisplayId) -> Rect?
    func realDisplays(besides display: DisplayId) -> [Rect]
    /// For this login only, never written to the settings.
    func place(_ display: DisplayId, at origin: Point)
    /// 0 while it has none (yet).
    func menuBarHeight(of display: DisplayId) -> Double
    /// The user's main display.
    var mainDisplay: Rect { get }

    func find(_ name: String) async throws -> FoundApp
    var frontmostPID: Int32? { get }
    func isRunning(_ pid: Int32) -> Bool
    /// Without bringing it forward, as far as the application lets that be.
    func launch(_ app: FoundApp) async throws -> Int32
    func activate(_ pid: Int32)
    func askToQuit(_ pid: Int32)

    func windows(of pid: Int32) -> [DesktopWindow]
    /// The ordinary windows of all applications whose middle lies in this area.
    func windows(on area: Rect) -> [DesktopWindow]
    /// Presses the menu item that has Command+N. False if there is none to press.
    func openNewWindow(in pid: Int32) -> Bool
    /// Position first, then the size if it does not fit. False if the window is not there afterwards.
    func move(_ window: DesktopWindow, to origin: Point, within area: Rect) -> Bool
    func raise(_ window: DesktopWindow)
    func askToClose(_ window: DesktopWindow)

    var pointer: Point { get }
    func movePointer(to point: Point)
    /// Menus that are open in this area, of whatever application.
    func menus(on area: Rect) -> [DesktopWindow]
    /// As Escape does it.
    func closeMenu(_ menu: DesktopWindow)

    /// The user has just pressed a mouse button or holds Command: an application that comes forward
    /// now was asked for by them, in the Dock, with Command+Tab or by opening a file. Not their
    /// ordinary typing, which goes on while the agent opens something.
    var userHasJustChosen: Bool { get }

    var now: TimeInterval { get }
    func pause(_ seconds: TimeInterval) async
}

/// What the host asks of the agent's own desktop.
public protocol OwnDesktopControlling: Sendable {
    func switchDesktop(to desktop: Desktop) async throws
    func close() async
    func openApp(named name: String) async throws
}

/// Where the user's pointer goes if it has found its way onto the agent's display.
public enum PointerGuard {
    /// `nil` while the pointer is where it belongs. Else the nearest place on a real display.
    public static func home(for pointer: Point, own: Rect, real: [Rect]) -> Point? {
        guard own.contains(pointer) else { return nil }
        let places = real.map { display in
            // The far edges of a display are no longer on it.
            Point(
                x: min(max(pointer.x, display.x + 1), display.x + display.w - 2),
                y: min(max(pointer.y, display.y + 1), display.y + display.h - 2)
            )
        }
        return places.min { $0.distance(to: pointer) < $1.distance(to: pointer) }
    }
}

/// Applications that come forward because the agent has opened them. The front place goes back to
/// whoever had it, in the moment macOS says so, so this cannot wait for anybody.
final class FrontKeeper: @unchecked Sendable {
    private let lock = NSLock()
    private var expected: [String: (until: TimeInterval, back: Int32?)] = [:]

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
}

/// The agent's own desktop: a display that the user does not see, with the applications the agent has
/// opened on it. The user's desktop is never changed for it: no window of theirs is moved, the front
/// place stays with their application, and what was opened for the agent is closed again in the end.
public actor OwnDesktopController: OwnDesktopControlling {
    /// How long a display may take to appear. It took half a second in every measurement.
    static let displayWait: TimeInterval = 3
    static let menuBarWait: TimeInterval = 1.5
    /// So long a display may be missing from the list before it counts as gone.
    static let goneWait: TimeInterval = 1
    /// No menu bar of macOS is higher, for a display that has not shown its own in time.
    static let assumedMenuBar: Double = 40
    /// The core waits 14 s for an application (`OPEN_THERE_TIMEOUT` in `crates/freesky-ffi/src/host.rs`).
    static let launchWait: TimeInterval = 10
    static let newWindowWait: TimeInterval = 5
    /// Further windows of an application that has just started, such as a second one it restores.
    static let moreWindowsWait: TimeInterval = 0.6
    /// An application that was launched may come forward a moment after its first window.
    static let frontWait: TimeInterval = 2
    /// The core waits 10 s for the end (`SWITCH_TIMEOUT`).
    static let closeWait: TimeInterval = 3
    static let poll: TimeInterval = 0.05
    static let pointerPoll: TimeInterval = 0.03
    /// No menu stays open on the agent's desktop for longer. A model that has opened one and thinks
    /// about it finds it closed, and opens and chooses in one go the next time.
    static let menuLimit: TimeInterval = 5
    /// An application that is started without coming forward often shows no window by itself.
    static let firstWindowWait: TimeInterval = 2

    private let system: any OwnDesktopSystem
    private let state: AgentDesktopState
    private let targets: AgentTargetStore
    private let letGo: @Sendable (AgentTarget) -> Void
    private let keeper = FrontKeeper()

    /// Applications that FreeSky has started for the agent. They are asked to quit in the end.
    private var launched: Set<Int32> = []
    /// Windows that it had running applications open. They are asked to close in the end.
    private var opened: [DesktopWindow] = []
    /// Where the agent was working on each desktop when it left.
    private var left: [Desktop: AgentTarget] = [:]
    private var watch: Task<Void, Never>?
    private let watches: Bool
    /// Since when a menu has been open on the agent's desktop.
    private var menuSince: TimeInterval?
    /// Counts every change of sides and every end. Whoever has waited looks at it afterwards: the core
    /// does not wait for an application once the user has stopped the task, and goes elsewhere meanwhile.
    private var visit: UInt64 = 0

    /// `letGo` ends what the agent's keyboard began in an application, see `AgentInputSystem.letGo`.
    /// Without `watches` nobody looks after the pointer and the windows between two requests.
    public init(
        system: any OwnDesktopSystem,
        state: AgentDesktopState,
        targets: AgentTargetStore,
        letGo: @escaping @Sendable (AgentTarget) -> Void = { _ in },
        watches: Bool = true
    ) {
        self.watches = watches
        self.system = system
        self.state = state
        self.targets = targets
        self.letGo = letGo
    }

    // MARK: Going there and back

    public func switchDesktop(to desktop: Desktop) async throws {
        if desktop == .own {
            // Also if the agent is thought to be there already: its display may have gone.
            try await ensureDisplay()
        }
        guard state.current != desktop else { return }
        visit += 1
        if let old = targets.clear() {
            left[state.current] = old
            letGo(old)
        }
        state.current = desktop
        if let target = left.removeValue(forKey: desktop), system.isRunning(target.pid) {
            targets.set(target)
        }
    }

    private func ensureDisplay() async throws {
        if let own = state.own, system.bounds(of: own.displayID) != nil { return }
        askToEnd()
        forgetDisplay()
        let failure = PlatformError.failed(
            message: "macOS did not make a display for your own desktop. Do the task on the user's desktop."
        )
        let asked = visit
        guard let id = system.createDisplay() else { throw failure }
        let appeared = await waited(Self.displayWait, for: { self.system.bounds(of: id) != nil })
        // The core gives up after 10 s and closes what it has asked for. Then nothing must be left of it.
        guard visit == asked else {
            system.removeDisplay()
            throw failure
        }
        guard appeared else {
            system.removeDisplay()
            throw failure
        }
        system.place(id, at: AgentDisplayPlacement.origin(real: system.realDisplays(besides: id)))
        // Its menu bar comes a moment after the display, and without it the user's menu bar items
        // would be in the agent's picture.
        _ = await waited(Self.menuBarWait) { self.system.menuBarHeight(of: id) > 0 }
        guard visit == asked else {
            system.removeDisplay()
            throw failure
        }
        guard let bounds = system.bounds(of: id) else {
            system.removeDisplay()
            throw failure
        }
        let menuBar = system.menuBarHeight(of: id)
        // Better too much left out at the top than the user's menu bar items in the picture.
        state.own = AgentDesktopState.Own(
            displayID: id, bounds: bounds, menuBar: menuBar > 0 ? menuBar : Self.assumedMenuBar
        )
        Log.session.notice("its own display \(id) is at \(Int(bounds.x)),\(Int(bounds.y))")
        keepWatch()
    }

    /// The displays were rearranged, or the Mac has woken up. The agent's display goes back to its
    /// corner, and if macOS has taken it away, the agent learns that with its next question.
    public func displaysChanged() async {
        guard let own = state.own else { return }
        // While the displays are being rearranged macOS may leave one out for a moment.
        let isThere = await waited(Self.goneWait) { self.system.bounds(of: own.displayID) != nil }
        // It may have been closed meanwhile.
        guard state.own?.displayID == own.displayID else { return }
        guard isThere else {
            // macOS has put its windows before the user. What was opened for the agent must not stay
            // there as if they had opened it: it is asked to go, as at the end.
            Log.session.notice("its own display is gone")
            askToEnd()
            return forgetDisplay()
        }
        let wanted = AgentDisplayPlacement.origin(real: system.realDisplays(besides: own.displayID))
        if system.bounds(of: own.displayID).map({ Point(x: $0.x, y: $0.y) }) != wanted {
            system.place(own.displayID, at: wanted)
        }
        guard let bounds = system.bounds(of: own.displayID) else {
            askToEnd()
            return forgetDisplay()
        }
        let menuBar = system.menuBarHeight(of: own.displayID)
        // Its menu bar may be on its way again. Better the old height than none.
        let now = AgentDesktopState.Own(
            displayID: own.displayID, bounds: bounds, menuBar: menuBar > 0 ? menuBar : own.work.y - own.bounds.y
        )
        if now != own { state.own = now }
    }

    private func forgetDisplay() {
        guard state.own != nil else { return }
        state.own = nil
        watch?.cancel()
        watch = nil
        // What is still open is before the user now, and theirs. A later desktop begins with nothing.
        launched = []
        opened = []
        left[.own] = nil
        if state.isAway, let target = targets.clear() { letGo(target) }
        system.removeDisplay()
    }

    // MARK: Applications

    public func openApp(named name: String) async throws {
        guard let own = state.place, system.bounds(of: own.displayID) != nil else {
            throw PlatformError.sessionLost(reason: "your own desktop is no longer there")
        }
        let asked = visit
        let app = try await system.find(name)
        try stillThere(asked)
        guard let pid = app.pid else {
            return try await launch(app, on: own, asked: asked)
        }
        if let there = system.windows(of: pid).first(where: { own.holds($0.bounds) }) {
            system.raise(there)
            targets.set(AgentTarget(pid: pid, windowID: there.id))
            return
        }
        let elsewhere = "Use it on the user's desktop with switch_desktop, or use another application."
        guard system.frontmostPID != pid else {
            throw PlatformError.failed(
                message: "\(app.name) is in front on the user's desktop, where they are using it, and cannot be "
                    + "on yours at the same time. \(elsewhere)"
            )
        }
        // Only a window that was not there before is the agent's. Every other one is the user's.
        let before = Set(system.windows(of: pid).map(\.id))
        keeper.expect(app.bundleID, until: system.now + Self.newWindowWait, giveBackTo: system.frontmostPID)
        defer { keeper.forget(app.bundleID) }
        var new: DesktopWindow?
        if system.openNewWindow(in: pid) {
            _ = await waited(Self.newWindowWait) {
                new = self.system.windows(of: pid).first { !before.contains($0.id) }
                return new != nil
            }
        }
        guard let new else {
            try stillThere(asked)
            throw PlatformError.failed(
                message: "\(app.name) is running on the user's desktop and opened no new window for you. \(elsewhere)"
            )
        }
        // The window was opened for the agent, wherever the agent is by now. It goes to its desktop and
        // is closed with it, or at once if that desktop has ended. It is never left before the user.
        guard state.own?.displayID == own.displayID, let moved = place(new, on: own) else {
            system.askToClose(new)
            try stillThere(asked)
            throw PlatformError.failed(
                message: "\(app.name) is running on the user's desktop and opened no new window for you. \(elsewhere)"
            )
        }
        opened.append(moved)
        try stillThere(asked)
        targets.set(AgentTarget(pid: pid, windowID: moved.id))
    }

    /// The agent may have left while this waited, or come back on another visit. What it asked for
    /// then is no longer what it works in.
    private func stillThere(_ asked: UInt64) throws {
        guard visit == asked, state.isAway else {
            throw PlatformError.failed(message: "You are no longer on your own desktop, so nothing was opened to work in.")
        }
    }

    private func launch(_ app: FoundApp, on own: AgentDesktopState.Own, asked: UInt64) async throws {
        let userFront = system.frontmostPID
        keeper.expect(app.bundleID, until: system.now + Self.launchWait + Self.frontWait, giveBackTo: userFront)
        // No longer than it needs: afterwards whoever brings it forward is the user.
        defer { keeper.expect(app.bundleID, until: system.now + Self.frontWait, giveBackTo: userFront) }
        let began = system.now
        let pid = try await system.launch(app)
        // Its desktop has ended while it was starting: nobody would ever ask it to quit again.
        guard state.own?.displayID == own.displayID else {
            system.askToQuit(pid)
            return try stillThere(asked)
        }
        launched.insert(pid)
        var first: DesktopWindow?
        var quietSince: TimeInterval?
        var askedForOne = false
        // Everything it shows in its first moments was opened for the agent, also what it restores.
        _ = await waited(Self.launchWait) {
            // The agent has gone. What the application still opens is gathered, and it quits in the end.
            guard self.visit == asked, self.state.own?.displayID == own.displayID else { return true }
            let all = self.system.windows(of: pid)
            let waiting = all.filter { !own.holds($0.bounds) }
            if all.isEmpty, !askedForOne, self.system.now - began >= Self.firstWindowWait {
                // As a user would who finds it without one.
                askedForOne = true
                _ = self.system.openNewWindow(in: pid)
            }
            for window in waiting {
                if let moved = self.place(window, on: own), first == nil { first = moved }
            }
            // macOS remembers where an application had its window, and may open it there by itself.
            if first == nil, let there = all.first(where: { own.holds($0.bounds) }) {
                first = there
                self.system.raise(there)
            }
            guard first != nil else { return false }
            if !waiting.isEmpty { quietSince = nil }
            let since = quietSince ?? self.system.now
            quietSince = since
            return self.system.now - since >= Self.moreWindowsWait
        }
        try stillThere(asked)
        guard let first else {
            let seconds = Int((system.now - began).rounded())
            throw PlatformError.failed(
                message: "\(app.name) has opened no window on your desktop within \(seconds) seconds. Use it on the "
                    + "user's desktop with switch_desktop, or use another application."
            )
        }
        targets.set(AgentTarget(pid: pid, windowID: first.id))
    }

    /// A window that was opened for the agent goes to its display, and on top there: what it does
    /// next is meant for this one, and a click goes to whatever lies on top.
    private func place(_ window: DesktopWindow, on own: AgentDesktopState.Own) -> DesktopWindow? {
        guard let moved = move(window, on: own) else { return nil }
        system.raise(moved)
        return moved
    }

    /// Puts a window on the agent's display, a little further down and right for each one that is there.
    private func move(_ window: DesktopWindow, on own: AgentDesktopState.Own) -> DesktopWindow? {
        let step = Double(system.windows(on: own.bounds).count % 8) * 28
        let origin = Point(x: own.work.x + 40 + step, y: own.work.y + 24 + step)
        guard system.move(window, to: origin, within: own.work) else { return nil }
        return system.windows(of: window.pid).first { $0.id == window.id } ?? window
    }

    /// macOS says that an application has come forward. Called from the main thread, and must not wait.
    public nonisolated func activated(pid: Int32, bundleID: String) {
        // What the user has asked for themselves stays in front, also while the agent is opening it.
        if !system.userHasJustChosen, let back = keeper.claim(bundleID, now: system.now) {
            // The agent has opened it. The front place belongs to whoever had it.
            if let back, back != pid, system.isRunning(back) { system.activate(back) }
            return
        }
        keeper.forget(bundleID)
        Task { await broughtForward(pid) }
    }

    /// The user has asked for an application whose windows are all with the agent, by the Dock or with
    /// Command+Tab. They would see nothing come, so its windows go to them and are theirs from now on.
    func broughtForward(_ pid: Int32) {
        guard let own = state.own else { return }
        let windows = system.windows(of: pid)
        guard !windows.isEmpty, windows.allSatisfy({ own.holds($0.bounds) }) else { return }
        Log.session.notice("the user has brought forward an application from its own desktop")
        bringToUser(windows)
        launched.remove(pid)
        opened.removeAll { $0.pid == pid }
        left[.own] = left[.own].flatMap { $0.pid == pid ? nil : $0 }
        if state.isAway, let target = targets.current, target.pid == pid {
            targets.clear()
            letGo(target)
        }
    }

    private func bringToUser(_ windows: [DesktopWindow]) {
        let main = system.mainDisplay
        for (index, window) in windows.enumerated() {
            let step = Double(index % 8) * 28
            _ = system.move(window, to: Point(x: main.x + 80 + step, y: main.y + 80 + step), within: main)
        }
    }

    // MARK: The end

    public func close() async {
        visit += 1
        let wasAway = state.isAway
        if wasAway, let target = targets.clear() { letGo(target) }
        left[.own] = nil
        state.current = .user
        if wasAway, let target = left.removeValue(forKey: .user), system.isRunning(target.pid) {
            targets.set(target)
        }
        guard let own = state.own else { return }
        let (asked, apps) = (opened, launched)
        askToEnd()
        _ = await waited(Self.closeWait) {
            let windowsLeft = asked.contains { window in
                self.system.windows(of: window.pid).contains { $0.id == window.id }
            }
            return !windowsLeft && !apps.contains(where: self.system.isRunning)
        }
        if system.bounds(of: own.displayID) != nil {
            bringToUser(system.windows(on: own.bounds))
        }
        forgetDisplay()
    }

    /// What was started for the agent is asked to quit, and what was opened for it to close. Asked,
    /// never forced: what has something unsaved answers with a question, and that goes to the user.
    private func askToEnd() {
        for window in opened where system.windows(of: window.pid).contains(where: { $0.id == window.id }) {
            system.askToClose(window)
        }
        for pid in launched where system.isRunning(pid) {
            system.askToQuit(pid)
        }
        opened = []
        launched = []
    }

    // MARK: Keeping the two apart

    /// As long as the display is there.
    private func keepWatch() {
        guard watches else { return }
        watch?.cancel()
        watch = Task { [weak self] in
            var round = 0
            while !Task.isCancelled, let self {
                await self.keepPointerOut()
                // Windows are slower than a pointer, and asking for them costs more.
                if round % 3 == 0 {
                    await self.gatherWindows()
                    await self.watchMenus()
                }
                round += 1
                await self.system.pause(Self.pointerPoll)
            }
        }
    }

    // MARK: Menus

    /// The user has pressed a key or a mouse button. Called from the thread that hears of it, and must
    /// not wait. While a menu is open macOS gives it the keyboard, whoever has opened it and wherever it
    /// is, so a menu of the agent's swallows what the user types. It is closed at once, and costs them
    /// that one key.
    public nonisolated func userActed() {
        guard state.isAway else { return }
        Task { await closeMenus() }
    }

    /// Only on its own desktop: on the user's, the menus are the user's business.
    func closeMenus() {
        menuSince = nil
        guard let own = state.place else { return }
        for menu in system.menus(on: own.bounds) {
            system.closeMenu(menu)
        }
    }

    /// Also if nobody types: the user's next key would be lost to it.
    func watchMenus() {
        guard let own = state.place, !system.menus(on: own.bounds).isEmpty else {
            menuSince = nil
            return
        }
        guard let since = menuSince else {
            menuSince = system.now
            return
        }
        if system.now - since >= Self.menuLimit {
            Log.session.notice("a menu was open on its own desktop for too long, and is closed")
            closeMenus()
        }
    }

    /// An application opens its next window where macOS thinks best, and for one that was never in
    /// front that is the user's main display. What an application shows that was started for the
    /// agent belongs on the agent's desktop, so it is taken there.
    func gatherWindows() {
        guard let own = state.own, !launched.isEmpty else { return }
        launched = launched.filter(system.isRunning)
        // Not what the user has in front: they may just have put a window of it where they want it.
        for pid in launched where pid != system.frontmostPID {
            for window in system.windows(of: pid) where !own.holds(window.bounds) {
                _ = move(window, on: own)
            }
        }
    }

    /// Nothing leads onto the agent's display, but macOS may still let the pointer through at the
    /// corner. A pointer that got there would be lost to the user: they do not see it.
    func keepPointerOut() {
        guard let own = state.own else { return }
        let real = system.realDisplays(besides: own.displayID)
        if let home = PointerGuard.home(for: system.pointer, own: own.bounds, real: real) {
            system.movePointer(to: home)
        }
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
