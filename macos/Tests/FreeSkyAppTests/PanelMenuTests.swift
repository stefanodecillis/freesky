import AppKit
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

@MainActor
final class PanelMenuTests: XCTestCase {
    private func titles(_ menu: NSMenu) -> [String] {
        menu.items.map { $0.isSeparatorItem ? "-" : $0.title }
    }

    private func menu(_ vm: AppViewModel) -> NSMenu {
        let menu = NSMenu()
        PanelMenu.fill(menu, for: vm)
        return menu
    }

    func testMenuOffersWhatTheStateAllowsAndDoesIt() throws {
        let vm = AppViewModel(core: DemoCore())
        vm.apply(.state(state: .listening))
        XCTAssertEqual(titles(menu(vm)), [
            Strings.MenuBar.idleStatus, "-", Strings.MenuBar.showPanel, Strings.Panel.position, "-",
            Strings.Panel.openSettings, Strings.Panel.openFirstRun, "-", Strings.Panel.quit,
        ])
        let places = try XCTUnwrap(menu(vm).item(withTitle: Strings.Panel.position)?.submenu)
        XCTAssertEqual(places.items.filter { $0.state == .on }.map(\.title), [Strings.Panel.centre])
        vm.apply(.taskFinished(summary: "", answer: "42", usage: Usage()))
        XCTAssertTrue(titles(menu(vm)).contains(Strings.Panel.showLastAnswer))
        vm.apply(.state(state: .executing))
        XCTAssertEqual(titles(menu(vm))[1...2], [Strings.MenuBar.stopSession, Strings.Panel.pause])
        vm.apply(.state(state: .humanControl))
        XCTAssertEqual(titles(menu(vm))[2], Strings.Panel.resume)

        var opened = 0
        vm.onShowSettings = { opened += 1 }
        let menu = menu(vm)
        // It is the application that sends the action.
        _ = NSApplication.shared
        menu.performActionForItem(at: try XCTUnwrap(titles(menu).firstIndex(of: Strings.Panel.openSettings)))
        XCTAssertEqual(opened, 1)
    }

    /// Another application is active nearly always when somebody reaches for the bar.
    func testThePointerIsNoticedWhileAnotherApplicationIsActive() throws {
        let area = PointerArea.Area(frame: NSRect(x: 0, y: 0, width: 10, height: 10))
        area.updateTrackingAreas()
        area.updateTrackingAreas()
        XCTAssertEqual(area.trackingAreas.count, 1)
        XCTAssertTrue(try XCTUnwrap(area.trackingAreas.first).options.contains(.activeAlways))
        XCTAssertNil(area.hitTest(NSPoint(x: 5, y: 5)))
    }

    /// Stop would move away from under whoever is about to click it.
    func testTheSmallBarOpensForWhoeverRestsOnItsWordAndNotOnTheWayToStop() throws {
        let vm = AppViewModel(core: DemoCore())
        vm.apply(.state(state: .executing))
        let window = PointedWindow()
        _ = show(FloatingPanelView(viewModel: vm).frame(height: 120), in: window)
        defer { window.orderOut(nil) }
        let isOpen = { !self.all(NSTextView.self, in: window.contentView).isEmpty }
        // The buttons are as wide as they are high, and the word is wider.
        let areas = { self.all(PointerArea.Area.self, in: window.contentView).map { $0.convert($0.bounds, to: nil) } }
        let word = try XCTUnwrap(areas().first { $0.height == 24 && $0.width > 24 })
        let stop = try XCTUnwrap(areas().filter { $0.size == CGSize(width: 24, height: 24) }.max { $0.maxX < $1.maxX })
        func wait(_ seconds: TimeInterval) { RunLoop.main.run(until: Date().addingTimeInterval(seconds)) }

        window.point(at: CGPoint(x: stop.midX, y: stop.midY))
        wait(0.5)
        XCTAssertFalse(isOpen())
        XCTAssertTrue(areas().contains(stop), "It is where it was")
        window.point(at: CGPoint(x: word.midX, y: word.midY))
        wait(0.05)
        window.point(at: CGPoint(x: stop.midX, y: stop.midY))
        wait(0.5)
        XCTAssertFalse(isOpen(), "The pointer has only passed over the word")
        window.point(at: CGPoint(x: word.midX, y: word.midY))
        wait(0.8)
        XCTAssertTrue(isOpen())
        window.point(at: .zero)
        wait(0.8)
        XCTAssertFalse(isOpen())
    }

