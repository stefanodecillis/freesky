import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

/// Functions of the window server that have no public counterpart. They are looked up at run time:
/// without them the agent shares the owner's pointer, as it does on systems that offer nothing else.
struct WindowServer: @unchecked Sendable {
    typealias MainConnection = @convention(c) () -> Int32
    typealias FindWindow = @convention(c) (
        Int32, UInt32, Int32, UInt32, UnsafePointer<CGPoint>, UnsafeMutablePointer<CGPoint>,
        UnsafeMutablePointer<UInt32>, UnsafeMutablePointer<Int32>
    ) -> Int32
    typealias ConnectionPID = @convention(c) (Int32, UnsafeMutablePointer<pid_t>) -> Int32
    typealias SetWindowLocation = @convention(c) (CGEvent, CGPoint) -> Void
    typealias ProcessForPID = @convention(c) (pid_t, UnsafeMutableRawPointer) -> OSStatus
    typealias PostRecord = @convention(c) (UnsafeMutableRawPointer, UnsafeMutablePointer<UInt8>) -> Int32
    typealias WindowOfElement = @convention(c) (AXUIElement, UnsafeMutablePointer<UInt32>) -> Int32
    typealias ResponsiblePID = @convention(c) (pid_t) -> pid_t

    let mainConnection: MainConnection
    let findWindow: FindWindow
    let connectionPID: ConnectionPID
    let setWindowLocation: SetWindowLocation
    let processForPID: ProcessForPID
    let postRecord: PostRecord
    let windowOfElement: WindowOfElement
    let responsiblePID: ResponsiblePID

    static let shared: WindowServer? = WindowServer()

    private init?() {
        _ = dlopen("/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight", RTLD_LAZY)
        // RTLD_DEFAULT: everything the process has loaded.
        let everywhere = UnsafeMutableRawPointer(bitPattern: -2)
        func find<T>(_ name: String, as type: T.Type) -> T? {
            dlsym(everywhere, name).map { unsafeBitCast($0, to: type) }
        }
        guard let mainConnection = find("SLSMainConnectionID", as: MainConnection.self),
              let findWindow = find("SLSFindWindowAndOwner", as: FindWindow.self),
              let connectionPID = find("SLSConnectionGetPID", as: ConnectionPID.self),
              let setWindowLocation = find("CGEventSetWindowLocation", as: SetWindowLocation.self),
              let processForPID = find("GetProcessForPID", as: ProcessForPID.self),
              let postRecord = find("SLPSPostEventRecordTo", as: PostRecord.self),
              let windowOfElement = find("_AXUIElementGetWindow", as: WindowOfElement.self),
              let responsiblePID = find("responsibility_get_pid_responsible_for_pid", as: ResponsiblePID.self) else {
            return nil
        }
        self.mainConnection = mainConnection
        self.findWindow = findWindow
        self.connectionPID = connectionPID
        self.setWindowLocation = setWindowLocation
        self.processForPID = processForPID
        self.postRecord = postRecord
        self.windowOfElement = windowOfElement
        self.responsiblePID = responsiblePID
    }

    /// The window a click would reach, and the point within it.
    func window(at point: CGPoint) -> (id: UInt32, pid: pid_t, inside: CGPoint)? {
        var place = point, inside = CGPoint.zero, id: UInt32 = 0, owner: Int32 = 0, pid: pid_t = 0
        guard findWindow(mainConnection(), 0, 1, 0, &place, &inside, &id, &owner) == 0, id != 0,
              connectionPID(owner, &pid) == 0, pid > 0 else {
            return nil
        }
        return (id, pid, inside)
    }

    /// Tells one application that it became active or inactive. Nobody else hears of it, and what is
    /// really in front does not change.
    func setActive(_ active: Bool, pid: pid_t, windowID: UInt32) {
        var record = Self.record(kind: 0x0d, windowID: windowID)
        record[0x8a] = active ? 1 : 2
        send(&record, to: pid)
    }

