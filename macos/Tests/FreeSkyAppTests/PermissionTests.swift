import AppKit
import SwiftUI
import UniformTypeIdentifiers
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

@MainActor
final class PermissionTests: XCTestCase {
    private let app = URL(fileURLWithPath: "/System/Applications/Calculator.app")
    private let asked: [Permission] = [.screenCapture, .accessibility, .microphone]
    private var settings: Rect?
    private var ways: [String] = []

    // MARK: Rows

    /// They were beside the first line, and so above the middle. It is the page that puts them there.
    func testWhatIsOnTheRightIsHalfwayUp() throws {
        for status in [PermissionStatus.notDetermined, .denied, .granted] {
            let vm = AppViewModel(core: DemoCore())
            for permission in asked { vm.apply(.permission(permission: permission, status: status)) }
            vm.selectedSettingsSection = .privacy
            try checkRows(of: show(FirstRunView(viewModel: vm, initialStep: .permissions)), "setup, \(status)", status)
            try checkRows(of: show(SettingsView(viewModel: vm).frame(width: 820, height: 640)), "settings, \(status)", status)
        }
    }

    private func checkRows(of window: NSWindow, _ page: String, _ status: PermissionStatus) throws {
        defer { window.orderOut(nil) }
        try withVoiceOver {
            let texts = elements(.staticText, in: window.contentView)
            func text(_ words: String) -> [CGRect] {
                texts.filter { $0.value(forKey: "accessibilityValue") as? String == words }.map(frame(of:))
            }
            // The pages have other buttons as well. These say what they allow.
            let titles = asked.map(Strings.Permissions.title)
            let buttons = elements(.button, in: window.contentView).filter { button in
                let label = button.value(forKey: "accessibilityLabel") as? String ?? ""
                return titles.contains { label.hasSuffix(": \($0)") }
            }
            let right = status == .granted ? text(Strings.Permissions.granted) : buttons.map(frame(of:))
            XCTAssertEqual(right.count, asked.count, page)
            for (permission, control) in zip(asked, right.sorted { $0.midY > $1.midY }) {
                let title = try XCTUnwrap(text(Strings.Permissions.title(permission)).first)
                let detail = try XCTUnwrap(text(Strings.Permissions.detail(permission)).first)
                XCTAssertEqual(control.midY, title.union(detail).midY, accuracy: 1.5, "\(page), \(permission)")
            }
        }
    }

    /// Three times "Allow" would say nothing to somebody who does not see the row.
    func testEveryButtonSaysWhatItAllows() {
        let vm = AppViewModel(core: DemoCore())
        for permission in asked { vm.apply(.permission(permission: permission, status: .notDetermined)) }
        withVoiceOver {
            let window = show(VStack { ForEach(asked, id: \.self) { PermissionRow(viewModel: vm, permission: $0) } })
            defer { window.orderOut(nil) }
            XCTAssertEqual(
                told(.button, "accessibilityLabel", in: window),
                ["Allow: Screen Recording", "Allow: Accessibility", "Allow: Microphone"]
            )
        }
    }

    // MARK: Coming back

    /// macOS quits an application that has just got Screen Recording, and left FreeSky away in the middle of the setup.
    func testItComesBackIfSystemSettingsMakesItQuit() {
        let delegate = AppDelegate()
        delegate.reopen = { [unowned self] in ways.append("reopen") }
        delegate.isEndedBySystemSettings = { false }
        XCTAssertEqual(delegate.applicationShouldTerminate(NSApplication.shared), .terminateNow)
        XCTAssertEqual(ways, [], "The owner wants it to go")
        delegate.isEndedBySystemSettings = { true }
        XCTAssertEqual(delegate.applicationShouldTerminate(NSApplication.shared), .terminateNow)
        XCTAssertEqual(ways, ["reopen"])
        delegate.reopen = { throw CocoaError(.fileNoSuchFile) }
        XCTAssertEqual(delegate.applicationShouldTerminate(NSApplication.shared), .terminateNow, "It has to go anyway")
    }

    func testItIsStartedOnlyWhenTheOldOneIsGone() throws {
        let old = Process()
        old.executableURL = URL(fileURLWithPath: "/bin/sleep")
        old.arguments = ["30"]
        try old.run()
        // Whatever starts it leaves this file, whose name is one that a shell could take apart.
        let started = FileManager.default.temporaryDirectory.appendingPathComponent("Free Sky $(\(UUID().uuidString)).app")
        defer { try? FileManager.default.removeItem(at: started) }
        try Reopening.begin(started, after: old.processIdentifier, with: "/usr/bin/touch")
        RunLoop.main.run(until: Date().addingTimeInterval(0.6))
        XCTAssertFalse(FileManager.default.fileExists(atPath: started.path), "macOS would only bring the old one forward")
        old.terminate()
        let end = Date().addingTimeInterval(5)
        while !FileManager.default.fileExists(atPath: started.path), Date() < end {
            RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        }
        XCTAssertTrue(FileManager.default.fileExists(atPath: started.path))
    }

