import AppKit
import SwiftUI
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

/// Never on a screen, and it leaves nothing in the settings of whoever runs the tests.
private final class UnseenWindow: OutsideWindow {
    override func center() {}
    override func setFrameAutosaveName(_ name: NSWindow.FrameAutosaveName) -> Bool { false }
}

/// For tests that use a window as its owner does, far away from every screen.
@MainActor
extension XCTestCase {
    func settle() { RunLoop.main.run(until: Date().addingTimeInterval(0.15)) }

    private func putOutside(_ window: NSWindow) {
        window.alphaValue = 0
        window.ignoresMouseEvents = true
        window.setFrameOrigin(NSPoint(x: -6000, y: -6000))
        window.orderFrontRegardless()
        XCTAssertFalse(NSScreen.screens.contains { $0.frame.intersects(window.frame) })
    }

    /// As the app does it.
    func open(_ vm: AppViewModel) throws -> (SettingsWindowController, () -> NSWindow) {
        let controller = SettingsWindowController(viewModel: vm, tracker: OwnWindowTracker { _ in })
        let window = UnseenWindow()
        controller.newWindow = { window }
        controller.bringForward = { [weak self] in self?.putOutside($0) }
        controller.show()
        settle()
        return (controller, { window })
    }

    /// A window with nothing but this in it.
    func show(_ view: some View, in window: NSWindow? = nil) -> NSWindow {
        let window = window ?? UnseenWindow()
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: view)
        window.setContentSize(window.contentView?.fittingSize ?? .zero)
        putOutside(window)
        settle()
        return window
    }

    func all<Control: NSView>(_: Control.Type, in view: NSView?) -> [Control] {
        guard let view else { return [] }
        return ((view as? Control).map { [$0] } ?? []) + view.subviews.flatMap { all(Control.self, in: $0) }
    }

    /// As with VoiceOver on: SwiftUI tells nothing before somebody like that is there.
    func withVoiceOver(_ test: () throws -> Void) rethrows {
        func tell(isThere: Bool) {
            let set = NSSelectorFromString("accessibilitySetValue:forAttribute:")
            _ = NSApplication.shared.perform(set, with: isThere as NSNumber, with: "AXEnhancedUserInterface")
        }
        tell(isThere: true)
        defer { tell(isThere: false) }
        try test()
    }

    /// By name, as what SwiftUI has there does not say that it follows the protocol.
    /// The rows of a sidebar do not know these names, and are left out.
    func elements(_ role: NSAccessibility.Role, in element: NSObject?) -> [NSObject] {
        guard let element, element.responds(to: NSSelectorFromString("accessibilityRole")) else { return [] }
        let isOne = element.value(forKey: "accessibilityRole") as? String == role.rawValue
        let below = element.value(forKey: "accessibilityChildren") as? [NSObject] ?? []
        return (isOne ? [element] : []) + below.flatMap { elements(role, in: $0) }
    }

    /// What VoiceOver says of them: `accessibilityValue` for texts, `accessibilityLabel` for the rest.
    func told(_ role: NSAccessibility.Role, _ name: String, in window: NSWindow) -> [String] {
        elements(role, in: window.contentView).map { $0.value(forKey: name) as? String ?? "" }
    }

    func anyField(_ example: String, in window: NSWindow) -> NSTextField? {
        all(NSTextField.self, in: window.contentView).first {
            $0.placeholderString == example || $0.placeholderAttributedString?.string == example
        }
    }

    func field(_ example: String, in window: NSWindow) throws -> NSTextField {
        try XCTUnwrap(anyField(example, in: window))
    }

    func field(_ signal: Signal, in window: NSWindow) throws -> NSTextField {
        try field(Strings.Telemetry.example(signal), in: window)
    }

    @discardableResult
    func write(_ text: String, into field: NSTextField, of window: NSWindow) throws -> NSTextView {
        XCTAssertTrue(window.makeFirstResponder(field))
        settle()
        let editor = try XCTUnwrap(field.currentEditor() as? NSTextView)
        editor.insertText(text, replacementRange: editor.selectedRange())
        settle()
        return editor
    }

    func click(_ window: NSWindow, at place: NSPoint) throws {
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            window.sendEvent(try XCTUnwrap(NSEvent.mouseEvent(
                with: type, location: place, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1
            )))
        }
        settle()
    }
}
