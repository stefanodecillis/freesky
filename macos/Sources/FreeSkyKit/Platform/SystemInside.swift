import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

/// Posts an event to one process through the window server, as a real one arrives there. Looked up at
/// run time: without it the agent cannot work inside an application, and the setting is disabled.
struct InsideEvents: @unchecked Sendable {
    typealias Post = @convention(c) (pid_t, CGEvent) -> Void
    let post: Post

    static let shared: InsideEvents? = {
        guard WindowServer.shared != nil,
              let symbol = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "SLEventPostToPid") else {
            return nil
        }
        return InsideEvents(post: unsafeBitCast(symbol, to: Post.self))
    }()
}

/// Working inside an application on a real Mac. Compiled here; the rules it serves are tested with a
/// stand-in, and this is tried on a Mac with `FreeSkyDesktopProbe`.
///
/// A click is addressed to a window by its number, so it arrives whatever lies over that window, and
/// the window stays where it is in the order: the application is only told that it is active, never
/// that somebody pressed on a window of it that is not its key window. A press and release far outside
/// before each click make a browser's page take the click that follows.
public final class SystemInside: InsideSystem, @unchecked Sendable {
    private static let smallestWindow: Double = 60

    private let launcher: SystemAppLauncher
    private let frontmost: FrontmostTracker
    private let launchArguments: [String: [String]]
    private let server: WindowServer
    private let events: InsideEvents
    private let source = CGEventSource(stateID: .hidSystemState)
    private let lock = NSLock()
    private var gesture: Int64 = 0

    /// `launchArguments`, by bundle identifier, are for trying it out with a browser profile that is
    /// nobody's. FreeSky itself passes none.
    public init?(launcher: SystemAppLauncher, frontmost: FrontmostTracker, launchArguments: [String: [String]] = [:]) {
        guard let server = WindowServer.shared, let events = InsideEvents.shared else { return nil }
        self.server = server
        self.events = events
        self.launcher = launcher
        self.frontmost = frontmost
        self.launchArguments = launchArguments
    }

    // MARK: Applications

    public func find(_ name: String) async throws -> FoundApp {
        try await launcher.find(named: name)
    }

    public func isOffLimits(pid: Int32?, bundleID: String) -> Bool {
        if let own = Bundle.main.bundleIdentifier, own.caseInsensitiveCompare(bundleID) == .orderedSame { return true }
        guard let pid else { return false }
        return pid == ProcessInfo.processInfo.processIdentifier || MacAgentInputSystem.isSystemPrompt(pid: pid)
    }

    public var frontmostPID: Int32? { frontmost.frontmostPID }

    public func isRunning(_ pid: Int32) -> Bool {
        NSRunningApplication(processIdentifier: pid).map { !$0.isTerminated } ?? false
    }

    public func launch(_ app: FoundApp) async throws -> Int32 {
        let config = NSWorkspace.OpenConfiguration()
        // Most applications come forward all the same. `InsideController` gives the place back.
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

    public var userHasJustChosen: Bool {
        let presses: [CGEventType] = [.leftMouseDown, .rightMouseDown, .otherMouseDown]
        let pressed = presses.map { CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: $0) }.min() ?? .infinity
        return pressed < 0.6 || CGEventSource.flagsState(.hidSystemState).contains(.maskCommand)
    }