    /// Makes a window the key window. Without this the first click only does that and is lost.
    func makeKey(pid: pid_t, windowID: UInt32) {
        for kind: UInt8 in [1, 2] {
            var record = Self.record(kind: kind, windowID: windowID)
            record[0x3a] = 0x10
            // No location, so that no control in the window sees it.
            for i in 0x20..<0x30 { record[i] = 0xff }
            send(&record, to: pid)
        }
    }

    private static func record(kind: UInt8, windowID: UInt32) -> [UInt8] {
        var record = [UInt8](repeating: 0, count: 0xf8)
        record[0x04] = 0xf8
        record[0x08] = kind
        withUnsafeBytes(of: windowID.littleEndian) { bytes in
            for (i, byte) in bytes.enumerated() { record[0x3c + i] = byte }
        }
        return record
    }

    private func send(_ record: inout [UInt8], to pid: pid_t) {
        var process: UInt64 = 0
        guard processForPID(pid, &process) == noErr else { return }
        _ = postRecord(&process, &record)
    }
}

/// Which application is in front, for any thread.
public final class FrontmostTracker: @unchecked Sendable {
    private let lock = NSLock()
    private var pid: Int32?
    private var observer: NSObjectProtocol?

    public init() {
        pid = NSWorkspace.shared.frontmostApplication?.processIdentifier
        observer = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: nil
        ) { [weak self] note in
            let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
            guard let self, let app else { return }
            lock.withLock { self.pid = app.processIdentifier }
        }
    }

    deinit {
        if let observer { NSWorkspace.shared.notificationCenter.removeObserver(observer) }
    }

    public var frontmostPID: Int32? { lock.withLock { pid } }
}

/// Sends events to single windows and processes. Compiled here; never invoked by unit tests.
public final class MacAgentInputSystem: AgentInputSystem, @unchecked Sendable {
    struct ListedWindow {
        let id: UInt32
        let pid: Int32
        let layer: Int
        let bounds: CGRect
        let alpha: Double
    }

    private let server: WindowServer
    private let frontmost: FrontmostTracker
    private let ignoredWindows: IgnoredWindowRegistry
    /// Its own state: keys the agent holds do not mix with keys the owner holds.
    private let source = CGEventSource(stateID: .privateState)
    private let lock = NSLock()
    private var receiver: (pid: Int32, keys: Int32, at: TimeInterval)?
    private var prepared: (pid: Int32, at: TimeInterval)?
    private var eventNumber: Int64 = 0
    private let mouseHold = MouseHold()
    private var dragCount = 0
    private var windowsBefore: Set<UInt32> = []

    /// `nil` when this macOS lacks what is needed.
    public init?(frontmost: FrontmostTracker, ignoredWindows: IgnoredWindowRegistry) {
        guard let server = WindowServer.shared else { return nil }
        self.server = server
        self.frontmost = frontmost
        self.ignoredWindows = ignoredWindows
        source?.userData = InputController.injectedEventTag
        source?.localEventsSuppressionInterval = 0
    }

    public var isPermitted: Bool { AXIsProcessTrusted() || CGPreflightPostEventAccess() }
    public var ownPID: Int32 { ProcessInfo.processInfo.processIdentifier }

    // MARK: Windows

    public func hitWindow(at point: Point) -> HitWindow? {
        let place = CGPoint(x: point.x, y: point.y)
        guard let hit = server.window(at: place) else { return nil }
        let ignored = ignoredWindows.snapshot()
        guard !ignored.contains(hit.id) else {
            return Self.windowBelow(ignored, at: place).map { window in
                HitWindow(
                    windowID: window.id, pid: window.pid, layer: window.layer,
                    origin: Point(x: window.bounds.minX, y: window.bounds.minY),
                    hostPID: hostOfTwin(windowID: window.id, pid: window.pid)
                )
            }
        }
        switch VeiledMenu.find(at: place, above: (hit.id, hit.pid), ignoring: ignored) {
        case .none: break
        case .unclear: return nil
        case .entry(_, let menu):
            return HitWindow(
                windowID: menu.id, pid: menu.pid, layer: menu.layer,
                origin: Point(x: menu.bounds.minX, y: menu.bounds.minY), isVeiledMenu: true
            )
        }
        let listed = Self.list(.optionIncludingWindow, relativeTo: hit.id).first
        return HitWindow(
            windowID: hit.id,
            pid: hit.pid,
            layer: listed?.layer ?? 0,
            origin: Point(x: point.x - hit.inside.x, y: point.y - hit.inside.y),
            hostPID: hostOfTwin(windowID: hit.id, pid: hit.pid)
        )
    }

