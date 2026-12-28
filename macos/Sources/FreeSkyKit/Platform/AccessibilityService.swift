import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

public enum AccessibilityRoleMapper {
    public static func map(role: String?, subrole: String?) -> String {
        if subrole == "AXSecureTextField" || role == "AXSecureTextField" {
            return "password_field"
        }
        if subrole == "AXSearchField" {
            return "search_field"
        }
        if subrole == "AXSwitch" {
            return "switch"
        }
        if subrole == "AXTabButton" {
            return "tab"
        }
        if subrole == "AXCloseButton" || subrole == "AXMinimizeButton" || subrole == "AXZoomButton" {
            return "button"
        }

        switch role {
        case "AXButton", "AXPopUpButton", "AXMenuButton":
            return "button"
        case "AXTextField":
            return "text_field"
        case "AXTextArea":
            return "text_area"
        case "AXLink":
            return "link"
        case "AXMenuItem", "AXMenuBarItem":
            return "menu_item"
        case "AXCheckBox":
            return "checkbox"
        case "AXRadioButton":
            return "radio_button"
        case "AXSlider":
            return "slider"
        case "AXComboBox":
            return "combo_box"
        case "AXTab", "AXTabGroup":
            return role == "AXTab" ? "tab" : "tab_group"
        case "AXStaticText":
            return "text"
        case "AXImage":
            return "image"
        case "AXList":
            return "list"
        case "AXTable", "AXOutline":
            return "table"
        case "AXRow":
            return "row"
        case "AXCell":
            return "cell"
        case "AXWindow":
            return "window"
        case "AXSheet", "AXDialog":
            return "dialog"
        case "AXToolbar":
            return "toolbar"
        case "AXMenu":
            return "menu"
        case "AXScrollBar":
            return "scrollbar"
        case "AXDisclosureTriangle":
            return "disclosure"
        case .some(let raw) where !raw.isEmpty:
            return camelToSnake(stripAXPrefix(raw))
        default:
            return "unknown"
        }
    }

    /// Interactive controls that can be pressed or activated when the pointer lands on an inner
    /// text or image node inside them.
    public static func isPressableRole(_ neutralRole: String) -> Bool {
        switch neutralRole {
        case "button", "link", "menu_item", "checkbox", "radio_button", "switch",
             "tab", "row", "cell", "list_item", "tree_item", "disclosure", "combo_box":
            return true
        default:
            return false
        }
    }

    public static func isActionableRole(_ neutralRole: String) -> Bool {
        if isPressableRole(neutralRole) {
            return true
        }
        switch neutralRole {
        case "text_field", "text_area", "password_field", "search_field", "slider":
            return true
        default:
            return false
        }
    }

    /// Container boundaries that ancestor climbing must not cross.
    public static func isClimbBoundary(_ neutralRole: String) -> Bool {
        switch neutralRole {
        case "window", "dialog", "application", "scroll_area", "web_area",
             "toolbar", "menu", "menu_bar", "sheet", "popover", "split_group",
             "table", "list", "outline":
            return true
        default:
            return false
        }
    }

    private static func stripAXPrefix(_ raw: String) -> String {
        if raw.hasPrefix("AX") && raw.count > 2 {
            return String(raw.dropFirst(2))
        }
        return raw
    }

    private static func camelToSnake(_ text: String) -> String {
        var result = ""
        var previousWasLowerOrDigit = false
        for char in text {
            if char.isUppercase {
                if previousWasLowerOrDigit {
                    result.append("_")
                }
                result.append(char.lowercased())
                previousWasLowerOrDigit = false
            } else {
                result.append(char)
                previousWasLowerOrDigit = char.isLowercase || char.isNumber
            }
        }
        return result.isEmpty ? "unknown" : result
    }
}

public enum AccessibilityNameResolver {
    public static func resolve(
        title: String?,
        description: String?,
        linkedLabel: String?,
        placeholder: String? = nil,
        help: String? = nil,
        staticValue: String? = nil,
        isPasswordField: Bool = false
    ) -> String {
        let candidates: [String?] = isPasswordField
            ? [title, description, linkedLabel, placeholder, help]
            : [title, description, linkedLabel, placeholder, help, staticValue]

        for candidate in candidates {
            if let cleaned = candidate?.trimmingCharacters(in: .whitespacesAndNewlines), !cleaned.isEmpty {
                return cleaned
            }
        }
        return ""
    }
}

/// Snapshot of a single Accessibility node fetched in one batched IPC call.
public struct AXNodeSnapshot<NodeID: Hashable & Sendable>: Equatable, Sendable {
    public let id: NodeID
    public let role: String?
    public let subrole: String?
    public let title: String?
    public let description: String?
    public let placeholder: String?
    public let help: String?
    public let bounds: Rect?
    public let focused: Bool
    public let enabled: Bool
    public let parentID: NodeID?
    public let titleElementID: NodeID?

    public init(
        id: NodeID,
        role: String? = nil,
        subrole: String? = nil,
        title: String? = nil,
        description: String? = nil,
        placeholder: String? = nil,
        help: String? = nil,
        bounds: Rect? = nil,
        focused: Bool = false,
        enabled: Bool = true,
        parentID: NodeID? = nil,
        titleElementID: NodeID? = nil
    ) {
        self.id = id
        self.role = role
        self.subrole = subrole
        self.title = title
        self.description = description
        self.placeholder = placeholder
        self.help = help
        self.bounds = bounds
        self.focused = focused
        self.enabled = enabled
        self.parentID = parentID
        self.titleElementID = titleElementID
    }
}

