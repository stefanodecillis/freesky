import AppKit
import SwiftUI
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

/// What the user sees of the agent's own desktop: one switch, a few words on the bar, two menu items.
@MainActor
final class OwnDesktopAppTests: XCTestCase {
    private final class RecordingCore: FreeSkyCore, @unchecked Sendable {
        let events = AsyncStream<Event> { _ in }
        private let lock = NSLock()
        private var recorded: [Command] = []
        var commands: [Command] { lock.withLock { recorded } }

        func send(_ command: Command) -> Bool {
            lock.withLock { recorded.append(command) }
            return true
        }

        func emergencyStop() {}
        func pushFrame(_ frame: CapturedFrame) {}
        func pushAudio(_ samples: [Int16]) {}
        func reportHumanActivity(_ activity: HumanActivity) {}
        func shutdown() {}
    }

    private func capabilities(ownDesktop: Bool) -> Capabilities {
        Capabilities(
            desktop: "macOS 27.0", detectsTakeover: true, globalEscape: true, hidesOwnWindows: true, excludesApps: true,
            overlays: true, ownKeyboard: true, ownDesktop: ownDesktop
        )
    }

    private func jpeg() throws -> Data {
        let image = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: 144, pixelsHigh: 87, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
            isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
        )
        return try XCTUnwrap(image?.representation(using: .jpeg, properties: [:]))
    }

    func testLabIsTheLastSectionAndItsSwitchNeedsADesktopThatCanBeMade() {
        XCTAssertEqual(SettingsSection.allCases.last, .lab)
        XCTAssertEqual(SettingsSection.lab.title, "Lab")
        let core = RecordingCore()
        let vm = AppViewModel(core: core)
        XCTAssertFalse(vm.canHaveOwnDesktop, "Nothing is offered before the desktop has said what it can do")
        vm.apply(.capabilities(capabilities: capabilities(ownDesktop: false)))
        XCTAssertFalse(vm.canHaveOwnDesktop)
        vm.apply(.capabilities(capabilities: capabilities(ownDesktop: true)))
        XCTAssertTrue(vm.canHaveOwnDesktop)
        XCTAssertFalse(vm.config.lab.ownDesktop, "Off until the user switches it on")

        // The switch changes this one setting, and everything else goes back to the core as it was.
        vm.binding(\.lab.ownDesktop).wrappedValue = true
        guard case .setConfig(let sent)? = core.commands.last else { return XCTFail("\(core.commands)") }
        var expected = Config()
        expected.lab.ownDesktop = true
        XCTAssertEqual(sent, expected)
    }

    func testTheBarSaysWhereItWorksAndNothingElseChanges() {
        let vm = AppViewModel(core: RecordingCore())
        vm.apply(.state(state: .executing))
        let before = vm.bar
        XCTAssertEqual(vm.workingSign, Strings.Bar.working)
        vm.apply(.ownDesktop(open: true, current: true))
        XCTAssertEqual(vm.workingSign, "On its own desktop")
        XCTAssertEqual(vm.bar, before, "Same state, same hint, no caption")
        // Back on the user's desktop while its own is still there.
        vm.apply(.ownDesktop(open: true, current: false))
        XCTAssertEqual(vm.workingSign, Strings.Bar.working)
        XCTAssertTrue(vm.ownDesktopIsOpen)
    }

    func testTheMenuHasItsTwoItemsOnlyWhileThatDesktopIsThere() throws {
        let core = RecordingCore()
        let vm = AppViewModel(core: core)
        vm.apply(.state(state: .listening))
        let titles = { () -> [String] in
            let menu = NSMenu()
            PanelMenu.fill(menu, for: vm)
            return menu.items.map { $0.isSeparatorItem ? "-" : $0.title }
        }
        let without = titles()
        XCTAssertFalse(without.contains("Show Its Desktop") || without.contains("Close Its Desktop"))

        vm.apply(.ownDesktop(open: true, current: false))
        XCTAssertEqual(titles().filter { !without.contains($0) }, ["Show Its Desktop", "Close Its Desktop"])

        var shown = 0
        vm.onShowOwnDesktop = { shown += 1 }
        let menu = NSMenu()
        PanelMenu.fill(menu, for: vm)
        _ = NSApplication.shared
        menu.performActionForItem(at: try XCTUnwrap(menu.items.firstIndex { $0.title == "Show Its Desktop" }))
        menu.performActionForItem(at: try XCTUnwrap(menu.items.firstIndex { $0.title == "Close Its Desktop" }))
        XCTAssertEqual(shown, 1)
        XCTAssertEqual(core.commands, [.closeOwnDesktop])

        vm.apply(.ownDesktop(open: false, current: false))
        XCTAssertEqual(titles(), without)
    }

    func testThePictureIsKeptWhileThatDesktopIsThere() throws {
        let vm = AppViewModel(core: RecordingCore())
        let picture = FreeSkyKit.Picture(width: 144, height: 87, jpeg: try jpeg())
        vm.apply(.ownDesktop(open: true, current: true))
        vm.apply(.ownDesktopPicture(picture: picture))
        XCTAssertEqual(vm.ownDesktopPicture, picture)
        vm.apply(.ownDesktop(open: true, current: false))
        XCTAssertEqual(vm.ownDesktopPicture, picture, "Still there to look at")
        vm.apply(.ownDesktop(open: false, current: false))
        XCTAssertNil(vm.ownDesktopPicture)
    }

    /// The user cannot see what a question about a step on the agent's desktop is about.
    func testAQuestionAboutAStepThereShowsThePlace() throws {
        let place = try XCTUnwrap(NSImage(data: try jpeg()))
        let height = { (place: NSImage?) -> CGFloat in
            let card = ConfirmationCardView(
                confirmation: PendingConfirmation(id: 1, message: "Send the message on its own desktop?", risk: .communicate, presentedAt: 0),
                isInteractive: true, isListening: false, place: place, onDontAllow: {}, onAllowOnce: {}
            )
            return NSHostingView(rootView: card).fittingSize.height
        }
        // Scaled to the width of the card, below the text.
        let inner = ConfirmationCardView.width - 32
        XCTAssertEqual(height(place) - height(nil), inner * 87 / 144, accuracy: 14)
    }

    func testFreeSkysWindowsKeepToTheScreensOfTheUser() {
        // There is no such display in a test, and then every screen is the user's, as it always was.
        XCTAssertNil(AgentDisplay.currentID)
        XCTAssertEqual(NSScreen.ofTheUser, NSScreen.screens)
        XCTAssertEqual(NSScreen.mainOfTheUser, NSScreen.main ?? NSScreen.screens.first)
        XCTAssertFalse(NSScreen.screens.contains(where: \.isTheAgents))
    }
}
