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
        case "text_field", "text_area", "password_field", "search_field", "slider", "incrementor":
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
    public let selected: Bool
    public let expanded: Bool?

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
        titleElementID: NodeID? = nil,
        selected: Bool = false,
        expanded: Bool? = nil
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
        self.selected = selected
        self.expanded = expanded
    }
}

/// Value read from a non-password Accessibility control.
public enum AXNodeValue: Equatable, Hashable, Sendable {
    case string(String)
    case number(Double)
    case bool(Bool)
}

/// Resolves human-readable control states (`Element.state`) for text-first listings.
/// Password fields never expose their contents.
public enum AccessibilityStateResolver {
    public static func needsValueRead(neutralRole: String, rawRole: String?) -> Bool {
        guard neutralRole != "password_field" else { return false }
        switch neutralRole {
        case "text_field", "text_area", "search_field", "combo_box", "spin_button",
             "checkbox", "switch", "radio_button", "slider", "disclosure":
            return true
        case "button":
            return rawRole == "AXPopUpButton"
        default:
            return false
        }
    }

    public static func resolve(
        neutralRole: String,
        rawRole: String?,
        resolvedName: String,
        value: AXNodeValue?,
        selected: Bool,
        expanded: Bool?
    ) -> String? {
        guard neutralRole != "password_field" else { return nil }

        switch neutralRole {
        case "text_field", "text_area", "search_field", "combo_box", "spin_button":
            let limit = neutralRole == "text_area" ? 2000 : 120
            switch value {
            case .string(let text):
                return formatText(text, limit: limit)
            case .number(let number):
                return "\"\(formatNumber(number))\""
            case .bool(let flag):
                return flag ? "\"true\"" : "\"false\""
            case nil:
                return nil
            }
        case "checkbox", "switch":
            switch value {
            case .bool(let flag):
                return flag ? "on" : "off"
            case .number(let number):
                if number == 0 { return "off" }
                if number == 1 { return "on" }
                return "mixed"
            case .string(let text):
                let lower = text.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
                if lower == "1" || lower == "true" || lower == "on" { return "on" }
                if lower == "0" || lower == "false" || lower == "off" { return "off" }
                return nil
            case nil:
                return nil
            }
        case "radio_button":
            switch value {
            case .bool(let flag):
                return flag ? "on" : "off"
            case .number(let number):
                return number != 0 ? "on" : "off"
            case .string, nil:
                return selected ? "on" : nil
            }
        case "disclosure":
            if let expanded {
                return expanded ? "open" : "closed"
            }
            if case .number(let number) = value {
                return number != 0 ? "open" : "closed"
            }
            if case .bool(let flag) = value {
                return flag ? "open" : "closed"
            }
            return nil
        case "slider":
            switch value {
            case .number(let number):
                return formatNumber(number)
            case .string(let text):
                let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
                return trimmed.isEmpty ? nil : trimmed
            case .bool, nil:
                return nil
            }
        case "button":
            // macOS pop-up buttons report the selected item in AXValue.
            if rawRole == "AXPopUpButton", case .string(let text) = value {
                let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
                if !trimmed.isEmpty && trimmed != resolvedName {
                    return formatText(trimmed, limit: 120)
                }
            }
            if let expanded {
                return expanded ? "open" : nil
            }
            return selected ? "selected" : nil
        case "tab", "row", "list_item", "tree_item", "menu_item", "cell":
            if selected { return "selected" }
            if let expanded { return expanded ? "open" : "closed" }
            return nil
        default:
            if selected { return "selected" }
            if let expanded { return expanded ? "open" : "closed" }
            return nil
        }
    }

    private static func formatText(_ text: String, limit: Int) -> String {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty { return "empty" }
        if trimmed.count <= limit { return "\"\(trimmed)\"" }
        return "\"\(trimmed.prefix(limit))\""
    }

    private static func formatNumber(_ value: Double) -> String {
        if value.isFinite, value.rounded() == value, abs(value) < 1e15 {
            return String(Int64(value))
        }
        return String(format: "%.2g", value)
    }
}

/// Snapshot of a scrollbar used to detect scrollable content above or below virtualized views.
public struct ScrollBarSnapshot: Equatable, Sendable {
    public let isVertical: Bool
    public let enabled: Bool
    public let value: Double?
    public let barBounds: Rect?
    public let thumbBounds: Rect?

    public init(
        isVertical: Bool,
        enabled: Bool = true,
        value: Double? = nil,
        barBounds: Rect? = nil,
        thumbBounds: Rect? = nil
    ) {
        self.isVertical = isVertical
        self.enabled = enabled
        self.value = value
        self.barBounds = barBounds
        self.thumbBounds = thumbBounds
    }