    /// Combined to one text, the answer would have no button for VoiceOver.
    func testACommandInAnAnswerCanBeReadAndCopiedWithVoiceOver() {
        // SwiftUI tells nothing before somebody like VoiceOver is there.
        func tell(isThere: Bool) {
            let set = NSSelectorFromString("accessibilitySetValue:forAttribute:")
            _ = NSApplication.shared.perform(set, with: isThere as NSNumber, with: "AXEnhancedUserInterface")
        }
        tell(isThere: true)
        defer { tell(isThere: false) }
        let command = "du -h -d 1 ~"
        let window = show(DesktopWriting(content: DesktopText("This shows it:\n```\n\(command)\n```"), size: 24))
        defer { window.orderOut(nil) }
        // By name, as what SwiftUI has there does not say that it follows the protocol.
        func all(_ role: NSAccessibility.Role, _ name: String, in element: NSObject?) -> [String] {
            guard let element else { return [] }
            let isOne = element.value(forKey: "accessibilityRole") as? String == role.rawValue
            let below = element.value(forKey: "accessibilityChildren") as? [NSObject] ?? []
            return (isOne ? [element.value(forKey: name) as? String ?? ""] : []) + below.flatMap { all(role, name, in: $0) }
        }
        let texts = all(.staticText, "accessibilityValue", in: window.contentView)
        XCTAssertTrue(texts.contains("This shows it:") && texts.contains(command), "\(texts)")
        let buttons = all(.button, "accessibilityLabel", in: window.contentView)
        XCTAssertTrue(buttons.contains(Strings.Edit.copy), "\(buttons)")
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

    func testTheMeterTellsSilenceAVoiceAndTheEndOfItApart() {
        let meter = MeterView()
        let heights = { meter.bars.map(\.bounds.height) }
        let isWaving = { meter.bars.allSatisfy { $0.animation(forKey: "wave") != nil } }
        meter.show(.nothing, level: ListeningMeter.loudness(0.06), moves: true)
        XCTAssertEqual(heights(), Array(repeating: MeterView.thickness, count: 5), "A quiet room moves nothing")
        meter.show(.speech, level: ListeningMeter.loudness(0.15), moves: true)
        let soft = heights()
        meter.show(.speech, level: ListeningMeter.loudness(0.5), moves: true)
        XCTAssertTrue(zip(soft, heights()).allSatisfy { MeterView.thickness < $0 && $0 < $1 })
        XCTAssertLessThanOrEqual(heights().max() ?? 0, MeterView.size.height)
        XCTAssertFalse(isWaving())
        // It needs no voice for the wave, and stands still for whoever wants less motion.
        meter.show(.understanding, level: 0, moves: true)
        XCTAssertTrue(isWaving())
        meter.show(.understanding, level: 0, moves: false)
        XCTAssertFalse(isWaving())
        XCTAssertNil(meter.hitTest(NSPoint(x: 3, y: 8)))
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

/// Has a pointer of its own, so that a test needs neither the owner's nor a screen.
private final class PointedWindow: OutsideWindow {
    private var pointer = CGPoint.zero
    override var mouseLocationOutsideOfEventStream: NSPoint { pointer }

    /// Tells what the window server would tell.
    func point(at place: CGPoint) {
        func areas(in view: NSView) -> [PointerArea.Area] {
            ((view as? PointerArea.Area).map { [$0] } ?? []) + view.subviews.flatMap(areas)
        }
        let before = pointer
        pointer = place
        for area in contentView.map(areas) ?? [] {
            let frame = area.convert(area.bounds, to: nil)
            if frame.contains(before) != frame.contains(place) { area.report(frame.contains(place)) }
        }
    }
}