    /// The window under a point and its owner, not counting FreeSky's click-through windows. Judging,
    /// clicking and noticing the owner all ask this, so that they never mean different windows.
    public static func owner(at point: Point, ignoring ignored: Set<UInt32>) -> (windowID: UInt32, pid: Int32)? {
        let place = CGPoint(x: point.x, y: point.y)
        guard let hit = WindowServer.shared?.window(at: place) else { return nil }
        guard ignored.contains(hit.id) else {
            switch VeiledMenu.find(at: place, above: (hit.id, hit.pid), ignoring: ignored) {
            case .none: return (hit.id, hit.pid)
            case .unclear: return nil
            case .entry(_, let menu): return (menu.id, menu.pid)
            }
        }
        return windowBelow(ignored, at: place).map { ($0.id, $0.pid) }
    }

    /// A menu there that the window server does not find.
    static func veiledMenu(at point: Point, ignoring ignored: Set<UInt32>) -> VeiledMenu {
        let place = CGPoint(x: point.x, y: point.y)
        guard let hit = WindowServer.shared?.window(at: place), !ignored.contains(hit.id) else { return .none }
        return VeiledMenu.find(at: place, above: (hit.id, hit.pid), ignoring: ignored)
    }

    private static func windowBelow(_ ignored: Set<UInt32>, at place: CGPoint) -> ListedWindow? {
        list(.optionOnScreenOnly).first { !ignored.contains($0.id) && $0.bounds.contains(place) }
    }

    /// Open and save panels are drawn by a service. It has a hidden window of exactly the same
    /// frame, and works for the application that shows the panel.
    private func hostOfTwin(windowID: UInt32, pid: Int32) -> Int32? {
        let all = Self.list(.optionAll)
        guard let shown = all.first(where: { $0.id == windowID }), shown.layer < 20, shown.layer >= 0 else {
            return nil
        }
        return all.first {
            $0.pid != pid && $0.bounds == shown.bounds && server.responsiblePID($0.pid) == pid
        }?.pid
    }

    static func list(_ option: CGWindowListOption, relativeTo id: UInt32 = kCGNullWindowID) -> [ListedWindow] {
        let entries = CGWindowListCopyWindowInfo(option, id) as? [[String: Any]] ?? []
        return entries.compactMap { entry in
            guard let id = entry[kCGWindowNumber as String] as? UInt32,
                  let pid = entry[kCGWindowOwnerPID as String] as? Int32,
                  let frame = entry[kCGWindowBounds as String] as? NSDictionary,
                  let bounds = CGRect(dictionaryRepresentation: frame) else {
                return nil
            }
            return ListedWindow(
                id: id, pid: pid, layer: entry[kCGWindowLayer as String] as? Int ?? 0, bounds: bounds,
                alpha: entry[kCGWindowAlpha as String] as? Double ?? 1
            )
        }
    }

    /// In step with `ADMIN_PROMPTS` and `PERMISSION_PROMPTS` in `crates/freesky-core/src/safety.rs`.
    private static let promptNames: Set<String> = [
        "UserNotificationCenter", "SecurityAgent", "universalAccessAuthWarn", "coreautha", "coreauthd",
        "tccd", "LocalAuthenticationRemoteService", "CoreServicesUIAgent",
    ]

    /// What cannot be named might be one.
    public func isSystemPrompt(pid: Int32) -> Bool { Self.isSystemPrompt(pid: pid) }

    static func isSystemPrompt(pid: Int32) -> Bool {
        var path = [CChar](repeating: 0, count: 4 * Int(MAXPATHLEN))
        let length = Int(proc_pidpath(pid, &path, UInt32(path.count)))
        guard length > 0 else { return true }
        let text = String(decoding: path.prefix(length).map(UInt8.init(bitPattern:)), as: UTF8.self)
        guard let name = text.split(separator: "/").last else { return true }
        return promptNames.contains(String(name)) || name.hasPrefix("pinentry")
    }