    public var scrollHints: (above: Bool, below: Bool) {
        guard isVertical, enabled, let value else { return (false, false) }
        if let barBounds, let thumbBounds, barBounds.h > 0, thumbBounds.h >= barBounds.h - 4.0 {
            return (false, false)
        }
        return (above: value > 0.01, below: value < 0.99)
    }
}

/// Verifies and aligns Accessibility coordinates with CoreGraphics global logical points
/// (origin at top-left of the primary display, Y down).
public enum CoordinateAlignment {
    /// macOS Accessibility normally shares CoreGraphics global logical points, giving `(0, 0)`.
    /// If an app reports window-local `(0, 0)` bounds matching the CG window size at a non-zero
    /// screen position, translates child bounds by `(cg.x, cg.y)`.
    public static func offset(axWindow: Rect?, cgWindow: Rect?) -> Point {
        guard let ax = axWindow, let cg = cgWindow else { return .zero }
        let sameSize = abs(ax.w - cg.w) <= 2.0 && abs(ax.h - cg.h) <= 2.0
        let axLooksWindowLocal = abs(ax.x) <= 1.0 && abs(ax.y) <= 1.0
        let cgIsOffset = abs(cg.x) > 2.0 || abs(cg.y) > 2.0
        if sameSize && axLooksWindowLocal && cgIsOffset {
            return Point(x: cg.x, y: cg.y)
        }
        return .zero
    }

    public static func translate(_ rect: Rect, by offset: Point) -> Rect {
        guard offset.x != 0 || offset.y != 0 else { return rect }
        return Rect(x: rect.x + offset.x, y: rect.y + offset.y, w: rect.w, h: rect.h)
    }

    public static func intersect(_ a: Rect, _ b: Rect) -> Rect? {
        let minX = max(a.x, b.x)
        let minY = max(a.y, b.y)
        let maxX = min(a.x + a.w, b.x + b.w)
        let maxY = min(a.y + a.h, b.y + b.h)
        let w = maxX - minX
        let h = maxY - minY
        guard w > 0, h > 0 else { return nil }
        return Rect(x: minX, y: minY, w: w, h: h)
    }
}

/// Extends `AXNodeReading` with child traversal, control value reads, and scrollbar inspection
/// for full-window tree collection.
public protocol AXTreeReading: AXNodeReading {
    func readChildren(of node: NodeID, timeout: TimeInterval) -> [NodeID]
    func readControlValue(of node: NodeID, timeout: TimeInterval) -> AXNodeValue?
    func readScrollBarInfo(of node: NodeID, timeout: TimeInterval) -> ScrollBarSnapshot?
}

/// Walks one window's Accessibility tree, clipping coordinates to enclosing scroll/web viewports,
/// collecting control states and text/headings, and emitting scroll-beyond hints.
public enum AccessibilityTreeCollector {
    public static let defaultMaxDepth = 28
    public static let defaultElementTimeout: TimeInterval = 0.045