/// Abstract Accessibility node reader so batched attribute reads, ancestor climbing, and single-deadline
/// budgeting can be tested deterministically without invoking macOS Accessibility APIs.
public protocol AXNodeReading: Sendable {
    associatedtype NodeID: Hashable & Sendable

    func hitTest(at point: Point, timeout: TimeInterval) -> NodeID?
    /// True for the content of a page in Chrome and everything built on it, and for an application that
    /// has only just been woken. See `AccessibilityLookup.settledHit`.
    func answersFromMemory(_ node: NodeID, timeout: TimeInterval) -> Bool
    func focusedNode(timeout: TimeInterval) -> NodeID?
    func readSnapshot(of node: NodeID, timeout: TimeInterval) -> AXNodeSnapshot<NodeID>?
    func readStaticTextValue(of node: NodeID, timeout: TimeInterval) -> String?
    func readLabelText(of node: NodeID, timeout: TimeInterval) -> String?
    func readLinkedLabelElements(of node: NodeID, timeout: TimeInterval) -> [NodeID]
}

/// Chrome, and what is built on it, offers the content of its pages only once something asks the way a
/// screen reader does. Until then a page is one area without a name, and nothing in it can be judged.
final class PageWaker: @unchecked Sendable {
    /// One process, also when its number is given out again after it quit.
    struct Process: Hashable { let pid: Int32; let started: UInt64 }

    /// For so long an answer may still be from before. Chrome took up to 10 ms.
    static let settleTime: TimeInterval = 0.3

    private let lock = NSLock()
    private var asked: [Process: TimeInterval] = [:]
    private let started: @Sendable (Int32) -> UInt64
    private let ask: @Sendable (Int32) -> Bool
    private let clock: @Sendable () -> TimeInterval

    /// `ask` says whether the application got the question. If not, the next look asks again.
    init(
        started: @escaping @Sendable (Int32) -> UInt64 = PageWaker.startTime,
        ask: @escaping @Sendable (Int32) -> Bool = PageWaker.askLikeAScreenReader,
        clock: @escaping @Sendable () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }
    ) {
        self.started = started
        self.ask = ask
        self.clock = clock
    }

    /// True while what the application says about a place cannot be relied on yet.
    @discardableResult
    func wake(_ pid: Int32) -> Bool {
        let process = Process(pid: pid, started: started(pid))
        let now = clock()
        let known = lock.withLock { () -> TimeInterval? in
            if let at = asked[process] { return at }
            asked = asked.filter { $0.key.pid != pid }
            asked[process] = now
            return nil
        }
        if let known { return now - known < Self.settleTime }
        if !ask(pid) { lock.withLock { asked[process] = nil } }
        return true
    }

    /// Chrome listens for the role of the application itself, Electron for an attribute of its own.
    /// Other applications answer the first and refuse the second.
    private static let askLikeAScreenReader: @Sendable (Int32) -> Bool = { pid in
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 0.02)
        var role: CFTypeRef?
        let heard = AXUIElementCopyAttributeValue(app, kAXRoleAttribute as CFString, &role) != .cannotComplete
        return AXUIElementSetAttributeValue(app, "AXManualAccessibility" as CFString, kCFBooleanTrue) != .cannotComplete
            && heard
    }

    private static let startTime: @Sendable (Int32) -> UInt64 = { pid in
        var info = proc_bsdinfo()
        let size = Int32(MemoryLayout<proc_bsdinfo>.size)
        guard proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &info, size) == size else { return 0 }
        return info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec
    }
}

/// Performs fast, single-deadline Accessibility lookups (default 45 ms inside the core's 50 ms cap),
/// fetching attributes in a single batch per node and climbing from inner text/images to the nearest
/// pressable control.
public enum AccessibilityLookup {
    public static let defaultBudget: TimeInterval = 0.045
    public static let minCallTimeout: TimeInterval = 0.003
    public static let maxClimbDepth = 8
    /// Chrome's page answered within 6 ms in every measurement.
    public static let pageAnswerTime: TimeInterval = 0.010

    public static func elementAt<R: AXNodeReading>(
        _ point: Point,
        reader: R,
        budget: TimeInterval = defaultBudget,
        clock: @Sendable () -> TimeInterval = { ProcessInfo.processInfo.systemUptime },
        pause: @Sendable (TimeInterval) -> Void = { Thread.sleep(forTimeInterval: $0) }
    ) -> Element? {
        let deadline = clock() + budget
        guard let hitID = settledHit(at: point, reader: reader, deadline: deadline, clock: clock, pause: pause) else {
            return nil
        }
        guard let snapTimeout = remainingBudget(until: deadline, clock: clock),
              let hitSnap = reader.readSnapshot(of: hitID, timeout: snapTimeout) else {
            return nil
        }

        let hitElement = buildElement(
            from: hitSnap,
            reader: reader,
            deadline: deadline,
            clock: clock,
            fallbackName: nil
        )
        var bestElement = hitElement
        var innerText: String? = hitElement.name.isEmpty ? nil : hitElement.name

        // Already an interactive control or a container boundary: no climbing needed.
        if AccessibilityRoleMapper.isActionableRole(hitElement.role)
            || AccessibilityRoleMapper.isClimbBoundary(hitElement.role) {
            return bestElement
        }

        // Climb from inner text/image/group up to the nearest pressable ancestor within the
        // remaining lookup deadline. If the deadline expires mid-climb, return the best answer so far.
        var visited: Set<R.NodeID> = [hitID]
        var nextParent = hitSnap.parentID
        var steps = 0

        while let parentID = nextParent, steps < maxClimbDepth {
            guard !visited.contains(parentID) else { break }
            visited.insert(parentID)
            steps += 1

            guard let parentTimeout = remainingBudget(until: deadline, clock: clock),
                  let parentSnap = reader.readSnapshot(of: parentID, timeout: parentTimeout) else {
                break
            }

            let parentRole = AccessibilityRoleMapper.map(role: parentSnap.role, subrole: parentSnap.subrole)
            if AccessibilityRoleMapper.isClimbBoundary(parentRole) {
                break
            }

            if AccessibilityRoleMapper.isPressableRole(parentRole)
                || AccessibilityRoleMapper.isActionableRole(parentRole) {
                let ancestor = buildElement(
                    from: parentSnap,
                    reader: reader,
                    deadline: deadline,
                    clock: clock,
                    fallbackName: innerText,
                    fallbackBounds: bestElement.bounds
                )
                bestElement = ancestor
                break
            }

            // Capture any non-empty label on an intermediate wrapper if the leaf had no text.
            if innerText == nil {
                let wrapperName = AccessibilityNameResolver.resolve(
                    title: parentSnap.title,
                    description: parentSnap.description,
                    linkedLabel: nil,
                    placeholder: parentSnap.placeholder,
                    help: parentSnap.help
                )
                if !wrapperName.isEmpty {
                    innerText = wrapperName
                }
            }

            nextParent = parentSnap.parentID
        }

        return bestElement
    }