    // MARK: The guide beside System Settings

    private func makeGuide(app: URL? = nil) -> (PermissionGuideController, AppViewModel, () -> NSWindow?) {
        let vm = AppViewModel(core: DemoCore())
        let guide = PermissionGuideController(viewModel: vm, tracker: OwnWindowTracker { _ in }, app: app ?? self.app)
        var window: NSWindow?
        guide.settingsWindow = { [unowned self] in settings }
        guide.newWindow = {
            let new = OutsideWindow(contentRect: .zero, styleMask: [.borderless], backing: .buffered, defer: false)
            new.alphaValue = 0
            new.ignoresMouseEvents = true
            window = new
            return new
        }
        guide.onBack = { [unowned self] in ways.append("back") }
        vm.onPermissionWanted = { [weak guide] in guide?.begin($0) }
        return (guide, vm, { window })
    }

    private let place = Rect(x: 200, y: 100, w: 700, h: 500)

    func testItIsThereOnlyWhileSystemSettingsIsInFront() {
        let (guide, vm, _) = makeGuide()
        settings = place
        guide.follow()
        XCTAssertFalse(guide.isShown, "Nobody has asked for a permission")

        settings = nil
        vm.requestPermission(.screenCapture)
        guide.follow()
        XCTAssertFalse(guide.isShown, "macOS may still be asking")
        settings = place
        guide.follow()
        XCTAssertTrue(guide.isShown)
        settings = nil
        guide.follow()
        XCTAssertFalse(guide.isShown, "It would lie over something else")
        settings = place
        guide.follow()
        XCTAssertTrue(guide.isShown)
        guide.end()
        XCTAssertNil(guide.follow())
        XCTAssertFalse(guide.isShown)

        vm.openPermissionSettings(.accessibility)
        guide.follow()
        XCTAssertTrue(guide.isShown, "Whichever button leads there")
        guide.end()
    }

    func testItComesOnlyWhereThereIsSomethingToDrag() {
        settings = place
        let (guide, vm, _) = makeGuide()
        vm.requestPermission(.microphone)
        guide.follow()
        XCTAssertFalse(guide.isShown, "macOS has no such list for the microphone")

        let (unbundled, other, _) = makeGuide(app: URL(fileURLWithPath: "/usr/bin/true"))
        other.requestPermission(.screenCapture)
        unbundled.follow()
        XCTAssertFalse(unbundled.isShown)
    }

    func testItSaysWhenItIsAllowedAndLeadsBack() throws {
        let (guide, vm, window) = makeGuide()
        settings = place
        vm.requestPermission(.screenCapture)
        vm.apply(.permission(permission: .screenCapture, status: .denied))
        guide.follow()
        try withVoiceOver {
            settle()
            let shown = try XCTUnwrap(window())
            XCTAssertTrue(told(.staticText, "accessibilityValue", in: shown).contains(Strings.Permissions.guide))
            XCTAssertEqual(told(.button, "accessibilityLabel", in: shown), [Strings.Permissions.closeGuide])
            vm.apply(.permission(permission: .screenCapture, status: .granted))
            RunLoop.main.run(until: Date().addingTimeInterval(0.4))
            XCTAssertTrue(told(.staticText, "accessibilityValue", in: shown).contains("Screen Recording is allowed"))
            let back = try XCTUnwrap(elements(.button, in: shown.contentView).first)
            _ = back.perform(NSSelectorFromString("accessibilityPerformPress"))
        }
        XCTAssertEqual(ways, ["back"])
        XCTAssertFalse(guide.isShown)
        XCTAssertNil(guide.follow(), "It is over")
    }

    func testItDoesNotWaitForever() {
        let (guide, vm, _) = makeGuide()
        settings = nil
        vm.requestPermission(.accessibility)
        XCTAssertNotNil(guide.follow(now: .now + PermissionGuideController.patience - 1))
        XCTAssertNil(guide.follow(now: .now + PermissionGuideController.patience + 1))

        vm.requestPermission(.accessibility)
        vm.apply(.permission(permission: .accessibility, status: .granted))
        XCTAssertNotNil(guide.follow(), "The question for the password may still be in front")
        XCTAssertNil(guide.follow(now: .now + PermissionGuideController.patienceWhenAllowed + 1))
    }