    // MARK: Focus

    public func prepare(pid: Int32, windowID: UInt32?) {
        let now = ProcessInfo.processInfo.systemUptime
        // Text arrives letter by letter, and a question to the application for each would be slow.
        let isRecent = lock.withLock {
            defer { prepared = (pid, now) }
            return windowID == nil && prepared.map { $0.pid == pid && now - $0.at < 0.25 } ?? false
        }
        guard !isRecent else { return }

        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 0.05)
        let isActive = Self.copy(app, kAXFrontmostAttribute) as? Bool ?? false
        let focused = Self.element(app, kAXFocusedWindowAttribute).flatMap(windowID(of:))
        guard let wanted = windowID ?? focused ?? topWindow(of: pid) else { return }
        guard !isActive || focused != wanted else { return }
        server.setActive(true, pid: pid, windowID: wanted)
        server.makeKey(pid: pid, windowID: wanted)
        // The application works this off like any other event, before what is sent next.
        usleep(20_000)
    }

    public func letGo(of target: AgentTarget) {
        lock.withLock { prepared = nil; receiver = nil }
        guard target.pid != frontmost.frontmostPID, let window = target.windowID ?? topWindow(of: target.pid) else {
            return
        }
        server.setActive(false, pid: target.pid, windowID: window)
    }

    public func keyboardPID(for pid: Int32) -> Int32 {
        let now = ProcessInfo.processInfo.systemUptime
        if let known = lock.withLock({ receiver }), known.pid == pid, now - known.at < 0.25 {
            return known.keys
        }
        let keys = topWindow(of: pid).flatMap { hostOfTwin(windowID: $0, pid: pid) } ?? pid
        lock.withLock { receiver = (pid, keys, now) }
        return keys
    }

    private func topWindow(of pid: Int32) -> UInt32? {
        Self.list(.optionOnScreenOnly).first { $0.pid == pid && (0..<20).contains($0.layer) }?.id
    }

    private func windowID(of element: AXUIElement) -> UInt32? {
        var id: UInt32 = 0
        return server.windowOfElement(element, &id) == 0 && id != 0 ? id : nil
    }

    // MARK: Events

    public func sendMouse(
        _ phase: MousePhase, button: MouseButton, to window: HitWindow, at point: Point,
        clickCount: UInt8, modifiers: CGEventFlags
    ) -> Bool {
        guard let event = Self.mouseEvent(phase, button: button, at: point, source: source) else { return false }
        if phase == .down { lock.withLock { eventNumber += 1 } }
        event.setIntegerValueField(.mouseEventNumber, value: lock.withLock { eventNumber })
        event.setIntegerValueField(.mouseEventClickState, value: Int64(phase == .moved ? 0 : max(1, clickCount)))
        event.flags = modifiers
        post(event, to: window, at: point)
        return true
    }

    public func sendScroll(dx: Double, dy: Double, to window: HitWindow, at point: Point) -> Bool {
        guard let event = Self.scrollEvent(dx: dx, dy: dy, source: source) else { return false }
        event.location = CGPoint(x: point.x, y: point.y)
        post(event, to: window, at: point)
        return true
    }

    private func post(_ event: CGEvent, to window: HitWindow, at point: Point) {
        let id = Int64(window.windowID)
        event.setIntegerValueField(.mouseEventWindowUnderMousePointer, value: id)
        event.setIntegerValueField(.mouseEventWindowUnderMousePointerThatCanHandleThisEvent, value: id)
        // The window number that AppKit reads; it has no name in the headers.
        if let field = CGEventField(rawValue: 51) {
            event.setIntegerValueField(field, value: id)
        }
        server.setWindowLocation(event, CGPoint(x: point.x - window.origin.x, y: point.y - window.origin.y))
        event.setIntegerValueField(.eventSourceUserData, value: InputController.injectedEventTag)
        event.postToPid(window.pid)
    }

    public func sendKey(
        keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: CGEventFlags, to pid: Int32
    ) -> Bool {
        guard let event = CGEvent(keyboardEventSource: source, virtualKey: keyCode, keyDown: down) else {
            return false
        }
        if isModifier { event.type = .flagsChanged }
        // Arrow and function keys are marked as such, and some applications look at that.
        let kind = event.flags.intersection([.maskNumericPad, .maskSecondaryFn])
        event.flags = kind.union(modifiers)
        event.setIntegerValueField(.eventSourceUserData, value: InputController.injectedEventTag)
        event.postToPid(pid)
        return true
    }

    public func sendText(_ text: String, to pid: Int32) -> Bool {
        let units = Array(text.utf16)
        for start in stride(from: 0, to: units.count, by: 16) {
            let chunk = Array(units[start..<min(start + 16, units.count)])
            for down in [true, false] {
                guard let event = CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: down) else {
                    return false
                }
                event.flags = []
                event.keyboardSetUnicodeString(stringLength: chunk.count, unicodeString: chunk)
                event.setIntegerValueField(.eventSourceUserData, value: InputController.injectedEventTag)
                event.postToPid(pid)
            }
        }
        return true
    }

    private static func mouseEvent(
        _ phase: MousePhase, button: MouseButton, at point: Point, source: CGEventSource?
    ) -> CGEvent? {
        let types: (down: CGEventType, up: CGEventType, dragged: CGEventType, button: CGMouseButton) = switch button {
        case .left: (.leftMouseDown, .leftMouseUp, .leftMouseDragged, .left)
        case .right: (.rightMouseDown, .rightMouseUp, .rightMouseDragged, .right)
        case .middle: (.otherMouseDown, .otherMouseUp, .otherMouseDragged, .center)
        }
        let type: CGEventType = switch phase {
        case .moved: .mouseMoved
        case .dragged: types.dragged
        case .down: types.down
        case .up: types.up
        }
        return CGEvent(
            mouseEventSource: source, mouseType: type,
            mouseCursorPosition: CGPoint(x: point.x, y: point.y), mouseButton: types.button
        )
    }

    private static func scrollEvent(dx: Double, dy: Double, source: CGEventSource?) -> CGEvent? {
        CGEvent(
            scrollWheelEvent2Source: source, units: .line, wheelCount: 2,
            wheel1: SystemInputBackend.scrollLines(fromNotches: dy),
            wheel2: SystemInputBackend.scrollLines(fromNotches: dx), wheel3: 0
        )
    }

    // MARK: Accessibility

    public func press(at point: Point, button: MouseButton, in window: HitWindow) -> Bool {
        guard AXIsProcessTrusted(), button != .middle else { return false }
        if window.isVeiledMenu {
            guard button == .left,
                  case .entry(let entry, let menu) = Self.veiledMenu(at: point, ignoring: ignoredWindows.snapshot()),
                  menu.id == window.windowID else {
                return false
            }
            return Self.perform(kAXPressAction, on: entry)
        }
        let everything = AXUIElementCreateSystemWide()
        AXUIElementSetMessagingTimeout(everything, 0.5)
        var hit: AXUIElement?
        guard AXUIElementCopyElementAtPosition(everything, Float(point.x), Float(point.y), &hit) == .success,
              let hit else {
            return false
        }
        var owner: pid_t = 0
        guard AXUIElementGetPid(hit, &owner) == .success, owner == window.pid || owner == window.hostPID else {
            return false
        }
        // For a hosted panel only the panel itself is found, so go on to what lies in it.
        var element = hit
        var path = [hit]
        while path.count < 32, let child = Self.child(of: element, at: CGPoint(x: point.x, y: point.y)) {
            element = child
            path.append(child)
        }
        let action = button == .right ? kAXShowMenuAction : kAXPressAction
        for candidate in path.reversed().prefix(4) {
            var names: CFArray?
            AXUIElementCopyActionNames(candidate, &names)
            if (names as? [String])?.contains(action) == true {
                return Self.perform(action, on: candidate)
            }
            guard button == .left else { continue }
            let role = Self.copy(candidate, kAXRoleAttribute) as? String
            if role == kAXRowRole {
                return AXUIElementSetAttributeValue(candidate, kAXSelectedAttribute as CFString, kCFBooleanTrue) == .success
            }
            if [kAXTextFieldRole, kAXTextAreaRole, kAXComboBoxRole].contains(role) {
                return AXUIElementSetAttributeValue(candidate, kAXFocusedAttribute as CFString, kCFBooleanTrue) == .success
            }
        }
        return false
    }

    private static func perform(_ action: String, on element: AXUIElement) -> Bool {
        AXUIElementSetMessagingTimeout(element, 0.5)
        let result = AXUIElementPerformAction(element, action as CFString)
        // A menu that opens does not answer before it closes.
        return result == .success || result == .cannotComplete
    }

    public func expectMenu() {
        let ids = Set(Self.list(.optionOnScreenOnly).map(\.id))
        lock.withLock { windowsBefore = ids }
    }

    public func openedWindows() -> [HitWindow] {
        let before = lock.withLock { windowsBefore }
        // The system draws the pointer in a window of its own, far above all others.
        return Self.list(.optionOnScreenOnly).filter {
            !before.contains($0.id) && $0.pid != ownPID && $0.layer < Int(CGShieldingWindowLevel()) && $0.alpha > 0
        }.map {
            HitWindow(windowID: $0.id, pid: $0.pid, layer: $0.layer, origin: Point(x: $0.bounds.minX, y: $0.bounds.minY))
        }
    }

    public func menuAction(at point: Point, in window: HitWindow) -> (() -> Bool)? {
        guard AXIsProcessTrusted() else { return nil }
        let deadline = ProcessInfo.processInfo.systemUptime + 0.4
        let app = AXUIElementCreateApplication(window.pid)
        AXUIElementSetMessagingTimeout(app, 0.3)
        var hit: AXUIElement?
        guard AXUIElementCopyElementAtPosition(app, Float(point.x), Float(point.y), &hit) == .success else { return nil }
        var next = hit, offering: AXUIElement?, steps = 0
        while let element = next {
            AXUIElementSetMessagingTimeout(element, 0.1)
            let role = Self.copy(element, kAXRoleAttribute) as? String
            if role == kAXWindowRole { break }
            // Without having reached the window nobody knows whether this is a page.
            guard let role, role != "AXWebArea", ProcessInfo.processInfo.systemUptime < deadline else { return nil }
            if offering == nil, steps < 6 {
                var names: CFArray?
                AXUIElementCopyActionNames(element, &names)
                if (names as? [String])?.contains(kAXShowMenuAction) == true { offering = element }
            }
            next = Self.element(element, kAXParentAttribute)
            steps += 1
        }
        guard next != nil, let offering else { return nil }
        return { Self.perform(kAXShowMenuAction, on: offering) }
    }

    private static func child(of element: AXUIElement, at point: CGPoint) -> AXUIElement? {
        // What is drawn last lies on top.
        (copy(element, kAXChildrenAttribute) as? [AXUIElement])?.last { frame(of: $0)?.contains(point) == true }
    }

    static func frame(of element: AXUIElement) -> CGRect? {
        guard let place = copy(element, kAXPositionAttribute), CFGetTypeID(place) == AXValueGetTypeID(),
              let extent = copy(element, kAXSizeAttribute), CFGetTypeID(extent) == AXValueGetTypeID() else {
            return nil
        }
        var origin = CGPoint.zero, size = CGSize.zero
        guard AXValueGetValue(place as! AXValue, .cgPoint, &origin),
              AXValueGetValue(extent as! AXValue, .cgSize, &size) else {
            return nil
        }
        return CGRect(origin: origin, size: size)
    }

    static func copy(_ element: AXUIElement, _ attribute: String) -> CFTypeRef? {
        var value: CFTypeRef?
        return AXUIElementCopyAttributeValue(element, attribute as CFString, &value) == .success ? value : nil
    }

    private static func element(_ element: AXUIElement, _ attribute: String) -> AXUIElement? {
        guard let value = copy(element, attribute), CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
        return (value as! AXUIElement)
    }

    // MARK: The owner's pointer

    /// Every application writes what it drags to this pasteboard.
    private var dragPasteboardCount: Int { NSPasteboard(name: .drag).changeCount }

    public func expectDrag() {
        let count = dragPasteboardCount
        lock.withLock { dragCount = count }
    }

    public func fileDragBegan() -> Bool {
        let count = dragPasteboardCount
        return lock.withLock { count != dragCount }
    }

    public func holdMouse(onPress: @escaping @Sendable () -> Void) { mouseHold.hold(onPress: onPress) }
    public func releaseMouse() { mouseHold.release(after: 0.2) }

    public func ownerHoldsButton() -> Bool {
        [CGMouseButton.left, .right, .center].contains {
            CGEventSource.buttonState(.combinedSessionState, button: $0)
        }
    }

    public func borrowPointer(at point: Point, for action: BorrowedAction) -> Bool {
        guard let home = CGEvent(source: nil)?.location else { return false }
        let place = CGPoint(x: point.x, y: point.y)
        // Without this the hand on the mouse would be deaf for a quarter of a second afterwards.
        let shared = CGEventSource(stateID: .hidSystemState)
        shared?.localEventsSuppressionInterval = 0
        var events: [CGEvent?] = []
        switch action {
        case .click(let button, let clickCount, let modifiers):
            for click in 1...max(1, Int64(clickCount)) {
                for phase in [MousePhase.down, .up] {
                    let event = Self.mouseEvent(phase, button: button, at: point, source: shared)
                    event?.setIntegerValueField(.mouseEventClickState, value: click)
                    event?.flags = modifiers
                    events.append(event)
                }
            }
        case .scroll(let dx, let dy):
            events = [Self.scrollEvent(dx: dx, dy: dy, source: shared)]
        }
        guard events.allSatisfy({ $0 != nil }) else { return false }
        CGWarpMouseCursorPosition(place)
        for event in events.compactMap({ $0 }) {
            event.location = place
            event.setIntegerValueField(.eventSourceUserData, value: InputController.injectedEventTag)
            event.post(tap: .cghidEventTap)
            usleep(4_000)
        }
        CGWarpMouseCursorPosition(home)
        CGAssociateMouseAndMouseCursorPosition(1)
        return true
    }
}

