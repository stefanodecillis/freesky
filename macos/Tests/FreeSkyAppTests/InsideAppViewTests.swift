import AppKit
import SwiftUI
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

/// What the user sees of the agent working inside an application: one switch, and a few words on the bar.
@MainActor
final class InsideAppViewTests: XCTestCase {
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

    private func capabilities(insideApps: Bool) -> Capabilities {
        Capabilities(
            desktop: "macOS 27.0", detectsTakeover: true, globalEscape: true, hidesOwnWindows: true, excludesApps: true,
            overlays: true, ownKeyboard: true, insideApps: insideApps
        )
    }

    private func jpeg() throws -> Data {
        let image = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: 144, pixelsHigh: 87, bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true,
            isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
        )
        return try XCTUnwrap(image?.representation(using: .jpeg, properties: [:]))
    }

    func testLabIsTheLastSectionAndItsSwitchNeedsAMacThatCanDoIt() {
        XCTAssertEqual(SettingsSection.allCases.last, .lab)
        XCTAssertEqual(Strings.Lab.insideApps, "Work inside apps")
        let core = RecordingCore()
        let vm = AppViewModel(core: core)
        XCTAssertFalse(vm.canWorkInsideApps, "Nothing is offered before the Mac has said what it can do")
        vm.apply(.capabilities(capabilities: capabilities(insideApps: false)))
        XCTAssertFalse(vm.canWorkInsideApps)
        vm.apply(.capabilities(capabilities: capabilities(insideApps: true)))
        XCTAssertTrue(vm.canWorkInsideApps)
        XCTAssertFalse(vm.config.lab.insideApps, "Off until the user switches it on")

        // The switch changes this one setting, and everything else goes back to the core as it was.
        vm.binding(\.lab.insideApps).wrappedValue = true
        guard case .setConfig(let sent)? = core.commands.last else { return XCTFail("\(core.commands)") }
        var expected = Config()
        expected.lab.insideApps = true
        XCTAssertEqual(sent, expected)
    }

    func testTextFirstSwitchIsOffByDefaultSearchableAndUpdatesConfig() {
        XCTAssertEqual(Strings.Lab.textFirst, "Read the screen as text")
        XCTAssertEqual(SettingsSection.found("screen as text"), .lab)
        for text in [Strings.Lab.textFirst, Strings.Lab.textFirstDetail] {
            XCTAssertFalse(text.contains("!"), text)
            XCTAssertFalse(text.lowercased().contains("oops"), text)
        }

        let core = RecordingCore()
        let vm = AppViewModel(core: core)
        XCTAssertFalse(vm.config.lab.textFirst, "Off until the user switches it on")

        vm.binding(\.lab.textFirst).wrappedValue = true
        guard case .setConfig(let sent)? = core.commands.last else { return XCTFail("\(core.commands)") }
        var expected = Config()
        expected.lab.textFirst = true
        XCTAssertEqual(sent, expected)
    }

    func testTheBarSaysWhereItWorksAndNothingElseChanges() {
        let vm = AppViewModel(core: RecordingCore())
        vm.apply(.state(state: .executing))
        let before = vm.bar
        XCTAssertEqual(vm.workingSign, Strings.Bar.working)
        vm.apply(.inside(app: "Safari", waiting: true))
        XCTAssertEqual(vm.workingSign, "Waiting for Safari")
        vm.apply(.inside(app: "Safari", waiting: false))
        XCTAssertEqual(vm.workingSign, "Working in Safari")
        XCTAssertEqual(vm.bar, before, "Same state, same hint, no caption")
        vm.apply(.inside(app: nil, waiting: false))
        XCTAssertEqual(vm.workingSign, Strings.Bar.working)
    }

    func testTheMenuIsWhatItWas() {
        let vm = AppViewModel(core: RecordingCore())
        vm.apply(.state(state: .listening))
        let titles = { () -> [String] in
            let menu = NSMenu()
            PanelMenu.fill(menu, for: vm)
            return menu.items.map(\.title)
        }
        let without = titles()
        vm.apply(.inside(app: "Safari", waiting: false))
        XCTAssertEqual(titles(), without)
    }

    func testThePictureIsKeptOnlyWhileItIsInside() throws {
        let vm = AppViewModel(core: RecordingCore())
        let picture = FreeSkyKit.Picture(width: 144, height: 87, jpeg: try jpeg())
        vm.apply(.inside(app: "Safari", waiting: false))
        vm.apply(.insidePicture(picture: picture))
        XCTAssertEqual(vm.insidePicture, picture)
        vm.apply(.inside(app: nil, waiting: false))
        XCTAssertNil(vm.insidePicture)
        XCTAssertNil(vm.insideApp)
    }

    /// Something of the user's may lie over the window a question is about.
    func testAQuestionAboutAStepInsideShowsTheWindow() throws {
        let place = try XCTUnwrap(NSImage(data: try jpeg()))
        let height = { (place: NSImage?) -> CGFloat in
            let card = ConfirmationCardView(
                confirmation: PendingConfirmation(id: 1, message: "Send the message in Safari?", risk: .communicate, presentedAt: 0),
                isInteractive: true, isListening: false, place: place, onDontAllow: {}, onAllowOnce: {}
            )
            return NSHostingView(rootView: card).fittingSize.height
        }
        // Scaled to the width of the card, below the text.
        let inner = ConfirmationCardView.width - 32
        XCTAssertEqual(height(place) - height(nil), inner * 87 / 144, accuracy: 14)
    }
}