    public static func collect<R: AXTreeReading>(
        root: R.NodeID,
        windowBounds: Rect?,
        coordinateOffset: Point = .zero,
        limit: Int,
        reader: R,
        budget: TimeInterval = 2.5,
        maxDepth: Int = defaultMaxDepth,
        elementTimeout: TimeInterval = defaultElementTimeout,
        clock: @Sendable () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }
    ) -> [Element] {
        guard limit > 0 else { return [] }
        let deadline = clock() + budget
        var collected: [Element] = []
        var visited: Set<R.NodeID> = [root]
        var queue: [(node: R.NodeID, depth: Int, clip: Rect?)] = [(root, 0, windowBounds)]
        var head = 0
        var goesOnAbove = false
        var goesOnBelow = false

        while head < queue.count, collected.count < limit {
            let now = clock()
            if now >= deadline { break }
            let (current, depth, clip) = queue[head]
            head += 1
            let stepTimeout = min(elementTimeout, max(0.005, deadline - now))

            var childClip = clip
            var shouldDescend = depth < maxDepth

            if depth > 0 {
                guard let snap = reader.readSnapshot(of: current, timeout: stepTimeout) else {
                    continue
                }
                let neutralRole = AccessibilityRoleMapper.map(role: snap.role, subrole: snap.subrole)
                let rawBounds = snap.bounds.map { CoordinateAlignment.translate($0, by: coordinateOffset) }

                if neutralRole == "scrollbar" {
                    let remaining = deadline - clock()
                    if remaining >= AccessibilityLookup.minCallTimeout,
                       let bar = reader.readScrollBarInfo(of: current, timeout: min(stepTimeout, remaining)) {
                        let hints = bar.scrollHints
                        goesOnAbove = goesOnAbove || hints.above
                        goesOnBelow = goesOnBelow || hints.below
                    }
                    continue
                }

                // Floating popups and menus may extend outside their parent's scroll clip.
                if isFloatingContainer(neutralRole) {
                    if let rawBounds, rawBounds.w > 0, rawBounds.h > 0 {
                        childClip = rawBounds
                    }
                } else if let clip, let rawBounds, rawBounds.w > 0, rawBounds.h > 0 {
                    // Check whether content extends above or below the visible viewport.
                    if neutralRole != "menu_item", rawBounds.w >= 2.0, rawBounds.h >= 2.0, overlapsHorizontally(rawBounds, clip) {
                        if rawBounds.y + rawBounds.h > clip.y + clip.h + 4.0 {
                            goesOnBelow = true
                        }
                        if rawBounds.y < clip.y - 4.0 {
                            goesOnAbove = true
                        }
                    }

                    guard let visible = CoordinateAlignment.intersect(clip, rawBounds) else {
                        // Entire subtree is scrolled out of view; no need to descend.
                        continue
                    }

                    if isClippingContainer(neutralRole) {
                        childClip = visible
                    }
                } else if isClippingContainer(neutralRole), let rawBounds, rawBounds.w > 0, rawBounds.h > 0 {
                    childClip = rawBounds
                }

                let isActionable = AccessibilityRoleMapper.isActionableRole(neutralRole)
                let isTextNode = neutralRole == "heading" || neutralRole == "text"
                if (isActionable || isTextNode), let rawBounds, rawBounds.w >= 2.0, rawBounds.h >= 2.0 {
                    let visibleBounds = clip.flatMap { CoordinateAlignment.intersect($0, rawBounds) } ?? rawBounds
                    if visibleBounds.w >= 2.0 && visibleBounds.h >= 2.0 {
                        let nodeDeadline = min(deadline, clock() + stepTimeout)
                        var element = AccessibilityLookup.buildElement(
                            from: snap,
                            reader: reader,
                            deadline: nodeDeadline,
                            clock: clock,
                            fallbackName: nil
                        )
                        // Recover labels wrapped inside unnamed buttons/links/tabs/toggles (common in browsers).
                        if element.name.isEmpty && isActionable && neutralRole != "password_field" && isLeafControl(neutralRole) {
                            if let childText = resolveChildLabel(
                                of: current,
                                maxLevels: 2,
                                reader: reader,
                                deadline: nodeDeadline,
                                clock: clock
                            ) {
                                element.name = childText
                            }
                        }

                        if isActionable || !element.name.isEmpty {
                            var value: AXNodeValue?
                            if AccessibilityStateResolver.needsValueRead(neutralRole: neutralRole, rawRole: snap.role) {
                                let remaining = min(deadline, nodeDeadline) - clock()
                                if remaining >= AccessibilityLookup.minCallTimeout {
                                    value = reader.readControlValue(of: current, timeout: remaining)
                                }
                            }
                            element.bounds = visibleBounds
                            element.state = AccessibilityStateResolver.resolve(
                                neutralRole: neutralRole,
                                rawRole: snap.role,
                                resolvedName: element.name,
                                value: value,
                                selected: snap.selected,
                                expanded: snap.expanded
                            )
                            collected.append(element)
                        }
                    }
                }

                if isLeafControl(neutralRole) || neutralRole == "text" || neutralRole == "image" {
                    shouldDescend = false
                }
            }

            guard shouldDescend, collected.count < limit else { continue }
            let remaining = deadline - clock()
            guard remaining >= AccessibilityLookup.minCallTimeout else { break }
            for child in reader.readChildren(of: current, timeout: min(stepTimeout, remaining)) {
                if visited.insert(child).inserted {
                    queue.append((child, depth + 1, childClip))
                }
            }
        }

        if !collected.isEmpty {
            if goesOnAbove {
                collected.append(Element(role: "label", name: Element.goesOnAbove, bounds: nil, focused: false, enabled: true))
            }
            if goesOnBelow {
                collected.append(Element(role: "label", name: Element.goesOnBelow, bounds: nil, focused: false, enabled: true))
            }
        }

        return collected
    }

    private static func isClippingContainer(_ role: String) -> Bool {
        switch role {
        case "scroll_area", "web_area", "table", "list", "outline":
            return true
        default:
            return false
        }
    }

    private static func isFloatingContainer(_ role: String) -> Bool {
        switch role {
        case "menu", "popover", "dialog", "sheet":
            return true
        default:
            return false
        }
    }

    private static func isLeafControl(_ role: String) -> Bool {
        switch role {
        case "button", "link", "checkbox", "radio_button", "switch", "slider",
             "text_field", "text_area", "search_field", "password_field",
             "spin_button", "incrementor", "disclosure", "tab", "menu_item":
            return true
        default:
            return false
        }
    }

    private static func overlapsHorizontally(_ a: Rect, _ b: Rect) -> Bool {
        a.x < b.x + b.w && a.x + a.w > b.x
    }

    private static func resolveChildLabel<R: AXTreeReading>(
        of node: R.NodeID,
        maxLevels: Int,
        reader: R,
        deadline: TimeInterval,
        clock: @Sendable () -> TimeInterval
    ) -> String? {
        guard maxLevels > 0 else { return nil }
        let remaining = deadline - clock()
        guard remaining >= AccessibilityLookup.minCallTimeout else { return nil }

        var parts: [String] = []
        for child in reader.readChildren(of: node, timeout: remaining) {
            let stepRemaining = deadline - clock()
            guard stepRemaining >= AccessibilityLookup.minCallTimeout,
                  let snap = reader.readSnapshot(of: child, timeout: stepRemaining) else {
                break
            }
            let role = AccessibilityRoleMapper.map(role: snap.role, subrole: snap.subrole)
            guard role != "password_field" else { continue }
            var name = AccessibilityNameResolver.resolve(
                title: snap.title,
                description: snap.description,
                linkedLabel: nil,
                placeholder: snap.placeholder,
                help: snap.help
            )
            if name.isEmpty && role == "text" {
                let textRemaining = deadline - clock()
                if textRemaining >= AccessibilityLookup.minCallTimeout,
                   let value = reader.readStaticTextValue(of: child, timeout: textRemaining) {
                    name = value.trimmingCharacters(in: .whitespacesAndNewlines)
                }
            }
            if !name.isEmpty {
                parts.append(name)
            } else if maxLevels > 1,
                      let nested = resolveChildLabel(
                          of: child,
                          maxLevels: maxLevels - 1,
                          reader: reader,
                          deadline: deadline,
                          clock: clock
                      ) {
                parts.append(nested)
            }
        }
        let joined = parts.joined(separator: " ").trimmingCharacters(in: .whitespacesAndNewlines)
        return joined.isEmpty ? nil : joined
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
    public static let defaultOwnBundleID = "dev.freesky.FreeSky"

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

/// Visible window chosen by `VisibleWindowsSelector` for `Platform::in_sight`.
public struct SelectedVisibleWindow: Equatable, Sendable {
    public let windowID: UInt32
    public let ownerPID: Int32
    public let info: WindowInfo
    public let isActive: Bool

    public init(windowID: UInt32, ownerPID: Int32, info: WindowInfo, isActive: Bool) {
        self.windowID = windowID
        self.ownerPID = ownerPID
        self.info = info
        self.isActive = isActive
    }
}

/// Pure front-to-back selector of visible desktop windows for `Platform::in_sight`.
public enum VisibleWindowsSelector {
    public static let defaultMaxWindows = 4
    public static let minWindowSize = 20.0

    public static func select(
        from candidates: [DesktopWindowCandidate],
        activePID: Int32?,
        activeWindowID: UInt32? = nil,
        ownPID: Int32,
        ignoredWindowIDs: Set<UInt32> = [],
        maxWindows: Int = defaultMaxWindows,
        resolveAppInfo: (Int32) -> (bundleID: String, appName: String)? = { _ in nil }
    ) -> [SelectedVisibleWindow] {
        guard maxWindows > 0 else { return [] }
        var selected: [SelectedVisibleWindow] = []
        var opaqueCoverers: [Rect] = []
        var sawActivePID = false

        for candidate in candidates {
            if ignoredWindowIDs.contains(candidate.windowID) || candidate.ownerPID == ownPID {
                continue
            }
            if candidate.alpha <= 0.0 {
                continue
            }
            guard candidate.bounds.w >= minWindowSize, candidate.bounds.h >= minWindowSize else {
                continue
            }
            guard (0..<20).contains(candidate.layer) else {
                continue
            }

            let resolved = resolveAppInfo(candidate.ownerPID)
            let bundleID = nonEmpty(resolved?.bundleID) ?? nonEmpty(candidate.bundleID) ?? ""
            let appName = nonEmpty(resolved?.appName) ?? nonEmpty(candidate.ownerName) ?? ""
            if bundleID.isEmpty && candidate.ownerName == "WindowServer" {
                continue
            }

            let isActive: Bool
            if let activeWindowID {
                isActive = candidate.windowID == activeWindowID
            } else if activePID != nil && candidate.ownerPID == activePID && !sawActivePID {
                isActive = true
                sawActivePID = true
            } else {
                isActive = false
            }

            // Skip background windows completely covered by an earlier opaque window.
            if !isActive && opaqueCoverers.contains(where: { covers($0, candidate.bounds) }) {
                continue
            }

            if candidate.alpha >= 0.99 {
                opaqueCoverers.append(candidate.bounds)
            }

            selected.append(SelectedVisibleWindow(
                windowID: candidate.windowID,
                ownerPID: candidate.ownerPID,
                info: WindowInfo(
                    appId: bundleID,
                    appName: appName,
                    title: candidate.title,
                    bounds: candidate.bounds
                ),
                isActive: isActive
            ))
        }

        let active = selected.filter(\.isActive)
        let others = selected.filter { !$0.isActive }
        return Array((active + others).prefix(maxWindows))
    }

    private static func covers(_ outer: Rect, _ inner: Rect) -> Bool {
        outer.x <= inner.x + 1.0
            && outer.y <= inner.y + 1.0
            && outer.x + outer.w >= inner.x + inner.w - 1.0
            && outer.y + outer.h >= inner.y + inner.h - 1.0
    }

    private static func nonEmpty(_ text: String?) -> String? {
        guard let trimmed = text?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
            return nil
        }
        return trimmed
    }
}

