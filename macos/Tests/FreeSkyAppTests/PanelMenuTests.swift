import AppKit
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

@MainActor
final class PanelMenuTests: XCTestCase {
    private func titles(_ menu: NSMenu) -> [String] {
        menu.items.map { $0.isSeparatorItem ? "-" : $0.title }
    }

    func testMenuOffersWhatTheStateAllowsAndDoesIt() throws {
        let vm = AppViewModel(core: DemoCore())
        vm.apply(.state(state: .listening))
        let rest = ["-", Strings.Panel.openSettings, Strings.Panel.openFirstRun, "-", Strings.Panel.quit]
        XCTAssertEqual(titles(PanelMenu.make(for: vm)), [Strings.Panel.position] + rest)
        let places = try XCTUnwrap(PanelMenu.make(for: vm).items.first?.submenu)
        XCTAssertEqual(places.items.filter { $0.state == .on }.map(\.title), [Strings.Panel.centre])
        vm.apply(.taskFinished(summary: "", answer: "42", usage: Usage()))
        XCTAssertEqual(titles(PanelMenu.make(for: vm)).first, Strings.Panel.showLastAnswer)
        vm.apply(.state(state: .executing))
        XCTAssertEqual(titles(PanelMenu.make(for: vm)).first, Strings.Panel.pause)
        vm.apply(.state(state: .humanControl))
        XCTAssertEqual(titles(PanelMenu.make(for: vm)).first, Strings.Panel.resume)

        var opened = 0
        vm.onShowSettings = { opened += 1 }
        let menu = PanelMenu.make(for: vm)
        // It is the application that sends the action.
        _ = NSApplication.shared
        menu.performActionForItem(at: try XCTUnwrap(titles(menu).firstIndex(of: Strings.Panel.openSettings)))
        XCTAssertEqual(opened, 1)
    }

    /// Else it reaches over the edge of the screen, where macOS loses it if another screen follows.
    func testMenuEndsWhereTheButtonEnds() {
        let button = NSRect(x: 0, y: 0, width: 24, height: 24)
        let flipped = MenuAnchor.origin(below: button, isFlipped: true, menuWidth: 128)
        XCTAssertEqual(flipped.x + 128, button.maxX)
        XCTAssertGreaterThan(flipped.y, button.maxY)
        XCTAssertLessThan(MenuAnchor.origin(below: button, isFlipped: false, menuWidth: 128).y, button.minY)
    }

    /// It changes many times a second, and nothing else has to be drawn again for it.
    func testTheMicrophoneLevelDoesNotRedrawThePanel() {
        let vm = AppViewModel(core: DemoCore())
        vm.apply(.state(state: .listening))
        vm.apply(.capturing(screen: true, microphone: true))
        nonisolated(unsafe) var redrawn = false
        withObservationTracking {
            _ = FloatingPanelView(viewModel: vm).body
        } onChange: {
            redrawn = true
        }
        vm.apply(.microphoneLevel(level: 0.7))
        XCTAssertFalse(redrawn)
        vm.apply(.capturing(screen: true, microphone: false))
        XCTAssertTrue(redrawn, "the test does not notice anything")
    }

    func testMenuKeepsClearOfTheEdgeOfTheScreen() {
        XCTAssertEqual(MenuAnchor.shift(buttonRight: 1148, screenRight: 1920), 0)
        XCTAssertEqual(MenuAnchor.shift(buttonRight: 1913, screenRight: 1920), 23)
    }

    func testBarGivesTheKeyboardBackAndCanTakeItAgain() {
        _ = NSApplication.shared
        let panel = FreeSkyNSPanel(
            contentRect: NSRect(x: 0, y: 0, width: 10, height: 10), styleMask: [.nonactivatingPanel, .borderless],
            backing: .buffered, defer: false
        )
        panel.alphaValue = 0
        panel.orderFrontRegardless()
        defer { panel.orderOut(nil) }
        for _ in 0..<2 {
            panel.allowsKeyFocus = true
            panel.makeKey()
            XCTAssertTrue(NSApp.keyWindow === panel)
            panel.allowsKeyFocus = false
            panel.giveUpKeyboard()
            XCTAssertNil(NSApp.keyWindow)
        }
    }
}