    func testItNeverCoversTheListIfThereIsRoomElsewhere() {
        let screen = CGRect(x: 0, y: 0, width: 1440, height: 860)
        let size = PermissionGuideView.size
        for (settings, wanted) in [
            (CGRect(x: 300, y: 200, width: 720, height: 600), "below"),
            (CGRect(x: 100, y: 20, width: 720, height: 800), "right"),
            (CGRect(x: 700, y: 20, width: 720, height: 800), "left"),
            (CGRect(x: 360, y: 20, width: 720, height: 700), "above"),
        ] {
            let guide = CGRect(origin: PermissionGuideController.place(size, beside: settings, in: screen), size: size)
            XCTAssertTrue(screen.contains(guide), wanted)
            XCTAssertFalse(settings.intersects(guide), wanted)
            let side = guide.maxY < settings.minY ? "below" : guide.minY > settings.maxY ? "above"
                : guide.minX > settings.maxX ? "right" : "left"
            XCTAssertEqual(side, wanted)
        }
        let full = CGRect(x: 200, y: 0, width: 1100, height: 860)
        let guide = CGRect(origin: PermissionGuideController.place(size, beside: full, in: screen), size: size)
        XCTAssertTrue(screen.contains(guide), "Without room it lies over the lower edge, but it can be seen")
        XCTAssertLessThan(guide.maxY, full.midY)
    }

    /// The list in System Settings is made with the same `onDrop`, which refuses every operation but copying.
    func testTheListTakesWhatIsDragged() throws {
        let handle = DragHandleView(app: app, icon: NSImage())
        handle.setFrameSize(NSSize(width: 60, height: 60))
        let app = app
        let isDropped = expectation(description: "The application is dropped")
        let window = show(Color.gray.frame(width: 200, height: 200).onDrop(of: [.fileURL], isTargeted: nil) { items in
            _ = items.first?.loadObject(ofClass: URL.self) { url, _ in
                if url?.path == app.path { isDropped.fulfill() }
            }
            return true
        })
        defer { window.orderOut(nil) }
        let list = try XCTUnwrap(all(NSView.self, in: window.contentView).first { !$0.registeredDraggedTypes.isEmpty })
        let board = NSPasteboard.withUniqueName()
        defer { board.releaseGlobally() }
        XCTAssertTrue(board.writeObjects([try XCTUnwrap(handle.item.item as? NSPasteboardWriting)]))
        let drag = Drag(board, handle.operations(outside: true), over: window)
        XCTAssertFalse(list.draggingEntered(drag).intersection(drag.draggingSourceOperationMask).isEmpty)
        XCTAssertTrue(list.prepareForDragOperation(drag) && list.performDragOperation(drag))
        wait(for: [isDropped], timeout: 5)
        XCTAssertEqual(handle.operations(outside: false), [], "FreeSky's own fields do not want it")
    }
}

private func frame(of element: NSObject) -> CGRect {
    (element.value(forKey: "accessibilityFrame") as? NSValue)?.rectValue ?? .null
}

/// What a view is told while something is dragged over it.
@MainActor
private final class Drag: NSObject, NSDraggingInfo {
    let draggingPasteboard: NSPasteboard
    let draggingSourceOperationMask: NSDragOperation
    let draggingDestinationWindow: NSWindow?
    let draggingLocation = NSPoint(x: 100, y: 100)
    var draggedImageLocation: NSPoint { draggingLocation }
    let draggedImage: NSImage? = nil
    let draggingSource: Any? = nil
    let draggingSequenceNumber = 1
    var draggingFormation = NSDraggingFormation.default
    var animatesToDestination = false
    var numberOfValidItemsForDrop = 1
    let springLoadingHighlight = NSSpringLoadingHighlight.none

    init(_ board: NSPasteboard, _ operations: NSDragOperation, over window: NSWindow) {
        draggingPasteboard = board
        draggingSourceOperationMask = operations
        draggingDestinationWindow = window
    }

    func slideDraggedImage(to screenPoint: NSPoint) {}
    func resetSpringLoading() {}
    func enumerateDraggingItems(
        options: NSDraggingItemEnumerationOptions = [], for view: NSView?, classes: [AnyClass],
        searchOptions: [NSPasteboard.ReadingOptionKey: Any] = [:],
        using block: (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void
    ) {}
}
