import ApplicationServices
import CoreGraphics
import Foundation

/// A menu that an application draws itself, in a window that lets every click through until the real
/// pointer rests on it. Telegram does so: its menu lies in a window as large as the display, and what
/// the window server finds at an entry is the chat below. A click there would go through the menu, so
/// the entry is found and pressed through Accessibility.
enum VeiledMenu {
    /// No such menu is open there.
    case none
    case entry(AXUIElement, of: MacAgentInputSystem.ListedWindow)
    /// A menu is open but has no entry at the place, or the application did not say in time. Whoever
    /// clicks now clicks through it.
    case unclear

    /// From menus up to the savers of the screen. Above are the pointer and the shield of a locked display.
    private static let layers = 101..<1500
    /// Leaves the lookups of the core, which have 45 ms, the time to read the entry.
    private static let limit: TimeInterval = 0.025

    /// `below` is what the window server found at the place. Nearly always nothing lies above it that
    /// could be a menu, and then no application is asked.
    static func find(at place: CGPoint, above below: (id: UInt32, pid: Int32), ignoring ignored: Set<UInt32>) -> VeiledMenu {
        let own = ProcessInfo.processInfo.processIdentifier
        let windows = MacAgentInputSystem.list(.optionOnScreenAboveWindow, relativeTo: below.id).filter {
            layers.contains($0.layer) && $0.alpha > 0 && $0.pid != own && !ignored.contains($0.id) && $0.bounds.contains(place)
        }
        guard !windows.isEmpty, AXIsProcessTrusted() else { return .none }
        let deadline = ProcessInfo.processInfo.systemUptime + limit
        for window in windows {
            let (entry, isMenu) = search(window, at: place, until: deadline)
            if let entry { return .entry(entry, of: window) }
            // What other applications lay over the screen, such as a dimmer, must not hold up everything.
            if window.pid == below.pid, isMenu || ProcessInfo.processInfo.systemUptime >= deadline { return .unclear }
        }
        return .none
    }

    private static func search(
        _ window: MacAgentInputSystem.ListedWindow, at place: CGPoint, until deadline: TimeInterval
    ) -> (entry: AXUIElement?, isMenu: Bool) {
        guard let server = WindowServer.shared else { return (nil, false) }
        let app = AXUIElementCreateApplication(window.pid)
        var steps = [kAXWindowsAttribute, kAXChildrenAttribute].flatMap { children(of: app, $0, until: deadline) }.filter {
            var id: UInt32 = 0
            return server.windowOfElement($0, &id) == 0 && id == window.id
        }
        var isMenu = false
        // The deepest first, and of two that overlap the one drawn last.
        while let element = steps.popLast(), ProcessInfo.processInfo.systemUptime < deadline {
            let role = MacAgentInputSystem.copy(element, kAXRoleAttribute) as? String
            isMenu = isMenu || role == kAXMenuRole || role == kAXMenuItemRole
            // A group may say nothing about its size, or have none.
            let frame = MacAgentInputSystem.frame(of: element).flatMap { $0.isEmpty ? nil : $0 }
            if role == kAXMenuItemRole {
                if frame?.contains(place) == true { return (element, true) }
            } else if frame?.contains(place) ?? true {
                steps += children(of: element, kAXChildrenAttribute, until: deadline)
            }
        }
        return (nil, isMenu)
    }

    private static func children(of element: AXUIElement, _ attribute: String, until deadline: TimeInterval) -> [AXUIElement] {
        let left = deadline - ProcessInfo.processInfo.systemUptime
        guard left > 0.001 else { return [] }
        AXUIElementSetMessagingTimeout(element, Float(left))
        let found = MacAgentInputSystem.copy(element, attribute) as? [AXUIElement] ?? []
        // Each is asked for its role and its place next, and would wait for seconds by itself.
        for child in found { AXUIElementSetMessagingTimeout(child, Float(left)) }
        return found
    }
}