    /// Asked about a new place, Chrome first answers with the element it found last time, if that also
    /// covers the place, and only then asks the page. After a look at the middle of a page, a button in
    /// it is reported as the group around it. So its first answer only sets it going and is never used:
    /// an action would be judged by the wrong name. Nil when the page has no time left to answer.
    private static func settledHit<R: AXNodeReading>(
        at point: Point,
        reader: R,
        deadline: TimeInterval,
        clock: @Sendable () -> TimeInterval,
        pause: @Sendable (TimeInterval) -> Void
    ) -> R.NodeID? {
        guard let timeout = remainingBudget(until: deadline, clock: clock),
              let first = reader.hitTest(at: point, timeout: timeout),
              let checkTimeout = remainingBudget(until: deadline, clock: clock) else { return nil }
        guard reader.answersFromMemory(first, timeout: checkTimeout) else { return first }

        guard clock() + pageAnswerTime < deadline else { return nil }
        pause(pageAnswerTime)
        guard let secondTimeout = remainingBudget(until: deadline, clock: clock),
              let second = reader.hitTest(at: point, timeout: secondTimeout) else { return nil }
        // The same again is either right or a page that is still busy. Give it more time if there is
        // enough left to read the element afterwards.
        guard second == first, deadline - clock() > pageAnswerTime * 2 else { return second }
        pause(pageAnswerTime)
        guard let lastTimeout = remainingBudget(until: deadline, clock: clock) else { return nil }
        return reader.hitTest(at: point, timeout: lastTimeout)
    }

    public static func focusedElement<R: AXNodeReading>(
        reader: R,
        budget: TimeInterval = defaultBudget,
        clock: @Sendable () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }
    ) -> Element? {
        let deadline = clock() + budget
        guard let focusTimeout = remainingBudget(until: deadline, clock: clock),
              let focusedID = reader.focusedNode(timeout: focusTimeout),
              let snapTimeout = remainingBudget(until: deadline, clock: clock),
              let snap = reader.readSnapshot(of: focusedID, timeout: snapTimeout) else {
            return nil
        }
        return buildElement(from: snap, reader: reader, deadline: deadline, clock: clock, fallbackName: nil)
    }

    static func buildElement<R: AXNodeReading>(
        from snap: AXNodeSnapshot<R.NodeID>,
        reader: R,
        deadline: TimeInterval,
        clock: @Sendable () -> TimeInterval,
        fallbackName: String?,
        fallbackBounds: Rect? = nil
    ) -> Element {
        let neutralRole = AccessibilityRoleMapper.map(role: snap.role, subrole: snap.subrole)
        let isPassword = neutralRole == "password_field"

        // First try attributes already fetched in the single batched IPC call.
        var resolvedName = AccessibilityNameResolver.resolve(
            title: snap.title,
            description: snap.description,
            linkedLabel: nil,
            placeholder: snap.placeholder,
            help: snap.help,
            staticValue: nil,
            isPasswordField: isPassword
        )

        // For static text nodes whose text lives in AXValue (never on password fields), fetch it
        // only when needed and while budget remains.
        if resolvedName.isEmpty && !isPassword && neutralRole == "text" {
            if let timeout = remainingBudget(until: deadline, clock: clock),
               let staticValue = reader.readStaticTextValue(of: snap.id, timeout: timeout) {
                resolvedName = AccessibilityNameResolver.resolve(
                    title: nil,
                    description: nil,
                    linkedLabel: nil,
                    staticValue: staticValue,
                    isPasswordField: false
                )
            }
        }

        // If still unnamed, check the linked title UI element (already fetched in the batch).
        if resolvedName.isEmpty, let titleEl = snap.titleElementID {
            if let timeout = remainingBudget(until: deadline, clock: clock),
               let label = reader.readLabelText(of: titleEl, timeout: timeout) {
                resolvedName = AccessibilityNameResolver.resolve(
                    title: nil,
                    description: nil,
                    linkedLabel: label,
                    isPasswordField: isPassword
                )
            }
        }

        // Fall back to inner text from the clicked child when the pressable control itself has none.
        if resolvedName.isEmpty, let fallback = fallbackName?.trimmingCharacters(in: .whitespacesAndNewlines), !fallback.isEmpty {
            resolvedName = fallback
        }

        // Last resort: AXLinkedUIElements on actionable controls only, if still empty and budget remains.
        if resolvedName.isEmpty,
           AccessibilityRoleMapper.isActionableRole(neutralRole),
           let listTimeout = remainingBudget(until: deadline, clock: clock) {
            for linkedID in reader.readLinkedLabelElements(of: snap.id, timeout: listTimeout) {
                guard let labelTimeout = remainingBudget(until: deadline, clock: clock) else { break }
                if let label = reader.readLabelText(of: linkedID, timeout: labelTimeout) {
                    let candidate = AccessibilityNameResolver.resolve(
                        title: nil,
                        description: nil,
                        linkedLabel: label,
                        isPasswordField: isPassword
                    )
                    if !candidate.isEmpty {
                        resolvedName = candidate
                        break
                    }
                }
            }
        }

        return Element(
            role: neutralRole,
            name: resolvedName,
            bounds: snap.bounds ?? fallbackBounds,
            focused: snap.focused,
            enabled: snap.enabled
        )
    }

    private static func remainingBudget(until deadline: TimeInterval, clock: @Sendable () -> TimeInterval) -> TimeInterval? {
        let remaining = deadline - clock()
        guard remaining >= minCallTimeout else { return nil }
        return remaining
    }
}