/// Summary of an `AXWindow` used to match CoreGraphics windows to Accessibility subtrees.
public struct AXWindowDescriptor<NodeID: Hashable & Sendable>: Equatable, Sendable {
    public let id: NodeID
    public let windowID: UInt32?
    public let title: String
    public let bounds: Rect?

    public init(id: NodeID, windowID: UInt32? = nil, title: String = "", bounds: Rect? = nil) {
        self.id = id
        self.windowID = windowID
        self.title = title
        self.bounds = bounds
    }
}

/// Matches a visible CoreGraphics window to its corresponding `AXWindow` node.
public enum AXWindowMatcher {
    public static func match<NodeID: Hashable & Sendable>(
        targetWindowID: UInt32,
        targetTitle: String,
        targetBounds: Rect,
        among windows: [AXWindowDescriptor<NodeID>]
    ) -> AXWindowDescriptor<NodeID>? {
        if let exact = windows.first(where: { $0.windowID == targetWindowID }) {
            return exact
        }
        let boundsMatch = windows
            .compactMap { win -> (AXWindowDescriptor<NodeID>, Double)? in
                guard let b = win.bounds else { return nil }
                let dx = abs(b.x - targetBounds.x)
                let dy = abs(b.y - targetBounds.y)
                let dw = abs(b.w - targetBounds.w)
                let dh = abs(b.h - targetBounds.h)
                guard dx <= 4.0, dy <= 4.0, dw <= 4.0, dh <= 4.0 else { return nil }
                return (win, dx + dy + dw + dh)
            }
            .min(by: { $0.1 < $1.1 })?.0
        if let boundsMatch {
            return boundsMatch
        }
        let trimmedTitle = targetTitle.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedTitle.isEmpty,
           let titled = windows.first(where: { $0.title.trimmingCharacters(in: .whitespacesAndNewlines) == trimmedTitle }) {
            return titled
        }
        if windows.count == 1 {
            return windows[0]
        }
        return nil
    }
}