/// Keeps movements of the real mouse from the applications for the moment of a drag. The pointer
/// itself goes on moving, and buttons and keys always get through.
private final class MouseHold: @unchecked Sendable {
    /// Without being asked again it ends, whatever happened to the drag.
    private static let longest: TimeInterval = 1.0

    private let lock = NSLock()
    private var until: TimeInterval = 0
    private var onPress: (@Sendable () -> Void)?
    private var tap: CFMachPort?
    private var isStarted = false

    func hold(onPress: @escaping @Sendable () -> Void) {
        lock.withLock {
            until = ProcessInfo.processInfo.systemUptime + Self.longest
            self.onPress = onPress
        }
        start()
        if let tap = lock.withLock({ tap }), !CGEvent.tapIsEnabled(tap: tap) {
            CGEvent.tapEnable(tap: tap, enable: true)
        }
    }

    func release(after delay: TimeInterval) {
        lock.withLock {
            until = min(until, ProcessInfo.processInfo.systemUptime + delay)
            onPress = nil
        }
    }

    private func start() {
        let isFirst = lock.withLock {
            defer { isStarted = true }
            return !isStarted
        }
        guard isFirst else { return }
        let ready = DispatchSemaphore(value: 0)
        let thread = Thread { [self] in
            let types: [CGEventType] = [
                .mouseMoved, .leftMouseDragged, .rightMouseDragged, .otherMouseDragged,
                .leftMouseDown, .rightMouseDown, .otherMouseDown,
            ]
            let tap = CGEvent.tapCreate(
                tap: .cghidEventTap, place: .headInsertEventTap, options: .defaultTap,
                eventsOfInterest: types.reduce(0) { $0 | (1 << $1.rawValue) },
                callback: { _, type, event, info in
                    let hold = Unmanaged<MouseHold>.fromOpaque(info!).takeUnretainedValue()
                    return hold.lets(type, event) ? Unmanaged.passUnretained(event) : nil
                },
                // Lives as long as the app.
                userInfo: Unmanaged.passRetained(self).toOpaque()
            )
            lock.withLock { self.tap = tap }
            ready.signal()
            guard let tap else { return }
            CFRunLoopAddSource(CFRunLoopGetCurrent(), CFMachPortCreateRunLoopSource(nil, tap, 0), .commonModes)
            CFRunLoopRun()
        }
        thread.name = "io.github.freesky.mouse-hold"
        thread.qualityOfService = .userInteractive
        thread.start()
        ready.wait()
    }