/// Thread-safe registry of CGWindowIDs for FreeSky's click-through windows so
/// `window_at` skips them and sees the real window underneath.
public final class IgnoredWindowRegistry: @unchecked Sendable {
    /// Who has such windows. Each says only which are its own.
    public enum Owner: Hashable, Sendable {
        case drawings, animation
    }

    private let lock = NSLock()
    private var windowIDs: [Owner: Set<UInt32>] = [:]

    public init() {}

    public func set(_ ids: Set<UInt32>, of owner: Owner) {
        lock.withLock { windowIDs[owner] = ids }
    }

    public func snapshot() -> Set<UInt32> {
        lock.withLock { windowIDs.values.reduce(into: []) { $0.formUnion($1) } }
    }
}

/// Snapshot of one on-screen window entry from `CGWindowListCopyWindowInfo`.
public struct DesktopWindowCandidate: Equatable, Sendable {
    public let windowID: UInt32
    public let ownerPID: Int32
    public let ownerName: String
    public let title: String
    public let bounds: Rect
    public let layer: Int
    public let alpha: Double
    public let bundleID: String

    public init(
        windowID: UInt32,
        ownerPID: Int32,
        ownerName: String,
        title: String = "",
        bounds: Rect,
        layer: Int = 0,
        alpha: Double = 1.0,
        bundleID: String = ""
    ) {
        self.windowID = windowID
        self.ownerPID = ownerPID
        self.ownerName = ownerName
        self.title = title
        self.bounds = bounds
        self.layer = layer
        self.alpha = alpha
        self.bundleID = bundleID
    }
}

/// Pure front-to-back window selector for `window_at`.
public enum WindowAtSelector {
    public static let defaultOwnBundleID = "io.github.freesky.FreeSky"

    /// Returns the topmost ordinary window containing `point`, including FreeSky's own panels
    /// and dialogs, while skipping fully transparent windows, desktop elements, system status
    /// bars, and FreeSky's click-through overlay windows.
    public static func selectWindow(
        at point: Point,
        from candidates: [DesktopWindowCandidate],
        ownPID: Int32,
        ownBundleID: String = defaultOwnBundleID,
        ignoredWindowIDs: Set<UInt32> = [],
        resolveAppInfo: (Int32) -> (bundleID: String, appName: String)? = { _ in nil }
    ) -> WindowInfo? {
        for candidate in candidates {
            if ignoredWindowIDs.contains(candidate.windowID) {
                continue
            }
            if candidate.alpha <= 0.0 {
                continue
            }
            guard candidate.bounds.w > 0, candidate.bounds.h > 0, candidate.bounds.contains(point) else {
                continue
            }
            if candidate.layer < 0 {
                continue
            }

            let isOwnProcess = candidate.ownerPID == ownPID
            if !isOwnProcess {
                // Ordinary app windows (0), floating/modal/utility panels (1..<20), and app popup
                // menus (101); skip Dock/MenuBar/StatusBar/ScreenSaver chrome layers.
                let isOrdinaryLayer = (0..<20).contains(candidate.layer) || candidate.layer == 101
                guard isOrdinaryLayer else { continue }
            }

            let resolved = resolveAppInfo(candidate.ownerPID)
            let rawBundleID = nonEmpty(resolved?.bundleID) ?? nonEmpty(candidate.bundleID) ?? ""
            let appName = nonEmpty(resolved?.appName) ?? nonEmpty(candidate.ownerName) ?? ""

            if !isOwnProcess && rawBundleID.isEmpty && candidate.ownerName == "WindowServer" {
                continue
            }

            let appID = isOwnProcess
                ? (rawBundleID.isEmpty ? ownBundleID : rawBundleID)
                : rawBundleID

            return WindowInfo(
                appId: appID,
                appName: appName,
                title: candidate.title,
                bounds: candidate.bounds
            )
        }
        return nil
    }

    private static func nonEmpty(_ text: String?) -> String? {
        guard let trimmed = text?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
            return nil
        }
        return trimmed
    }
}

public protocol AccessibilityBackend: Sendable {
    func activeWindow() async -> WindowInfo?
    func windowAt(_ point: Point) async -> WindowInfo?
    func elementAt(_ point: Point) async -> Element?
    func focusedElement() async -> Element?
    func elements(limit: Int) async -> [Element]
}