    public var userIdle: TimeInterval {
        let kinds: [CGEventType] = [
            .keyDown, .flagsChanged, .mouseMoved, .leftMouseDown, .rightMouseDown, .otherMouseDown,
            .leftMouseDragged, .scrollWheel,
        ]
        return kinds.map { CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: $0) }.min() ?? .infinity
    }

    // MARK: Windows

    private static func copy(_ element: AXUIElement, _ attribute: String) -> CFTypeRef? {
        var value: CFTypeRef?
        return AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success ? value : nil
    }

    private static func element(_ element: AXUIElement, _ attribute: String) -> AXUIElement? {
        guard let value = copy(element, attribute), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
        return (value as! AXUIElement)
    }

    private static func children(_ element: AXUIElement) -> [AXUIElement] {
        copy(element, kAXChildrenAttribute) as? [AXUIElement] ?? []
    }

    private func id(of window: AXUIElement) -> UInt32? {
        var id: UInt32 = 0
        return server.windowOfElement(window, &id) == 0 && id != 0 ? id : nil
    }

    private static func application(_ pid: Int32, timeout: Float = 0.5) -> AXUIElement {
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, timeout)
        return app
    }

    private static func listed(_ option: CGWindowListOption, _ id: UInt32 = kCGNullWindowID) -> [[String: Any]] {
        CGWindowListCopyWindowInfo(option, id) as? [[String: Any]] ?? []
    }

    private static func rect(_ entry: [String: Any]) -> Rect? {
        guard let frame = entry[kCGWindowBounds as String] as? NSDictionary, let bounds = CGRect(dictionaryRepresentation: frame) else {
            return nil
        }
        return Rect(x: bounds.minX, y: bounds.minY, w: bounds.width, h: bounds.height)
    }

    public func windows(of pid: Int32) -> [AppWindow] {
        let app = Self.application(pid)
        let onScreen = Set(Self.listed(.optionOnScreenOnly).compactMap { $0[kCGWindowNumber as String] as? UInt32 })
        let key = keyWindow(of: pid)
        let all = (Self.copy(app, kAXWindowsAttribute) as? [AXUIElement] ?? []).compactMap { window -> AppWindow? in
            guard let id = id(of: window), let bounds = bounds(of: id),
                  bounds.w >= Self.smallestWindow, bounds.h >= Self.smallestWindow else {
                return nil
            }
            let minimised = Self.copy(window, kAXMinimizedAttribute) as? Bool ?? false
            return AppWindow(id: id, bounds: bounds, isMinimised: minimised, isOnScreen: onScreen.contains(id))
        }
        return all.filter { $0.id == key } + all.filter { $0.id != key }
    }

    public func keyWindow(of pid: Int32) -> UInt32? {
        let app = Self.application(pid, timeout: 0.1)
        guard var window = Self.element(app, kAXFocusedWindowAttribute) ?? Self.element(app, kAXMainWindowAttribute) else {
            return nil
        }
        // A sheet has the keys of the window it hangs from, and is part of that window: where to save,
        // whether to replace. The window is the one that is asked about.
        for _ in 0..<3 {
            guard Self.sheetRoles.contains(Self.copy(window, kAXRoleAttribute) as? String ?? ""),
                  let parent = Self.element(window, kAXParentAttribute),
                  Self.copy(parent, kAXRoleAttribute) as? String != kAXApplicationRole as String else {
                break
            }
            window = parent
        }
        return id(of: window)
    }

    private static let sheetRoles: Set<String> = ["AXSheet", "AXDrawer"]

    public func openNewWindow(in pid: Int32) -> Bool {
        let app = Self.application(pid, timeout: 1)
        guard let bar = Self.element(app, kAXMenuBarAttribute) else { return false }
        // Not the Apple menu, and no further than where "File" can be.
        let menus = Self.children(bar).dropFirst().prefix(4).flatMap(Self.children)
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

    public func bounds(of window: UInt32) -> Rect? {
        Self.listed(.optionIncludingWindow, window).first.flatMap(Self.rect)
    }

    public func title(of window: UInt32, pid: Int32) -> String {
        let app = Self.application(pid, timeout: 0.1)
        let element = (Self.copy(app, kAXWindowsAttribute) as? [AXUIElement])?.first { id(of: $0) == window }
        return element.flatMap { Self.copy($0, kAXTitleAttribute) as? String } ?? ""
    }

    public func window(of pid: Int32, at point: Point) -> UInt32? {
        // From the top: a sheet lies over the window it belongs to.
        Self.listed(.optionOnScreenOnly).first { entry in
            guard entry[kCGWindowOwnerPID as String] as? Int32 == pid, let bounds = Self.rect(entry) else { return false }
            let layer = entry[kCGWindowLayer as String] as? Int ?? 0
            return (0..<20).contains(layer) && (entry[kCGWindowAlpha as String] as? Double ?? 1) > 0 && bounds.contains(point)
        }.flatMap { $0[kCGWindowNumber as String] as? UInt32 }
    }

    // MARK: Events

    private func countsItselfActive(_ pid: Int32, on window: UInt32) -> Bool {
        let app = Self.application(pid, timeout: 0.05)
        return (Self.copy(app, kAXFrontmostAttribute) as? Bool ?? false)
            && Self.element(app, kAXFocusedWindowAttribute).flatMap(id(of:)) == window
    }

    public func prepare(pid: Int32, window: UInt32) {
        guard !countsItselfActive(pid, on: window) else { return }
        // Only that it is active. The two records that make a window the key window are a press on it,
        // and a press on a window that is not in front brings it forward.
        server.setActive(true, pid: pid, windowID: window)
        let end = now + 0.05
        while now < end, !countsItselfActive(pid, on: window) { usleep(2_000) }
    }

    public func letGo(pid: Int32, window: UInt32) {
        guard pid != frontmost.frontmostPID else { return }
        server.setActive(false, pid: pid, windowID: window)
    }

    private func set(_ event: CGEvent, _ field: UInt32, _ value: Int64) {
        if let field = CGEventField(rawValue: field) { event.setIntegerValueField(field, value: value) }
    }

    /// Addresses an event to a window: its number, and the point counted from its corner.
    private func stamp(_ event: CGEvent, pid: Int32, window: UInt32, local: Point) {
        server.setWindowLocation(event, CGPoint(x: local.x, y: local.y))
        // The window number AppKit reads, and the two the window server writes for a real event.
        for field: UInt32 in [51, 91, 92] { set(event, field, Int64(window)) }
        // A browser's filter for made-up events looks for the process here.
        set(event, 40, Int64(pid))
        event.setIntegerValueField(.eventSourceUserData, value: InputController.injectedEventTag)
    }

    public func mouse(
        _ kind: InsideMouse, pid: Int32, window: UInt32, at point: Point, local: Point, clickState: Int, phase: Int
    ) -> Bool {
        let type: CGEventType = switch kind {
        case .moved: .mouseMoved
        case .down: .leftMouseDown
        case .up: .leftMouseUp
        case .dragged: .leftMouseDragged
        }
        guard let event = CGEvent(
            mouseEventSource: source, mouseType: type, mouseCursorPosition: CGPoint(x: point.x, y: point.y), mouseButton: .left
        ) else {
            return false
        }
        // One number for everything from the move to the release, so that it is taken as one gesture.
        let gesture = lock.withLock {
            if kind == .moved { self.gesture = Int64(DispatchTime.now().uptimeNanoseconds % 1_000_000_000) }
            return self.gesture
        }
        // Whatever the user holds down is not part of it.
        event.flags = []
        if phase != 0 { set(event, 0, Int64(phase)) }
        stamp(event, pid: pid, window: window, local: local)
        set(event, 1, Int64(clickState))
        set(event, 3, 0)
        // As a finger on a trackpad, which is what a browser expects.
        set(event, 7, 3)
        set(event, 58, gesture)
        events.post(pid, event)
        return true
    }

    public func scroll(dx: Double, dy: Double, pid: Int32, window: UInt32, at point: Point, local: Point) -> Bool {
        guard let event = CGEvent(
            scrollWheelEvent2Source: source, units: .line, wheelCount: 2,
            wheel1: SystemInputBackend.scrollLines(fromNotches: dy), wheel2: SystemInputBackend.scrollLines(fromNotches: dx), wheel3: 0
        ) else {
            return false
        }
        event.location = CGPoint(x: point.x, y: point.y)
        event.flags = []
        stamp(event, pid: pid, window: window, local: local)
        events.post(pid, event)
        return true
    }

    public func key(keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: UInt64, pid: Int32) -> Bool {
        guard let event = CGEvent(keyboardEventSource: source, virtualKey: keyCode, keyDown: down) else { return false }
        if isModifier { event.type = .flagsChanged }
        // Arrow and function keys are marked as such, and some applications look at that.
        let kind = event.flags.intersection([.maskNumericPad, .maskSecondaryFn])
        event.flags = kind.union(CGEventFlags(rawValue: modifiers))
        event.setIntegerValueField(.eventSourceUserData, value: InputController.injectedEventTag)
        events.post(pid, event)
        return true
    }

    public func text(_ text: String, pid: Int32) -> Bool {
        let units = Array(text.utf16)
        for start in stride(from: 0, to: units.count, by: 16) {
            let chunk = Array(units[start..<min(start + 16, units.count)])
            for down in [true, false] {
                guard let event = CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: down) else { return false }
                event.flags = []
                event.keyboardSetUnicodeString(stringLength: chunk.count, unicodeString: chunk)
                event.setIntegerValueField(.eventSourceUserData, value: InputController.injectedEventTag)
                events.post(pid, event)
            }
        }
        return true
    }

    // MARK: Controls

    /// The control at a point, or what it is a part of: the text in a list is not the list.
    private func control(at point: Point, pid: Int32) -> (element: AXUIElement, role: String)? {
        let app = Self.application(pid, timeout: 0.2)
        var hit: AXUIElement?
        guard AXUIElementCopyElementAtPosition(app, Float(point.x), Float(point.y), &hit) == .success, let hit else { return nil }
        let role = { (element: AXUIElement) in Self.copy(element, kAXRoleAttribute) as? String ?? "" }
        let known = InsideInputBackend.listRoles.union(InsideInputBackend.menuRoles)
        var element = hit
        for _ in 0..<3 {
            if known.contains(role(element)) { return (element, role(element)) }
            guard let parent = Self.element(element, kAXParentAttribute) else { break }
            element = parent
        }
        return (hit, role(hit))
    }

    public func role(at point: Point, pid: Int32) -> String? {
        control(at: point, pid: pid)?.role
    }

    public func focus(at point: Point, pid: Int32) -> Bool {
        guard let control = control(at: point, pid: pid) else { return false }
        return AXUIElementSetAttributeValue(control.element, kAXFocusedAttribute as CFString, kCFBooleanTrue) == .success
    }

    // MARK: Time

    public var now: TimeInterval { ProcessInfo.processInfo.systemUptime }

    public func pause(_ seconds: TimeInterval) async {
        try? await Task.sleep(nanoseconds: UInt64(max(0, seconds) * 1_000_000_000))
    }

    public func wait(_ seconds: TimeInterval) {
        usleep(UInt32(max(0, seconds) * 1_000_000))
    }
}

/// Tells `InsideController` which application comes forward.
@MainActor
public final class InsideObserver {
    private let controller: InsideController
    private var observer: NSObjectProtocol?

    public init(controller: InsideController) {
        self.controller = controller
    }

    public func start() {
        guard observer == nil else { return }
        let controller = self.controller
        observer = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: nil
        ) { note in
            guard let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication else { return }
            controller.activated(pid: app.processIdentifier, bundleID: app.bundleIdentifier ?? "")
        }
    }

    public func stop() {
        observer.map(NSWorkspace.shared.notificationCenter.removeObserver)
        observer = nil
    }
}
