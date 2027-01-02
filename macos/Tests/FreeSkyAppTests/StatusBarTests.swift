import AppKit
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

@MainActor
final class StatusBarTests: XCTestCase {
    private final class Engine: UpdateEngine {
        var onEvent: ((UpdateEvent) -> Void)?
        func check(_ channel: UpdateChannel, gets: Bool) {}
        func letGo() {}
        func holdsEnd(until end: @escaping () -> Void) -> Bool { false }
        func install() {}
    }

    /// Nothing of a test stays in the settings of whoever runs it.
    private let file = NSTemporaryDirectory() + "freesky-tests-\(UUID().uuidString)"

    override func tearDown() async throws { try? FileManager.default.removeItem(atPath: file + ".plist") }

    private func make() -> (AppViewModel, Engine) {
        let engine = Engine()
        let updater = Updater(engine: engine, memory: UpdateMemory(UserDefaults(suiteName: file)!))
        return (AppViewModel(core: DemoCore(), updater: updater), engine)
    }

    func testTheIconHasADotAsLongAsANewVersionIsReady() {
        let (vm, engine) = make(), button = NSButton()
        let controller = StatusBarController(viewModel: vm, button: button)
        func shows(_ version: String?, _ reason: String) {
            settle()
            let words = version.map { "FreeSky, \($0) is ready" } ?? "FreeSky"
            XCTAssertEqual(button.toolTip, words, reason)
            XCTAssertEqual(button.accessibilityLabel(), words, reason)
            let icon = StatusBarController.icon(hasDot: version != nil)
            XCTAssertEqual(button.image?.tiffRepresentation, icon.tiffRepresentation, reason)
        }
        shows(nil, "at the start")
        vm.updater.check()
        shows(nil, "while it looks")
        for event in [UpdateEvent.found("0.1.2", notes: nil), .downloading("0.1.2", notes: nil)] {
            engine.onEvent?(event)
            shows(nil, "\(event)")
        }
        engine.onEvent?(.ready("0.1.2"))
        shows("0.1.2", "ready")
        engine.onEvent?(.ready("0.1.3"))
        shows("0.1.3", "a newer one")
        engine.onEvent?(.failed(.notInstalled))
        shows(nil, "It could not be put in place")
        _ = controller
    }

    /// Where the dot is, everything is of the one colour that the menu bar gives it, so the gap has to tell them apart.
    func testTheDotStandsApartInTheUpperRightCorner() throws {
        let (plain, dotted) = (StatusBarController.icon(hasDot: false), StatusBarController.icon(hasDot: true))
        XCTAssertTrue(plain.isTemplate && dotted.isTemplate)
        XCTAssertEqual(plain.size, dotted.size, "Nothing in the menu bar moves for it")
        let scale = 8.0, side = Int(plain.size.width * scale)
        let (mark, both) = (try opacity(plain, side: side), try opacity(dotted, side: side))
        let dot = StatusBarController.dot(in: NSRect(origin: .zero, size: plain.size))
        XCTAssertGreaterThan(dot.minX, plain.size.width / 2)
        XCTAssertGreaterThan(dot.minY, plain.size.height / 2)
        var touched = 0
        for x in 0..<side {
            for y in 0..<side {
                let place = CGPoint(x: (Double(x) + 0.5) / scale, y: (Double(y) + 0.5) / scale)
                let distance = hypot(place.x - dot.midX, place.y - dot.midY) - dot.width / 2
                // The edges are soft.
                let isEdge = abs(distance) < 0.2 || abs(distance - StatusBarController.gap) < 0.2
                if isEdge { continue }
                let wanted = distance < 0 ? 1 : distance < StatusBarController.gap ? 0 : mark[y][x]
                XCTAssertEqual(both[y][x], wanted, accuracy: 0.02, "\(place)")
                if distance > 0, distance < StatusBarController.gap, mark[y][x] > 0.5 { touched += 1 }
            }
        }
        XCTAssertGreaterThan(touched, 0, "The gap would not be needed")
    }

    func testTheGapIsNotCutOutOfTheMenuBar() throws {
        for row in try opacity(StatusBarController.icon(hasDot: true), side: 76, on: .red) {
            XCTAssertTrue(row.allSatisfy { $0 == 1 })
        }
    }

    func testItCanBeDrawnOnAnyThread() async {
        let icon = StatusBarController.icon(hasDot: true)
        let isDrawn = await Task.detached { icon.cgImage(forProposedRect: nil, context: nil, hints: nil) != nil }.value
        XCTAssertTrue(isDrawn)
    }

    /// From below, as AppKit counts.
    private func opacity(_ image: NSImage, side: Int, on ground: NSColor = .clear) throws -> [[Double]] {
        let picture = try XCTUnwrap(NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: side, pixelsHigh: side, bitsPerSample: 8, samplesPerPixel: 4,
            hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
        ))
        let whole = NSRect(x: 0, y: 0, width: side, height: side)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: picture)
        ground.setFill()
        whole.fill()
        image.draw(in: whole)
        NSGraphicsContext.restoreGraphicsState()
        return (0..<side).map { y in
            (0..<side).map { Double(picture.colorAt(x: $0, y: side - 1 - y)?.alphaComponent ?? -1) }
        }
    }

    /// Whoever has seen the dot looks for the reason of it.
    func testANewVersionThatIsReadyIsTheFirstThingInTheMenu() {
        let (vm, engine) = make()
        func titles() -> [String] {
            let menu = NSMenu()
            PanelMenu.fill(menu, for: vm)
            return menu.items.map { $0.isSeparatorItem ? "-" : $0.title }
        }
        engine.onEvent?(.found("0.1.2", notes: nil))
        let before = titles()
        XCTAssertEqual(before.first, Strings.MenuBar.idleStatus)
        engine.onEvent?(.ready("0.1.2"))
        XCTAssertEqual(titles(), ["Restart to Update", "-"] + before.filter { $0 != Strings.Updates.found("0.1.2") })
    }

    /// It would close under the pointer.
    func testAnOpenMenuIsInUse() {
        let (vm, _) = make()
        let controller = StatusBarController(viewModel: vm, button: NSButton()), menu = NSMenu()
        controller.menuWillOpen(menu)
        XCTAssertTrue(vm.use.isAny)
        controller.menuDidClose(menu)
        XCTAssertFalse(vm.use.isAny)
    }

    func testTheQuestionDuringATaskIsShortAndEscapeMeansLater() {
        let alert = Question.make(
            Strings.Updates.restartDuringTask, yes: Strings.Updates.restartAnyway, no: Strings.Updates.later
        )
        XCTAssertEqual(alert.messageText, "FreeSky is working. Restart now?")
        XCTAssertEqual(alert.informativeText, "")
        XCTAssertEqual(alert.buttons.map(\.title), ["Restart", "Later"])
        XCTAssertEqual(alert.buttons.map(\.keyEquivalent), ["\r", "\u{1B}"])
    }
}