    private func lets(_ type: CGEventType, _ event: CGEvent) -> Bool {
        let (isHolding, onPress, tap) = lock.withLock {
            (ProcessInfo.processInfo.systemUptime < until, self.onPress, self.tap)
        }
        let isOurs = event.getIntegerValueField(.eventSourceUnixProcessID) == ProcessInfo.processInfo.processIdentifier
        let step = MouseHoldRule.step(for: type, isHolding: isHolding, isOurs: isOurs)
        switch step.tap {
        case .on: if let tap { CGEvent.tapEnable(tap: tap, enable: true) }
        case .off: if let tap { CGEvent.tapEnable(tap: tap, enable: false) }
        case .leave: break
        }
        if step.isPress { onPress?() }
        return step.passes
    }
}

/// What the tap of a mouse hold does with one event. Without a tap, so that it can be tested.
enum MouseHoldRule {
    enum Tap: Equatable {
        case leave, on, off
    }

    struct Step: Equatable {
        /// The event goes on to the applications.
        var passes = true
        var tap = Tap.leave
        /// The user has pressed a mouse button during the hold.
        var isPress = false
    }

    static func step(for type: CGEventType, isHolding: Bool, isOurs: Bool) -> Step {
        switch type {
        case .tapDisabledByTimeout, .tapDisabledByUserInput:
            // macOS says that the tap is off. During a hold it is needed again. After the hold it is
            // off because it was switched off here, and switching it off once more would be answered
            // with the same message, thirty thousand times a second, for as long as the app runs.
            return Step(tap: isHolding ? .on : .leave)
        default:
            break
        }
        guard isHolding else { return Step(tap: .off) }
        switch type {
        case .mouseMoved, .leftMouseDragged, .rightMouseDragged, .otherMouseDragged:
            return Step(passes: isOurs)
        case .leftMouseDown, .rightMouseDown, .otherMouseDown:
            return Step(isPress: true)
        default:
            return Step()
        }
    }
}