/// Hashable, Sendable wrapper around `AXUIElement` using CoreFoundation identity.
private struct AXElementRef: Hashable, @unchecked Sendable {
    let element: AXUIElement

    static func == (lhs: AXElementRef, rhs: AXElementRef) -> Bool {
        CFEqual(lhs.element, rhs.element)
    }

    func hash(into hasher: inout Hasher) {
        hasher.combine(CFHash(element))
    }
}

/// Real macOS `AXNodeReading` adapter using `AXUIElementCopyMultipleAttributeValues` so all
/// standard attributes are retrieved in a single IPC call per node. Compiled here; never invoked in unit tests.
private final class SystemAXNodeReader: AXNodeReading, @unchecked Sendable {
    private static let snapshotAttributeNames: [String] = [
        kAXRoleAttribute,
        kAXSubroleAttribute,
        kAXTitleAttribute,
        kAXDescriptionAttribute,
        "AXPlaceholderValue",
        kAXHelpAttribute,
        kAXPositionAttribute,
        kAXSizeAttribute,
        kAXFocusedAttribute,
        kAXEnabledAttribute,
        kAXParentAttribute,
        kAXTitleUIElementAttribute,
    ]

    private static let labelAttributeNames: [String] = [
        kAXValueAttribute,
        kAXTitleAttribute,
        kAXDescriptionAttribute,
    ]

    /// The application that gets the keys.
    private let keyboardPID: @Sendable () -> Int32?

    let waker = PageWaker()

    init(keyboardPID: @escaping @Sendable () -> Int32?) {
        self.keyboardPID = keyboardPID
    }

    func hitTest(at point: Point, timeout: TimeInterval) -> AXElementRef? {
        let start = ProcessInfo.processInfo.systemUptime
        let systemWide = AXUIElementCreateSystemWide()
        AXUIElementSetMessagingTimeout(systemWide, Float(timeout))
        var hit: AXUIElement?
        let status = AXUIElementCopyElementAtPosition(systemWide, Float(point.x), Float(point.y), &hit)
        guard status == .success, let hit else { return nil }
        return AXElementRef(element: control(in: hit, at: point, until: start + timeout * 0.7))
    }

    func answersFromMemory(_ node: AXElementRef, timeout: TimeInterval) -> Bool {
        var pid: pid_t = 0
        if AXUIElementGetPid(node.element, &pid) == .success, waker.wake(pid) { return true }
        AXUIElementSetMessagingTimeout(node.element, Float(timeout))
        var id: CFTypeRef?
        let status = AXUIElementCopyAttributeValue(node.element, "ChromeAXNodeId" as CFString, &id)
        // No answer in time says nothing about what it is, so do not rely on it either.
        return status == .success || status == .cannotComplete
    }

    /// Of an open or save panel only the panel itself is found, so look for the control in it.
    private func control(in hit: AXUIElement, at point: Point, until deadline: TimeInterval) -> AXUIElement {
        var element = hit
        var depth = 0
        while depth < 16 {
            var role: CFTypeRef?
            AXUIElementCopyAttributeValue(element, kAXRoleAttribute as CFString, &role)
            guard depth > 0 || role as? String == kAXSheetRole else { return hit }
            let children = copyElementArrayAttribute(element, attribute: kAXChildrenAttribute)
            guard ProcessInfo.processInfo.systemUptime < deadline,
                  let child = children.last(where: { bounds(of: $0)?.contains(point) == true }) else {
                return element
            }
            element = child
            depth += 1
        }
        return element
    }

    private func bounds(of element: AXUIElement) -> Rect? {
        let names = [kAXPositionAttribute, kAXSizeAttribute] as CFArray
        var raw: CFArray?
        guard AXUIElementCopyMultipleAttributeValues(element, names, AXCopyMultipleAttributeOptions(rawValue: 0), &raw) == .success,
              let values = raw as? [AnyObject], values.count == 2 else {
            return nil
        }
        return extractBounds(positionValue: values[0], sizeValue: values[1])
    }

