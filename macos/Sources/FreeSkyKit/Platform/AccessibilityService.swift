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
        case "AXRow", "AXCell":
            return "item"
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

    public static func isActionableRole(_ neutralRole: String) -> Bool {
        switch neutralRole {
        case "button", "text_field", "text_area", "password_field", "search_field",
             "link", "menu_item", "checkbox", "radio_button", "switch", "slider",
             "combo_box", "tab", "disclosure", "item":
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

public protocol AccessibilityBackend: Sendable {
    func activeWindow() async -> WindowInfo?
    func elementAt(_ point: Point) async -> Element?
    func focusedElement() async -> Element?
    func elements(limit: Int) async -> [Element]
}

/// Real macOS Accessibility (AXUIElement) implementation. Compiled here; never invoked in unit tests.
public final class SystemAccessibilityBackend: AccessibilityBackend, @unchecked Sendable {
    /// Kept safely below `LOOKUP_TIMEOUT` (50 ms) in `crates/freesky-ffi/src/host.rs`.
    public static let fastLookupTimeoutSeconds: Float = 0.035
    private static let treeTraversalElementTimeoutSeconds: Float = 0.05
    private static let maxTreeTraversalWallTime: TimeInterval = 2.5
    private static let maxTreeDepth = 16

    public init() {}

    public func activeWindow() async -> WindowInfo? {
        guard AXIsProcessTrusted() else { return nil }
        let frontApp = await MainActor.run { () -> (pid: pid_t, bundleID: String, name: String)? in
            guard let app = NSWorkspace.shared.frontmostApplication else { return nil }
            return (
                pid: app.processIdentifier,
                bundleID: app.bundleIdentifier ?? "",
                name: app.localizedName ?? ""
            )
        }
        guard let frontApp else { return nil }

        let appElement = AXUIElementCreateApplication(frontApp.pid)
        AXUIElementSetMessagingTimeout(appElement, Self.fastLookupTimeoutSeconds)

        let windowElement: AXUIElement? =
            copyElementAttribute(appElement, attribute: kAXFocusedWindowAttribute)
            ?? copyElementAttribute(appElement, attribute: kAXMainWindowAttribute)

        guard let windowElement else {
            return WindowInfo(appId: frontApp.bundleID, appName: frontApp.name, title: "", bounds: nil)
        }
        AXUIElementSetMessagingTimeout(windowElement, Self.fastLookupTimeoutSeconds)
        let title = copyStringAttribute(windowElement, attribute: kAXTitleAttribute) ?? ""
        let bounds = copyBounds(windowElement)
        return WindowInfo(appId: frontApp.bundleID, appName: frontApp.name, title: title, bounds: bounds)
    }

    public func elementAt(_ point: Point) async -> Element? {
        guard AXIsProcessTrusted() else { return nil }
        let systemWide = AXUIElementCreateSystemWide()
        AXUIElementSetMessagingTimeout(systemWide, Self.fastLookupTimeoutSeconds)

        var hit: AXUIElement?
        let status = AXUIElementCopyElementAtPosition(systemWide, Float(point.x), Float(point.y), &hit)
        guard status == .success, let hit else { return nil }
        AXUIElementSetMessagingTimeout(hit, Self.fastLookupTimeoutSeconds)
        return buildElement(hit, timeout: Self.fastLookupTimeoutSeconds)
    }

    public func focusedElement() async -> Element? {
        guard AXIsProcessTrusted() else { return nil }
        let systemWide = AXUIElementCreateSystemWide()
        AXUIElementSetMessagingTimeout(systemWide, Self.fastLookupTimeoutSeconds)
        guard let focused = copyElementAttribute(systemWide, attribute: kAXFocusedUIElementAttribute) else {
            return nil
        }
        AXUIElementSetMessagingTimeout(focused, Self.fastLookupTimeoutSeconds)
        return buildElement(focused, timeout: Self.fastLookupTimeoutSeconds)
    }

    public func elements(limit: Int) async -> [Element] {
        guard limit > 0, AXIsProcessTrusted() else { return [] }
        let frontPID = await MainActor.run { NSWorkspace.shared.frontmostApplication?.processIdentifier }
        guard let frontPID else { return [] }

        let appElement = AXUIElementCreateApplication(frontPID)
        AXUIElementSetMessagingTimeout(appElement, Self.treeTraversalElementTimeoutSeconds)
        guard let root = copyElementAttribute(appElement, attribute: kAXFocusedWindowAttribute)
            ?? copyElementAttribute(appElement, attribute: kAXMainWindowAttribute) else {
            return []
        }

        let deadline = ProcessInfo.processInfo.systemUptime + Self.maxTreeTraversalWallTime
        var collected: [Element] = []
        var queue: [(element: AXUIElement, depth: Int)] = [(root, 0)]
        var head = 0

        while head < queue.count, collected.count < limit {
            if ProcessInfo.processInfo.systemUptime >= deadline {
                break
            }
            let (current, depth) = queue[head]
            head += 1
            AXUIElementSetMessagingTimeout(current, Self.treeTraversalElementTimeoutSeconds)

            if depth > 0, let mapped = buildElement(current, timeout: Self.treeTraversalElementTimeoutSeconds) {
                let isVisible = mapped.bounds.map { $0.w > 0 && $0.h > 0 } ?? false
                if isVisible && AccessibilityRoleMapper.isActionableRole(mapped.role) {
                    collected.append(mapped)
                    if collected.count >= limit {
                        break
                    }
                }
            }

            guard depth < Self.maxTreeDepth else { continue }
            for child in copyElementArrayAttribute(current, attribute: kAXChildrenAttribute) {
                queue.append((child, depth + 1))
            }
        }

        return collected
    }

    private func buildElement(_ ax: AXUIElement, timeout: Float) -> Element? {
        let rawRole = copyStringAttribute(ax, attribute: kAXRoleAttribute)
        let rawSubrole = copyStringAttribute(ax, attribute: kAXSubroleAttribute)
        let neutralRole = AccessibilityRoleMapper.map(role: rawRole, subrole: rawSubrole)
        let isPassword = neutralRole == "password_field"

        let title = copyStringAttribute(ax, attribute: kAXTitleAttribute)
        let description = copyStringAttribute(ax, attribute: kAXDescriptionAttribute)
        let linkedLabel = copyLinkedLabel(ax, timeout: timeout)
        let placeholder = copyStringAttribute(ax, attribute: "AXPlaceholderValue")
        let help = copyStringAttribute(ax, attribute: kAXHelpAttribute)

        // Never inspect kAXValueAttribute on password fields so secrets are never read.
        let staticValue: String? = (!isPassword && neutralRole == "text")
            ? copyStringAttribute(ax, attribute: kAXValueAttribute)
            : nil

        let name = AccessibilityNameResolver.resolve(
            title: title,
            description: description,
            linkedLabel: linkedLabel,
            placeholder: placeholder,
            help: help,
            staticValue: staticValue,
            isPasswordField: isPassword
        )

        let bounds = copyBounds(ax)
        let focused = copyBoolAttribute(ax, attribute: kAXFocusedAttribute) ?? false
        let enabled = copyBoolAttribute(ax, attribute: kAXEnabledAttribute) ?? true

        return Element(
            role: neutralRole,
            name: name,
            bounds: bounds,
            focused: focused,
            enabled: enabled
        )
    }

    private func copyLinkedLabel(_ ax: AXUIElement, timeout: Float) -> String? {
        if let labelElement = copyElementAttribute(ax, attribute: kAXTitleUIElementAttribute) {
            AXUIElementSetMessagingTimeout(labelElement, timeout)
            if let text = readableLabelText(from: labelElement) {
                return text
            }
        }
        for linked in copyElementArrayAttribute(ax, attribute: kAXLinkedUIElementsAttribute) {
            AXUIElementSetMessagingTimeout(linked, timeout)
            if let text = readableLabelText(from: linked) {
                return text
            }
        }
        return nil
    }

    private func readableLabelText(from element: AXUIElement) -> String? {
        if let text = copyStringAttribute(element, attribute: kAXValueAttribute)
            ?? copyStringAttribute(element, attribute: kAXTitleAttribute)
            ?? copyStringAttribute(element, attribute: kAXDescriptionAttribute),
           !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return text
        }
        return nil
    }

    private func copyStringAttribute(_ ax: AXUIElement, attribute: String) -> String? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(ax, attribute as CFString, &value) == .success else {
            return nil
        }
        return value as? String
    }

    private func copyBoolAttribute(_ ax: AXUIElement, attribute: String) -> Bool? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(ax, attribute as CFString, &value) == .success else {
            return nil
        }
        return (value as? NSNumber)?.boolValue
    }

    private func copyElementAttribute(_ ax: AXUIElement, attribute: String) -> AXUIElement? {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(ax, attribute as CFString, &value) == .success,
              let cfValue = value,
              CFGetTypeID(cfValue) == AXUIElementGetTypeID() else {
            return nil
        }
        return (cfValue as! AXUIElement)
    }

    private func copyElementArrayAttribute(_ ax: AXUIElement, attribute: String) -> [AXUIElement] {
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(ax, attribute as CFString, &value) == .success,
              let array = value as? [AXUIElement] else {
            return []
        }
        return array
    }

    private func copyBounds(_ ax: AXUIElement) -> Rect? {
        var posRef: CFTypeRef?
        var sizeRef: CFTypeRef?
        guard AXUIElementCopyAttributeValue(ax, kAXPositionAttribute as CFString, &posRef) == .success,
              AXUIElementCopyAttributeValue(ax, kAXSizeAttribute as CFString, &sizeRef) == .success,
              let posVal = posRef,
              let sizeVal = sizeRef,
              CFGetTypeID(posVal) == AXValueGetTypeID(),
              CFGetTypeID(sizeVal) == AXValueGetTypeID() else {
            return nil
        }
        var point = CGPoint.zero
        var size = CGSize.zero
        guard AXValueGetValue(posVal as! AXValue, .cgPoint, &point),
              AXValueGetValue(sizeVal as! AXValue, .cgSize, &size) else {
            return nil
        }
        return Rect(x: Double(point.x), y: Double(point.y), w: Double(size.width), h: Double(size.height))
    }
}
