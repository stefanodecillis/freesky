import AppKit
import SwiftUI
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

/// A click counts wherever a button seems to be, not only on its text.
@MainActor
final class ButtonAreaTests: XCTestCase {
    func testAButtonReactsBesideItsText() {
        final class Count { var clicks = 0 }
        let count = Count()
        let size = CGSize(width: 200, height: 40)
        let window = Self.window(size: size, showing: Button { count.clicks += 1 } label: {
            Text("OK").frame(width: size.width, height: size.height)
        }
        .buttonStyle(.area))
        defer { window.orderOut(nil) }

        for place in [CGPoint(x: 3, y: 3), CGPoint(x: 197, y: 37), CGPoint(x: 40, y: 20), CGPoint(x: 100, y: 20)] {
            Self.click(at: place, in: window)
        }
        XCTAssertEqual(count.clicks, 4)
    }

    /// `.plain` reacts only where something is drawn. Nobody should reach for it again.
    func testNoButtonReactsOnlyOnItsText() throws {
        let sources = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("Sources")
        let files = FileManager.default.enumerator(at: sources, includingPropertiesForKeys: nil)?.allObjects ?? []
        let swift = files.compactMap { $0 as? URL }.filter { $0.pathExtension == "swift" }
        XCTAssertGreaterThan(swift.count, 20)
        for file in swift {
            let text = try String(contentsOf: file, encoding: .utf8)
            XCTAssertFalse(text.contains("buttonStyle(.plain)"), file.lastPathComponent)
        }
    }

    static func window(size: CGSize, showing view: some View) -> NSWindow {
        let window = NSWindow(
            contentRect: CGRect(origin: CGPoint(x: -4000, y: -4000), size: size), styleMask: [.borderless],
            backing: .buffered, defer: false
        )
        window.isReleasedWhenClosed = false
        let hosting = FirstClickHostingView(rootView: view.frame(width: size.width, height: size.height))
        hosting.frame = CGRect(origin: .zero, size: size)
        window.contentView = hosting
        // A button in a window that is not shown does not react at all.
        window.orderFrontRegardless()
        hosting.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        return window
    }

    /// From the lower left corner.
    static func click(at place: CGPoint, in window: NSWindow) {
        let events = [NSEvent.EventType.leftMouseDown, .leftMouseUp].enumerated().compactMap { number, type in
            NSEvent.mouseEvent(
                with: type, location: place, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, eventNumber: number, clickCount: 1, pressure: 1
            )
        }
        guard events.count == 2 else { return XCTFail("There is no such click") }
        // Text that can be selected does not come back from the first before it has seen the second, so that has to be
        // waiting already, as with a real mouse.
        NSApplication.shared.postEvent(events[1], atStart: false)
        window.sendEvent(events[0])
        let up = NSApplication.shared.nextEvent(
            matching: .leftMouseUp, until: Date().addingTimeInterval(0.02), inMode: .default, dequeue: true
        )
        if let up { window.sendEvent(up) }
        RunLoop.main.run(until: Date().addingTimeInterval(0.02))
    }
}

private final class FirstClickHostingView<Content: View>: NSHostingView<Content> {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}
