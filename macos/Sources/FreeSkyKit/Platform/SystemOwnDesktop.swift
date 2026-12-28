import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

/// The agent's own desktop on a real Mac. Compiled here; the rules it serves are tested with a
/// stand-in, and this is tried on a Mac with `FreeSkyDesktopProbe`.
public final class SystemOwnDesktop: OwnDesktopSystem, @unchecked Sendable {
    /// The menu bar is a window of its own on every display, on this level.
    private static let menuBarLayer = 24
    /// Smaller ones are no windows a person would call so.
    private static let smallestWindow: Double = 60

    private let launcher: SystemAppLauncher
    private let frontmost: FrontmostTracker
    private let launchArguments: [String: [String]]
    private let lock = NSLock()
    private var display: AgentDisplay?

    /// `launchArguments`, by bundle identifier, are for trying it out with a browser profile that is
    /// nobody's. FreeSky itself passes none.
    public init(launcher: SystemAppLauncher, frontmost: FrontmostTracker, launchArguments: [String: [String]] = [:]) {
        self.launcher = launcher
        self.frontmost = frontmost
        self.launchArguments = launchArguments
    }

    // MARK: The display

    public func createDisplay() -> DisplayId? {
        let created = AgentDisplay()
        lock.withLock { display = created }
        return created?.id
    }

    public func removeDisplay() {
        lock.withLock { display = nil }
    }

    private static func activeDisplays() -> [CGDirectDisplayID] {
        var count: UInt32 = 0
        CGGetActiveDisplayList(0, nil, &count)
        var ids = [CGDirectDisplayID](repeating: 0, count: Int(count))
        CGGetActiveDisplayList(count, &ids, &count)
        return Array(ids.prefix(Int(count)))
    }

    private static func rect(_ bounds: CGRect) -> Rect {
        Rect(x: bounds.minX, y: bounds.minY, w: bounds.width, h: bounds.height)
    }

    public func bounds(of display: DisplayId) -> Rect? {
        guard Self.activeDisplays().contains(display) else { return nil }
        let bounds = CGDisplayBounds(display)
        return bounds.width > 0 ? Self.rect(bounds) : nil
    }

    public func realDisplays(besides display: DisplayId) -> [Rect] {
        Self.activeDisplays().filter { $0 != display }.map { Self.rect(CGDisplayBounds($0)) }
    }

    public func place(_ display: DisplayId, at origin: Point) {
        var config: CGDisplayConfigRef?
        guard CGBeginDisplayConfiguration(&config) == .success else { return }
        CGConfigureDisplayOrigin(config, display, Int32(origin.x), Int32(origin.y))
        // For this login only: the user's display settings stay as they have made them.
        CGCompleteDisplayConfiguration(config, .forSession)
    }

    public func menuBarHeight(of display: DisplayId) -> Double {
        let whole = CGDisplayBounds(display)
        let bar = Self.listed(.optionOnScreenOnly).first { entry in
            entry.layer == Self.menuBarLayer && whole.contains(entry.bounds)
        }
        return bar.map { Double($0.bounds.height) } ?? 0
    }

    public var mainDisplay: Rect { Self.rect(CGDisplayBounds(CGMainDisplayID())) }

    // MARK: Applications

    public func find(_ name: String) async throws -> FoundApp {
        try await launcher.find(named: name)
    }

    public var frontmostPID: Int32? { frontmost.frontmostPID }

    public func isRunning(_ pid: Int32) -> Bool {
        NSRunningApplication(processIdentifier: pid).map { !$0.isTerminated } ?? false
    }

    public func launch(_ app: FoundApp) async throws -> Int32 {
        let config = NSWorkspace.OpenConfiguration()
        // Most applications come forward all the same. `OwnDesktopController` gives the place back.
        config.activates = false
        config.addsToRecentItems = false
        if let arguments = launchArguments[app.bundleID] {
            config.arguments = arguments
            config.createsNewApplicationInstance = true
        }
        do {
            return try await NSWorkspace.shared.openApplication(at: app.url, configuration: config).processIdentifier
        } catch {
            throw PlatformError.failed(message: "Could not open \"\(app.name)\": \(error.localizedDescription)")
        }
    }

    public func activate(_ pid: Int32) {
        NSRunningApplication(processIdentifier: pid)?.activate()
    }

    public func askToQuit(_ pid: Int32) {
        NSRunningApplication(processIdentifier: pid)?.terminate()
    }

    // MARK: Windows

    private struct Listed {
        let id: UInt32
        let pid: Int32
        let layer: Int
        let alpha: Double
        let bounds: CGRect
    }