    func focusedNode(timeout: TimeInterval) -> AXElementRef? {
        guard let pid = keyboardPID() else { return nil }
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, Float(timeout))
        guard let focused = copyElementAttribute(app, attribute: kAXFocusedUIElementAttribute) else {
            return nil
        }
        return AXElementRef(element: focused)
    }

    func readSnapshot(of node: AXElementRef, timeout: TimeInterval) -> AXNodeSnapshot<AXElementRef>? {
        AXUIElementSetMessagingTimeout(node.element, Float(timeout))
        let names = Self.snapshotAttributeNames as CFArray
        var rawValues: CFArray?
        let status = AXUIElementCopyMultipleAttributeValues(
            node.element,
            names,
            AXCopyMultipleAttributeOptions(rawValue: 0),
            &rawValues
        )
        guard status == .success, let values = rawValues as? [AnyObject], values.count == Self.snapshotAttributeNames.count else {
            return nil
        }

        let role = values[0] as? String
        let subrole = values[1] as? String
        let title = values[2] as? String
        let description = values[3] as? String
        let placeholder = values[4] as? String
        let help = values[5] as? String
        let bounds = extractBounds(positionValue: values[6], sizeValue: values[7])
        let focused = (values[8] as? NSNumber)?.boolValue ?? false
        let enabled = (values[9] as? NSNumber)?.boolValue ?? true
        let parent = extractElement(values[10]).map(AXElementRef.init)
        let titleElement = extractElement(values[11]).map(AXElementRef.init)

        return AXNodeSnapshot(
            id: node,
            role: role,
            subrole: subrole,
            title: title,
            description: description,
            placeholder: placeholder,
            help: help,
            bounds: bounds,
            focused: focused,
            enabled: enabled,
            parentID: parent,
            titleElementID: titleElement
        )
    }

    func readStaticTextValue(of node: AXElementRef, timeout: TimeInterval) -> String? {
        AXUIElementSetMessagingTimeout(node.element, Float(timeout))
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(node.element, kAXValueAttribute as CFString, &value) == .success else {
            return nil
        }
        return value as? String
    }

    func readLabelText(of node: AXElementRef, timeout: TimeInterval) -> String? {
        AXUIElementSetMessagingTimeout(node.element, Float(timeout))
        let names = Self.labelAttributeNames as CFArray
        var rawValues: CFArray?
        let status = AXUIElementCopyMultipleAttributeValues(
            node.element,
            names,
            AXCopyMultipleAttributeOptions(rawValue: 0),
            &rawValues
        )
        guard status == .success, let values = rawValues as? [AnyObject] else { return nil }
        for item in values {
            if let text = item as? String, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                return text
            }
        }
        return nil
    }

    func readLinkedLabelElements(of node: AXElementRef, timeout: TimeInterval) -> [AXElementRef] {
        AXUIElementSetMessagingTimeout(node.element, Float(timeout))
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(node.element, kAXLinkedUIElementsAttribute as CFString, &value) == .success,
              let array = value as? [AXUIElement] else {
            return []
        }
        return array.map(AXElementRef.init)
    }

    func copyElementAttribute(_ ax: AXUIElement, attribute: String) -> AXUIElement? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(ax, attribute as CFString, &value) == .success,
              let cfValue = value else {
            return nil
        }
        return extractElement(cfValue)
    }

    func copyElementArrayAttribute(_ ax: AXUIElement, attribute: String) -> [AXUIElement] {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(ax, attribute as CFString, &value) == .success,
              let array = value as? [AXUIElement] else {
            return []
        }
        return array
    }

    func copyWindowTitleAndBounds(_ window: AXUIElement, timeout: TimeInterval) -> (title: String, bounds: Rect?) {
        AXUIElementSetMessagingTimeout(window, Float(timeout))
        let names = [kAXTitleAttribute, kAXPositionAttribute, kAXSizeAttribute] as CFArray
        var rawValues: CFArray?
        let status = AXUIElementCopyMultipleAttributeValues(
            window,
            names,
            AXCopyMultipleAttributeOptions(rawValue: 0),
            &rawValues
        )
        guard status == .success, let values = rawValues as? [AnyObject], values.count == 3 else {
            return ("", nil)
        }
        let title = values[0] as? String ?? ""
        let bounds = extractBounds(positionValue: values[1], sizeValue: values[2])
        return (title, bounds)
    }

    private func extractElement(_ value: CFTypeRef) -> AXUIElement? {
        guard CFGetTypeID(value) == AXUIElementGetTypeID() else { return nil }
        return (value as! AXUIElement)
    }

    private func extractBounds(positionValue: AnyObject, sizeValue: AnyObject) -> Rect? {
        guard CFGetTypeID(positionValue) == AXValueGetTypeID(),
              CFGetTypeID(sizeValue) == AXValueGetTypeID() else {
            return nil
        }
        let posAX = positionValue as! AXValue
        let sizeAX = sizeValue as! AXValue
        guard AXValueGetType(posAX) == .cgPoint,
              AXValueGetType(sizeAX) == .cgSize else {
            return nil
        }
        var point = CGPoint.zero
        var size = CGSize.zero
        guard AXValueGetValue(posAX, .cgPoint, &point),
              AXValueGetValue(sizeAX, .cgSize, &size) else {
            return nil
        }
        return Rect(x: Double(point.x), y: Double(point.y), w: Double(size.width), h: Double(size.height))
    }
}

/// Which application and which of its windows a question is about.
public enum DesktopQuestions {
    /// On its own desktop the agent never asks about what the user has in front: it would judge its
    /// next step by their window, and type into it.
    public static func application(target: Int32?, frontmost: Int32?, isAway: Bool) -> Int32? {
        isAway ? target : target ?? frontmost
    }

    /// Of an application's windows the one the agent works in on its own desktop, by its place in
    /// `windows`: the focused one, which takes its keys, else the one it has clicked, else any, but only
    /// one that lies there. An application can have windows on both desktops, and the others are the
    /// user's. What is judged for a key is so the window that gets it.
    public static func window(
        among windows: [(id: UInt32?, bounds: Rect?)], focused: Int?, target: UInt32?, on own: AgentDesktopState.Own
    ) -> Int? {
        let there = windows.indices.filter { windows[$0].bounds.map(own.holds) ?? false }
        if let focused, there.contains(focused) { return focused }
        if let target, let clicked = there.first(where: { windows[$0].id == target }) { return clicked }
        return there.first
    }
}

/// Real macOS Accessibility (AXUIElement) implementation. Compiled here; never invoked in unit tests.
///
/// The active window and the focused element are those of the application the agent works in, because
/// the core decides from them whether it may type there. The owner may have another one in front.
public final class SystemAccessibilityBackend: AccessibilityBackend, @unchecked Sendable {
    /// Kept safely below `LOOKUP_TIMEOUT` (50 ms) in `crates/freesky-ffi/src/host.rs`.
    public static let fastLookupBudgetSeconds: TimeInterval = AccessibilityLookup.defaultBudget
    private static let treeTraversalElementTimeoutSeconds: TimeInterval = 0.045
    private static let maxTreeTraversalWallTime: TimeInterval = 2.5
    private static let maxTreeDepth = 16