public protocol AccessibilityBackend: Sendable {
    func activeWindow() async -> WindowInfo?
    func windowAt(_ point: Point) async -> WindowInfo?
    func elementAt(_ point: Point) async -> Element?
    func focusedElement() async -> Element?
    func elements(limit: Int) async -> [Element]
    func inSight(limit: Int) async -> [WindowInSight]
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

/// Real macOS `AXTreeReading` adapter using `AXUIElementCopyMultipleAttributeValues` so all
/// standard attributes are retrieved in a single IPC call per node. Compiled here; never invoked in unit tests.
private final class SystemAXNodeReader: AXTreeReading, @unchecked Sendable {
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
        kAXSelectedAttribute,
        kAXExpandedAttribute,
        "AXDisclosing",
    ]

    private static let labelAttributeNames: [String] = [
        kAXValueAttribute,
        kAXTitleAttribute,
        kAXDescriptionAttribute,
    ]

    /// The application that gets the keys.
    private let keyboardPID: @Sendable () -> Int32?

    let waker = PageWaker()

    /// Asked instead of the whole system what lies at a point: an application answers for its own
    /// windows, whatever of another one lies over them.
    private let hitApplication: (@Sendable () -> Int32?)?
    /// A menu there that the system does not find.
    private let veiledMenu: @Sendable (Point) -> VeiledMenu

    init(
        keyboardPID: @escaping @Sendable () -> Int32?, hitApplication: (@Sendable () -> Int32?)? = nil,
        veiledMenu: @escaping @Sendable (Point) -> VeiledMenu = { _ in .none }
    ) {
        self.keyboardPID = keyboardPID
        self.hitApplication = hitApplication
        self.veiledMenu = veiledMenu
    }