    private static func listed(_ option: CGWindowListOption) -> [Listed] {
        let entries = CGWindowListCopyWindowInfo(option, kCGNullWindowID) as? [[String: Any]] ?? []
        return entries.compactMap { entry in
            guard let id = entry[kCGWindowNumber as String] as? UInt32,
                  let pid = entry[kCGWindowOwnerPID as String] as? Int32,
                  let frame = entry[kCGWindowBounds as String] as? NSDictionary,
                  let bounds = CGRect(dictionaryRepresentation: frame) else {
                return nil
            }
            return Listed(
                id: id, pid: pid, layer: entry[kCGWindowLayer as String] as? Int ?? 0,
                alpha: entry[kCGWindowAlpha as String] as? Double ?? 1, bounds: bounds
            )
        }
    }

    /// What a person would call the windows of an application.
    private static func ordinaryWindows() -> [DesktopWindow] {
        listed(.optionOnScreenOnly).filter { entry in
            entry.layer == 0 && entry.alpha > 0
                && Double(entry.bounds.width) >= smallestWindow && Double(entry.bounds.height) >= smallestWindow
        }.map { DesktopWindow(id: $0.id, pid: $0.pid, bounds: rect($0.bounds)) }
    }

    public func windows(of pid: Int32) -> [DesktopWindow] {
        Self.ordinaryWindows().filter { $0.pid == pid }
    }

    public func windows(on area: Rect) -> [DesktopWindow] {
        let own = ProcessInfo.processInfo.processIdentifier
        return Self.ordinaryWindows().filter { $0.pid != own && area.contains($0.bounds.center) }
    }

    private static func copy(_ element: AXUIElement, _ attribute: String) -> CFTypeRef? {
        var value: CFTypeRef?
        return AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success ? value : nil
    }

    private static func children(_ element: AXUIElement) -> [AXUIElement] {
        copy(element, kAXChildrenAttribute) as? [AXUIElement] ?? []
    }

    private static func element(of window: DesktopWindow) -> AXUIElement? {
        let app = AXUIElementCreateApplication(window.pid)
        AXUIElementSetMessagingTimeout(app, 1)
        return (copy(app, kAXWindowsAttribute) as? [AXUIElement])?.first { element in
            var id: UInt32 = 0
            return WindowServer.shared?.windowOfElement(element, &id) == 0 && id == window.id
        }
    }