/// What the takeover monitor asks. `ownWindowHasKeyboard` is set by the app.
public final class SystemTakeoverSurroundings: TakeoverSurroundings, @unchecked Sendable {
    private let targets: AgentTargetStore
    private let frontmost: FrontmostTracker
    private let ignoredWindows: IgnoredWindowRegistry
    private let hotKeys: HotKeyController
    private let lock = NSLock()
    private var hasKeyboard = false

    public init(
        targets: AgentTargetStore, frontmost: FrontmostTracker, ignoredWindows: IgnoredWindowRegistry,
        hotKeys: HotKeyController
    ) {
        self.targets = targets
        self.frontmost = frontmost
        self.ignoredWindows = ignoredWindows
        self.hotKeys = hotKeys
    }

    public var targetPID: Int32? { targets.current?.pid }
    public var frontmostPID: Int32? { frontmost.frontmostPID }
    public var ownWindowHasKeyboard: Bool {
        get { lock.withLock { hasKeyboard } }
        set { lock.withLock { hasKeyboard = newValue } }
    }

    public func pidUnderPointer(at point: Point) -> Int32? {
        MacAgentInputSystem.owner(at: point, ignoring: ignoredWindows.snapshot())?.pid
    }

    public func isMuteShortcut(keyCode: UInt16, modifiers: ShortcutModifiers) -> Bool {
        hotKeys.isMuteShortcut(keyCode: keyCode, modifiers: modifiers)
    }
}