    func hitTest(at point: Point, timeout: TimeInterval) -> AXElementRef? {
        let start = ProcessInfo.processInfo.systemUptime
        switch veiledMenu(point) {
        case .none: break
        case .unclear: return nil
        case .entry(let entry, _): return AXElementRef(element: entry)
        }
        let systemWide = hitApplication.map { AXUIElementCreateApplication($0() ?? -1) } ?? AXUIElementCreateSystemWide()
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
        let selected = (values[12] as? NSNumber)?.boolValue ?? false
        let expanded = (values[13] as? NSNumber)?.boolValue ?? (values[14] as? NSNumber)?.boolValue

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
            titleElementID: titleElement,
            selected: selected,
            expanded: expanded
        )
    }

    func readChildren(of node: AXElementRef, timeout: TimeInterval) -> [AXElementRef] {
        AXUIElementSetMessagingTimeout(node.element, Float(timeout))
        return copyElementArrayAttribute(node.element, attribute: kAXChildrenAttribute).map(AXElementRef.init)
    }

    func readControlValue(of node: AXElementRef, timeout: TimeInterval) -> AXNodeValue? {
        AXUIElementSetMessagingTimeout(node.element, Float(timeout))
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(node.element, kAXValueAttribute as CFString, &value) == .success,
              let cfValue = value else {
            return nil
        }
        if let text = cfValue as? String {
            return .string(text)
        }
        if CFGetTypeID(cfValue) == CFBooleanGetTypeID(), let number = cfValue as? NSNumber {
            return .bool(number.boolValue)
        }
        if let number = cfValue as? NSNumber {
            return .number(number.doubleValue)
        }
        return nil
    }

    func readScrollBarInfo(of node: AXElementRef, timeout: TimeInterval) -> ScrollBarSnapshot? {
        AXUIElementSetMessagingTimeout(node.element, Float(timeout))
        let names = [
            kAXOrientationAttribute,
            kAXEnabledAttribute,
            kAXValueAttribute,
            kAXPositionAttribute,
            kAXSizeAttribute,
            kAXChildrenAttribute,
        ] as CFArray
        var rawValues: CFArray?
        let status = AXUIElementCopyMultipleAttributeValues(
            node.element,
            names,
            AXCopyMultipleAttributeOptions(rawValue: 0),
            &rawValues
        )
        guard status == .success, let values = rawValues as? [AnyObject], values.count == 6 else {
            return nil
        }
        let orientation = values[0] as? String
        let enabled = (values[1] as? NSNumber)?.boolValue ?? true
        let value = (values[2] as? NSNumber)?.doubleValue
        let barBounds = extractBounds(positionValue: values[3], sizeValue: values[4])
        let isVertical: Bool
        if orientation == "AXVerticalOrientation" {
            isVertical = true
        } else if orientation == "AXHorizontalOrientation" {
            isVertical = false
        } else {
            isVertical = barBounds.map { $0.h > $0.w } ?? false
        }

        var thumbBounds: Rect?
        if let children = values[5] as? [AXUIElement] {
            for child in children {
                AXUIElementSetMessagingTimeout(child, Float(timeout))
                var role: CFTypeRef?
                if AXUIElementCopyAttributeValue(child, kAXRoleAttribute as CFString, &role) == .success,
                   (role as? String) == kAXValueIndicatorRole {
                    thumbBounds = bounds(of: child)
                    break
                }
            }
        }
        return ScrollBarSnapshot(
            isVertical: isVertical,
            enabled: enabled,
            value: value,
            barBounds: barBounds,
            thumbBounds: thumbBounds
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

/// Real macOS Accessibility (AXUIElement) implementation. Compiled here; never invoked in unit tests.
///
/// The active window and the focused element are those of the application the agent works in, because
/// the core decides from them whether it may type there. The owner may have another one in front.
public final class SystemAccessibilityBackend: AccessibilityBackend, @unchecked Sendable {
    /// Kept safely below `LOOKUP_TIMEOUT` (50 ms) in `crates/freesky-ffi/src/host.rs`.
    public static let fastLookupBudgetSeconds: TimeInterval = AccessibilityLookup.defaultBudget
    private static let treeTraversalElementTimeoutSeconds: TimeInterval = AccessibilityTreeCollector.defaultElementTimeout
    private static let maxTreeTraversalWallTime: TimeInterval = 2.5
    private static let maxTreeDepth = AccessibilityTreeCollector.defaultMaxDepth
    private static let wakeSettleNanoseconds: UInt64 = 120_000_000

    private let reader: SystemAXNodeReader
    private let ignoredWindowRegistry: IgnoredWindowRegistry
    private let targets: AgentTargetStore
    private let frontmost: FrontmostTracker

    public init(
        ignoredWindowRegistry: IgnoredWindowRegistry,
        targets: AgentTargetStore,
        frontmost: FrontmostTracker
    ) {
        self.ignoredWindowRegistry = ignoredWindowRegistry
        self.targets = targets
        self.frontmost = frontmost
        // The first question to the window server takes long.
        _ = MacAgentInputSystem.owner(at: .zero, ignoring: [])
        reader = SystemAXNodeReader(
            keyboardPID: {
                guard let pid = targets.current?.pid ?? frontmost.frontmostPID else { return nil }
                targets.noteFocus(of: pid)
                return pid
            },
            veiledMenu: { MacAgentInputSystem.veiledMenu(at: $0, ignoring: ignoredWindowRegistry.snapshot()) }
        )
    }

    private func keyboardApp() -> (pid: pid_t, bundleID: String, name: String)? {
        guard let pid = targets.current?.pid ?? frontmost.frontmostPID else { return nil }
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

        let windowElement: AXUIElement? =
            reader.copyElementAttribute(appElement, attribute: kAXFocusedWindowAttribute)
            ?? reader.copyElementAttribute(appElement, attribute: kAXMainWindowAttribute)

        guard let windowElement else {
            return WindowInfo(appId: frontApp.bundleID, appName: frontApp.name, title: "", bounds: nil)
        }

        let remaining2 = deadline - ProcessInfo.processInfo.systemUptime
        guard remaining2 >= AccessibilityLookup.minCallTimeout else {
            return WindowInfo(appId: frontApp.bundleID, appName: frontApp.name, title: "", bounds: nil)
        }
        let (title, bounds) = reader.copyWindowTitleAndBounds(windowElement, timeout: remaining2)
        return WindowInfo(appId: frontApp.bundleID, appName: frontApp.name, title: title, bounds: bounds)
    }

    private static func listOnScreenCandidates() -> [DesktopWindowCandidate] {
        guard let rawList = CGWindowListCopyWindowInfo(
            [.optionOnScreenOnly, .excludeDesktopElements],
            kCGNullWindowID
        ) as? [[String: Any]] else {
            return []
        }

        return rawList.compactMap { entry in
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
    }

    private static func windowID(of element: AXUIElement) -> UInt32? {
        guard let server = WindowServer.shared else { return nil }
        var id: UInt32 = 0
        return server.windowOfElement(element, &id) == 0 && id != 0 ? id : nil
    }

    public func windowAt(_ point: Point) async -> WindowInfo? {
        let deadline = ProcessInfo.processInfo.systemUptime + Self.fastLookupBudgetSeconds
        targets.note(nil, under: point)
        let candidates = Self.listOnScreenCandidates()
        guard !candidates.isEmpty else { return nil }

        let ownPID = ProcessInfo.processInfo.processIdentifier
        if WindowServer.shared != nil {
            // The same answer that a click at this point will get.
            let hit = MacAgentInputSystem.owner(at: point, ignoring: ignoredWindowRegistry.snapshot())
            guard let hit else { return nil }
            let app = NSRunningApplication(processIdentifier: hit.pid)
            let window = candidates.first { $0.windowID == hit.windowID }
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
        return AccessibilityLookup.elementAt(point, reader: reader, budget: Self.fastLookupBudgetSeconds)
    }

    /// The control of one application at a point, whatever lies over its window there.
    public func element(at point: Point, in pid: Int32) async -> Element? {
        guard AXIsProcessTrusted() else { return nil }
        let reader = SystemAXNodeReader(keyboardPID: { pid }, hitApplication: { pid })
        return AccessibilityLookup.elementAt(point, reader: reader, budget: Self.fastLookupBudgetSeconds)
    }

    public func focusedElement() async -> Element? {
        guard AXIsProcessTrusted() else { return nil }
        return AccessibilityLookup.focusedElement(reader: reader, budget: Self.fastLookupBudgetSeconds)
    }

    public func elements(limit: Int) async -> [Element] {
        guard limit > 0, AXIsProcessTrusted() else { return [] }
        guard let pid = targets.current?.pid ?? frontmost.frontmostPID else { return [] }

        if reader.waker.wake(pid) {
            try? await Task.sleep(nanoseconds: Self.wakeSettleNanoseconds)
        }

        let appElement = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(appElement, Float(Self.treeTraversalElementTimeoutSeconds))
        guard let root = reader.copyElementAttribute(appElement, attribute: kAXFocusedWindowAttribute)
            ?? reader.copyElementAttribute(appElement, attribute: kAXMainWindowAttribute) else {
            return []
        }

        let (_, axBounds) = reader.copyWindowTitleAndBounds(root, timeout: Self.treeTraversalElementTimeoutSeconds)
        let cgBounds: Rect? = Self.windowID(of: root).flatMap { id in
            Self.listOnScreenCandidates().first(where: { $0.windowID == id })?.bounds
        }
        let offset = CoordinateAlignment.offset(axWindow: axBounds, cgWindow: cgBounds)
        let clipBounds = cgBounds ?? axBounds.map { CoordinateAlignment.translate($0, by: offset) }

        return AccessibilityTreeCollector.collect(
            root: AXElementRef(element: root),
            windowBounds: clipBounds,
            coordinateOffset: offset,
            limit: limit,
            reader: reader,
            budget: Self.maxTreeTraversalWallTime,
            maxDepth: Self.maxTreeDepth,
            elementTimeout: Self.treeTraversalElementTimeoutSeconds
        )
    }

    public func inSight(limit: Int) async -> [WindowInSight] {
        guard limit > 0, AXIsProcessTrusted() else { return [] }
        let candidates = Self.listOnScreenCandidates()
        guard !candidates.isEmpty else { return [] }

        let activePID = targets.current?.pid ?? frontmost.frontmostPID
        let activeWindowID: UInt32? = activePID.flatMap { pid in
            let app = AXUIElementCreateApplication(pid)
            AXUIElementSetMessagingTimeout(app, Float(Self.fastLookupBudgetSeconds))
            let focused = reader.copyElementAttribute(app, attribute: kAXFocusedWindowAttribute)
                ?? reader.copyElementAttribute(app, attribute: kAXMainWindowAttribute)
            return focused.flatMap(Self.windowID(of:))
        }

        let selected = VisibleWindowsSelector.select(
            from: candidates,
            activePID: activePID,
            activeWindowID: activeWindowID,
            ownPID: ProcessInfo.processInfo.processIdentifier,
            ignoredWindowIDs: ignoredWindowRegistry.snapshot(),
            resolveAppInfo: { pid in
                guard let app = NSRunningApplication(processIdentifier: pid) else { return nil }
                return (bundleID: app.bundleIdentifier ?? "", appName: app.localizedName ?? "")
            }
        )
        guard !selected.isEmpty else { return [] }

        // Wake every visible Chromium/Electron app before traversing so web areas are populated.
        var wokeAny = false
        for pid in Set(selected.map(\.ownerPID)) {
            if reader.waker.wake(pid) {
                wokeAny = true
            }
        }
        if wokeAny {
            try? await Task.sleep(nanoseconds: Self.wakeSettleNanoseconds)
        }

        let deadline = ProcessInfo.processInfo.systemUptime + Self.maxTreeTraversalWallTime
        var cachedAXWindows: [Int32: [AXWindowDescriptor<AXElementRef>]] = [:]
        var result: [WindowInSight] = []

        for window in selected {
            let remaining = deadline - ProcessInfo.processInfo.systemUptime
            if remaining < AccessibilityLookup.minCallTimeout {
                result.append(WindowInSight(window: window.info, elements: []))
                continue
            }

            let axWindows: [AXWindowDescriptor<AXElementRef>]
            if let cached = cachedAXWindows[window.ownerPID] {
                axWindows = cached
            } else {
                let fetched = fetchAXWindows(for: window.ownerPID, timeout: min(Self.treeTraversalElementTimeoutSeconds, remaining))
                cachedAXWindows[window.ownerPID] = fetched
                axWindows = fetched
            }

            var info = window.info
            guard let cgBounds = info.bounds,
                  let matched = AXWindowMatcher.match(
                      targetWindowID: window.windowID,
                      targetTitle: info.title,
                      targetBounds: cgBounds,
                      among: axWindows
                  ) else {
                result.append(WindowInSight(window: info, elements: []))
                continue
            }

            // CGWindowName is often empty without Screen Recording; fill from AXWindow title.
            if info.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !matched.title.isEmpty {
                info.title = matched.title
            }

            let offset = CoordinateAlignment.offset(axWindow: matched.bounds, cgWindow: cgBounds)
            let treeBudget = max(0, deadline - ProcessInfo.processInfo.systemUptime)
            let elements = AccessibilityTreeCollector.collect(
                root: matched.id,
                windowBounds: cgBounds,
                coordinateOffset: offset,
                limit: limit,
                reader: reader,
                budget: treeBudget,
                maxDepth: Self.maxTreeDepth,
                elementTimeout: Self.treeTraversalElementTimeoutSeconds
            )
            result.append(WindowInSight(window: info, elements: elements))
        }

        return result
    }

    private func fetchAXWindows(for pid: Int32, timeout: TimeInterval) -> [AXWindowDescriptor<AXElementRef>] {
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, Float(timeout))
        var rawWindows = reader.copyElementArrayAttribute(app, attribute: kAXWindowsAttribute)
        if rawWindows.isEmpty {
            if let focused = reader.copyElementAttribute(app, attribute: kAXFocusedWindowAttribute)
                ?? reader.copyElementAttribute(app, attribute: kAXMainWindowAttribute) {
                rawWindows = [focused]
            }
        }
        return rawWindows.map { element in
            let (title, bounds) = reader.copyWindowTitleAndBounds(element, timeout: timeout)
            return AXWindowDescriptor(
                id: AXElementRef(element: element),
                windowID: Self.windowID(of: element),
                title: title,
                bounds: bounds
            )
        }
    }
}