    private let reader: SystemAXNodeReader
    private let ignoredWindowRegistry: IgnoredWindowRegistry
    private let targets: AgentTargetStore
    private let frontmost: FrontmostTracker
    private let desktop: AgentDesktopState?

    public init(
        ignoredWindowRegistry: IgnoredWindowRegistry,
        targets: AgentTargetStore,
        frontmost: FrontmostTracker,
        desktop: AgentDesktopState? = nil
    ) {
        self.ignoredWindowRegistry = ignoredWindowRegistry
        self.targets = targets
        self.frontmost = frontmost
        self.desktop = desktop
        // The first question to the window server takes long.
        _ = MacAgentInputSystem.owner(at: .zero, ignoring: [])
        reader = SystemAXNodeReader {
            let pid = DesktopQuestions.application(
                target: targets.current?.pid, frontmost: frontmost.frontmostPID, isAway: desktop?.isAway ?? false
            )
            guard let pid else { return nil }
            targets.noteFocus(of: pid)
            return pid
        }
    }

    private var isAway: Bool { desktop?.isAway ?? false }

    private func application() -> pid_t? {
        DesktopQuestions.application(target: targets.current?.pid, frontmost: frontmost.frontmostPID, isAway: isAway)
    }

    /// The window of an application that questions are about. On the user's desktop the one that has
    /// its keyboard, on the agent's own only one that lies there.
    private func workWindow(of app: AXUIElement) -> AXUIElement? {
        let focused = reader.copyElementAttribute(app, attribute: kAXFocusedWindowAttribute)
            ?? reader.copyElementAttribute(app, attribute: kAXMainWindowAttribute)
        guard isAway else { return focused }
        guard let own = desktop?.place else { return nil }
        let windows = reader.copyElementArrayAttribute(app, attribute: kAXWindowsAttribute)
        let known = windows.map { window -> (id: UInt32?, bounds: Rect?) in
            var id: UInt32 = 0
            let found = WindowServer.shared?.windowOfElement(window, &id) == 0 && id != 0
            return (found ? id : nil, reader.copyWindowTitleAndBounds(window, timeout: 0.02).bounds)
        }
        let chosen = DesktopQuestions.window(
            among: known, focused: focused.flatMap { windows.firstIndex(of: $0) },
            target: targets.current?.windowID, on: own
        )
        return chosen.map { windows[$0] }
    }

    private func keyboardApp() -> (pid: pid_t, bundleID: String, name: String)? {
        guard let pid = application() else { return nil }
        targets.noteWindow(of: pid)
        let app = NSRunningApplication(processIdentifier: pid)
        return (pid, app?.bundleIdentifier ?? "", app?.localizedName ?? "")
    }

    public func activeWindow() async -> WindowInfo? {
        guard AXIsProcessTrusted() else { return nil }
        let deadline = ProcessInfo.processInfo.systemUptime + Self.fastLookupBudgetSeconds

        guard let frontApp = keyboardApp() else { return nil }
        // Asked before every step, so a page has long been awake when it is clicked.
        // Not here, because the title of the window counts for safety and has little time.
        let waker = reader.waker
        DispatchQueue.global(qos: .userInitiated).async { waker.wake(frontApp.pid) }

        let remaining1 = deadline - ProcessInfo.processInfo.systemUptime
        guard remaining1 >= AccessibilityLookup.minCallTimeout else {
            return WindowInfo(appId: frontApp.bundleID, appName: frontApp.name, title: "", bounds: nil)
        }

        let appElement = AXUIElementCreateApplication(frontApp.pid)
        AXUIElementSetMessagingTimeout(appElement, Float(remaining1))

        guard let windowElement = workWindow(of: appElement) else {
            // Whose it is stays said, also if it has no window on the agent's desktop or did not
            // answer in time: an excluded application is known by that.
            return WindowInfo(appId: frontApp.bundleID, appName: frontApp.name, title: "", bounds: nil)
        }

        let remaining2 = deadline - ProcessInfo.processInfo.systemUptime
        guard remaining2 >= AccessibilityLookup.minCallTimeout else {
            return WindowInfo(appId: frontApp.bundleID, appName: frontApp.name, title: "", bounds: nil)
        }
        let (title, bounds) = reader.copyWindowTitleAndBounds(windowElement, timeout: remaining2)
        return WindowInfo(appId: frontApp.bundleID, appName: frontApp.name, title: title, bounds: bounds)
    }

