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
        XCTAssertEqual(titles(PanelMenu.make(for: vm)), [Strings.Panel.moveToTopLeft] + rest)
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

    /// It changes many times a second. A panel that is drawn again each time closes what is open in it.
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
}