    public func openNewWindow(in pid: Int32) -> Bool {
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 1)
        guard let value = Self.copy(app, kAXMenuBarAttribute), CFGetTypeID(value) == AXUIElementGetTypeID() else {
            return false
        }
        // Not the Apple menu, and no further than where "File" can be.
        let menus = Self.children(value as! AXUIElement).dropFirst().prefix(4).flatMap(Self.children)
        let items = menus.flatMap(Self.children)
        // "New" is sometimes a menu of its own.
        let all = items + items.flatMap(Self.children).flatMap(Self.children)
        let new = all.first { item in
            Self.copy(item, kAXMenuItemCmdCharAttribute) as? String == "N"
                // 0: Command alone.
                && Self.copy(item, kAXMenuItemCmdModifiersAttribute) as? Int == 0
                && Self.copy(item, kAXEnabledAttribute) as? Bool != false
        }
        guard let new else { return false }
        AXUIElementSetMessagingTimeout(new, 2)
        let result = AXUIElementPerformAction(new, kAXPressAction as CFString)
        // An application that is slow to open its window has still heard it.
        return result == .success || result == .cannotComplete
    }

    public func move(_ window: DesktopWindow, to origin: Point, within area: Rect) -> Bool {
        guard let element = Self.element(of: window) else { return false }
        var place = CGPoint(x: origin.x, y: origin.y)
        guard let position = AXValueCreate(.cgPoint, &place) else { return false }
        AXUIElementSetAttributeValue(element, kAXPositionAttribute as CFString, position)
        // A window that is larger than what is left of the display would hang over its edge.
        let room = (w: area.x + area.w - origin.x - 16, h: area.y + area.h - origin.y - 16)
        if window.bounds.w > room.w || window.bounds.h > room.h {
            var size = CGSize(width: min(window.bounds.w, room.w), height: min(window.bounds.h, room.h))
            if let value = AXValueCreate(.cgSize, &size) {
                AXUIElementSetAttributeValue(element, kAXSizeAttribute as CFString, value)
            }
        }
        // The window server hears of it a moment later.
        for _ in 0..<20 {
            if let now = windows(of: window.pid).first(where: { $0.id == window.id }), area.contains(now.bounds.center) {
                return true
            }
            usleep(20_000)
        }
        return false
    }

    /// On top of the display it lies on, without bringing its application forward. An application
    /// that has just started does not always follow the first time.
    public func raise(_ window: DesktopWindow) {
        for attempt in 0..<8 {
            if let element = Self.element(of: window) {
                AXUIElementPerformAction(element, kAXRaiseAction as CFString)
            }
            usleep(50_000)
            guard let now = windows(of: window.pid).first(where: { $0.id == window.id }) else { return }
            if MacAgentInputSystem.owner(at: now.bounds.center, ignoring: [])?.windowID == window.id { return }
            // What a first click does to a window: its application takes it for the key window, and
            // puts it in front of the others. The user's application stays where it is.
            if attempt == 3 {
                WindowServer.shared?.setActive(true, pid: window.pid, windowID: window.id)
                WindowServer.shared?.makeKey(pid: window.pid, windowID: window.id)
            }
        }
    }

    public func askToClose(_ window: DesktopWindow) {
        guard let element = Self.element(of: window), let button = Self.copy(element, kAXCloseButtonAttribute),
              CFGetTypeID(button) == AXUIElementGetTypeID() else {
            return
        }
        AXUIElementPerformAction(button as! AXUIElement, kAXPressAction as CFString)
    }

    // MARK: Menus

    public func menus(on area: Rect) -> [DesktopWindow] {
        Self.listed(.optionOnScreenOnly).filter { $0.layer == HitWindow.popUpMenuLayer }
            .map { DesktopWindow(id: $0.id, pid: $0.pid, bounds: Self.rect($0.bounds)) }
            .filter { area.contains($0.bounds.center) }
    }

    /// Cancelled through Accessibility, which does not wait for the menu to fade, else with Escape, to
    /// the application alone.
    public func closeMenu(_ menu: DesktopWindow) {
        if cancel(menu) { return }
        let source = CGEventSource(stateID: .privateState)
        for down in [true, false] {
            guard let event = CGEvent(keyboardEventSource: source, virtualKey: 53, keyDown: down) else { return }
            event.flags = []
            event.setIntegerValueField(.eventSourceUserData, value: InputController.injectedEventTag)
            event.postToPid(menu.pid)
        }
    }

    private func cancel(_ menu: DesktopWindow) -> Bool {
        let app = AXUIElementCreateApplication(menu.pid)
        AXUIElementSetMessagingTimeout(app, 0.2)
        var hit: AXUIElement?
        let middle = menu.bounds.center
        guard AXUIElementCopyElementAtPosition(app, Float(middle.x), Float(middle.y), &hit) == .success, var element = hit else {
            return false
        }
        // From the item under the point up to the menu it is in.
        for _ in 0..<6 {
            if Self.copy(element, kAXRoleAttribute) as? String == kAXMenuRole {
                return AXUIElementPerformAction(element, kAXCancelAction as CFString) == .success
            }
            guard let parent = Self.copy(element, kAXParentAttribute), CFGetTypeID(parent) == AXUIElementGetTypeID() else {
                return false
            }
            element = parent as! AXUIElement
        }
        return false
    }

    // MARK: Pointer and time

    public var pointer: Point {
        let place = CGEvent(source: nil)?.location ?? .zero
        return Point(x: place.x, y: place.y)
    }

    public func movePointer(to point: Point) {
        CGWarpMouseCursorPosition(CGPoint(x: point.x, y: point.y))
        // Without this the hand on the mouse would be deaf for a quarter of a second afterwards.
        CGAssociateMouseAndMouseCursorPosition(1)
    }

    public var userHasJustChosen: Bool {
        let presses: [CGEventType] = [.leftMouseDown, .rightMouseDown, .otherMouseDown]
        let pressed = presses.map { CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: $0) }.min() ?? .infinity
        return pressed < 0.6 || CGEventSource.flagsState(.hidSystemState).contains(.maskCommand)
    }

    public var now: TimeInterval { ProcessInfo.processInfo.systemUptime }

    public func pause(_ seconds: TimeInterval) async {
        try? await Task.sleep(nanoseconds: UInt64(max(0, seconds) * 1_000_000_000))
    }
}

/// Tells the agent's own desktop what happens around it: which application comes forward, and when
/// the displays change or the Mac wakes up.
@MainActor
public final class OwnDesktopObserver {
    private let controller: OwnDesktopController
    private let state: AgentDesktopState
    private var observers: [(NotificationCenter, NSObjectProtocol)] = []

    public init(controller: OwnDesktopController, state: AgentDesktopState) {
        self.controller = controller
        self.state = state
    }

    public func start() {
        guard observers.isEmpty else { return }
        let controller = self.controller
        let state = self.state
        let workspace = NSWorkspace.shared.notificationCenter
        observers.append((workspace, workspace.addObserver(
            forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: nil
        ) { note in
            // Without such a desktop nobody has to hear of it.
            guard state.own != nil,
                  let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication else {
                return
            }
            controller.activated(pid: app.processIdentifier, bundleID: app.bundleIdentifier ?? "")
        }))
        observers.append((workspace, workspace.addObserver(
            forName: NSWorkspace.didWakeNotification, object: nil, queue: nil
        ) { _ in if state.own != nil { Task { await controller.displaysChanged() } } }))
        let center = NotificationCenter.default
        observers.append((center, center.addObserver(
            forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: nil
        ) { _ in if state.own != nil { Task { await controller.displaysChanged() } } }))
    }

    public func stop() {
        observers.forEach { $0.0.removeObserver($0.1) }
        observers.removeAll()
    }
}