    public func windowAt(_ point: Point) async -> WindowInfo? {
        let deadline = ProcessInfo.processInfo.systemUptime + Self.fastLookupBudgetSeconds
        targets.note(nil, under: point)
        // Beyond its own display, and on that display's menu bar, there is nothing for the agent.
        if isAway, desktop?.place?.work.contains(point) != true { return nil }
        guard let rawList = CGWindowListCopyWindowInfo(
            [.optionOnScreenOnly, .excludeDesktopElements],
            kCGNullWindowID
        ) as? [[String: Any]] else {
            return nil
        }

        let candidates: [DesktopWindowCandidate] = rawList.compactMap { entry in
            guard let boundsDict = entry[kCGWindowBounds as String] as? NSDictionary,
                  let cgRect = CGRect(dictionaryRepresentation: boundsDict),
                  let windowNumber = entry[kCGWindowNumber as String] as? NSNumber,
                  let ownerPID = entry[kCGWindowOwnerPID as String] as? NSNumber else {
                return nil
            }
            let ownerName = entry[kCGWindowOwnerName as String] as? String ?? ""
            let title = entry[kCGWindowName as String] as? String ?? ""
            let layer = (entry[kCGWindowLayer as String] as? NSNumber)?.intValue ?? 0
            let alpha = (entry[kCGWindowAlpha as String] as? NSNumber)?.doubleValue ?? 1.0
            let rect = Rect(
                x: Double(cgRect.origin.x),
                y: Double(cgRect.origin.y),
                w: Double(cgRect.size.width),
                h: Double(cgRect.size.height)
            )
            return DesktopWindowCandidate(
                windowID: windowNumber.uint32Value,
                ownerPID: ownerPID.int32Value,
                ownerName: ownerName,
                title: title,
                bounds: rect,
                layer: layer,
                alpha: alpha
            )
        }

        let ownPID = ProcessInfo.processInfo.processIdentifier
        if WindowServer.shared != nil {
            // The same answer that a click at this point will get.
            let hit = MacAgentInputSystem.owner(at: point, ignoring: ignoredWindowRegistry.snapshot())
            guard let hit else { return nil }
            let app = NSRunningApplication(processIdentifier: hit.pid)
            let window = candidates.first { $0.windowID == hit.windowID }
            if isAway, window.flatMap({ desktop?.place?.holds($0.bounds) }) != true { return nil }
            // The core does not wait longer, and what it did not hear it did not judge.
            guard ProcessInfo.processInfo.systemUptime < deadline else { return nil }
            targets.note(hit, under: point)
            return WindowInfo(
                appId: app?.bundleIdentifier ?? "",
                appName: app?.localizedName ?? window?.ownerName ?? "",
                title: window?.title ?? "",
                bounds: window?.bounds
            )
        }
        let ownBundleID = Bundle.main.bundleIdentifier ?? WindowAtSelector.defaultOwnBundleID
        let ignored = ignoredWindowRegistry.snapshot()

        return WindowAtSelector.selectWindow(
            at: point,
            from: candidates,
            ownPID: ownPID,
            ownBundleID: ownBundleID,
            ignoredWindowIDs: ignored,
            resolveAppInfo: { pid in
                guard let app = NSRunningApplication(processIdentifier: pid) else { return nil }
                return (bundleID: app.bundleIdentifier ?? "", appName: app.localizedName ?? "")
            }
        )
    }

    public func elementAt(_ point: Point) async -> Element? {
        guard AXIsProcessTrusted() else { return nil }
        if isAway, desktop?.place?.work.contains(point) != true { return nil }
        return AccessibilityLookup.elementAt(point, reader: reader, budget: Self.fastLookupBudgetSeconds)
    }

    public func focusedElement() async -> Element? {
        guard AXIsProcessTrusted() else { return nil }
        if isAway, !focusIsOnOwnDesktop() { return nil }
        return AccessibilityLookup.focusedElement(reader: reader, budget: Self.fastLookupBudgetSeconds)
    }

    /// The focus of an application can be in a window that the user has on their desktop. What the
    /// agent would type is then not judged by it, and does not go there either.
    private func focusIsOnOwnDesktop() -> Bool {
        guard let own = desktop?.place, let pid = application() else { return false }
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 0.02)
        guard let focused = reader.copyElementAttribute(app, attribute: kAXFocusedUIElementAttribute),
              let window = reader.copyElementAttribute(focused, attribute: kAXWindowAttribute) else {
            return false
        }
        return reader.copyWindowTitleAndBounds(window, timeout: 0.02).bounds.map(own.holds) ?? false
    }

    public func elements(limit: Int) async -> [Element] {
        guard limit > 0, AXIsProcessTrusted() else { return [] }
        guard let pid = application() else { return [] }

        let appElement = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(appElement, Float(Self.treeTraversalElementTimeoutSeconds))
        guard let root = workWindow(of: appElement) else { return [] }

        let deadline = ProcessInfo.processInfo.systemUptime + Self.maxTreeTraversalWallTime
        var collected: [Element] = []
        var queue: [(element: AXUIElement, depth: Int)] = [(root, 0)]
        var head = 0

        while head < queue.count, collected.count < limit {
            let now = ProcessInfo.processInfo.systemUptime
            if now >= deadline {
                break
            }
            let (current, depth) = queue[head]
            head += 1
            let stepTimeout = min(Self.treeTraversalElementTimeoutSeconds, max(0.005, deadline - now))

            if depth > 0,
               let snap = reader.readSnapshot(of: AXElementRef(element: current), timeout: stepTimeout) {
                let nodeDeadline = min(deadline, ProcessInfo.processInfo.systemUptime + stepTimeout)
                let mapped = AccessibilityLookup.buildElement(
                    from: snap,
                    reader: reader,
                    deadline: nodeDeadline,
                    clock: { ProcessInfo.processInfo.systemUptime },
                    fallbackName: nil
                )
                let isVisible = mapped.bounds.map { $0.w > 0 && $0.h > 0 } ?? false
                if isVisible && AccessibilityRoleMapper.isActionableRole(mapped.role) {
                    collected.append(mapped)
                    if collected.count >= limit {
                        break
                    }
                }
            }

            guard depth < Self.maxTreeDepth else { continue }
            AXUIElementSetMessagingTimeout(current, Float(stepTimeout))
            for child in reader.copyElementArrayAttribute(current, attribute: kAXChildrenAttribute) {
                queue.append((child, depth + 1))
            }
        }

        return collected
    }
}
