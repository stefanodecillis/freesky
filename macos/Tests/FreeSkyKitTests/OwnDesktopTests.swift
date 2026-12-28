import CoreGraphics
import XCTest
@testable import FreeSkyKit

/// The rules of the agent's own desktop, each with a stand-in for macOS.
final class OwnDesktopTests: XCTestCase {
    private static let main = Rect(x: 0, y: 0, w: 1920, h: 1080)
    /// Where macOS puts a new display before anybody says where.
    private static let fresh = Rect(x: 5000, y: 0, w: 1440, h: 900)
    private static let userApp: Int32 = 10

    private final class FakeMac: OwnDesktopSystem, @unchecked Sendable {
        var clock: TimeInterval = 100
        var later: [(at: TimeInterval, run: () -> Void)] = []
        /// What the core does meanwhile. It does not wait for the host in everything.
        var meanwhile: [(at: TimeInterval, run: @Sendable () async -> Void)] = []
        /// The display is in the list of macOS only from then on.
        var appearsAt: TimeInterval = 0

        var real = [OwnDesktopTests.main]
        var offered: DisplayId? = 7
        var appears = true
        var online: [DisplayId: Rect] = [:]
        var created = 0, removed = 0
        var placed: [Point] = []
        var menuBar = 30.0

        var apps: [String: FoundApp] = [:]
        var running: Set<Int32> = [OwnDesktopTests.userApp]
        var front: Int32? = OwnDesktopTests.userApp
        var launches: [String] = []
        var launchedPID: Int32 = 50
        var activated: [Int32] = [], askedToQuit: [Int32] = []
        var quits = true

        var all: [DesktopWindow] = []
        var asksForNew: [Int32] = []
        var onNewWindow: ((Int32) -> Bool)?
        var moves: [UInt32] = [], raised: [UInt32] = [], askedToClose: [UInt32] = []
        var closes = true

        var pointer = Point(x: 500, y: 500)
        var pointerMoves: [Point] = []
        var userHasJustChosen = false
        var openMenus: [DesktopWindow] = []
        var closedMenus: [Int32] = []

        func menus(on area: Rect) -> [DesktopWindow] { openMenus.filter { area.contains($0.bounds.center) } }

        func closeMenu(_ menu: DesktopWindow) {
            closedMenus.append(menu.pid)
            openMenus.removeAll { $0.id == menu.id }
        }

        func createDisplay() -> DisplayId? {
            created += 1
            if let offered, appears { online[offered] = OwnDesktopTests.fresh }
            return offered
        }

        func removeDisplay() {
            removed += 1
            online = [:]
        }

        func bounds(of display: DisplayId) -> Rect? { clock >= appearsAt ? online[display] : nil }
        func realDisplays(besides display: DisplayId) -> [Rect] { real }

        func place(_ display: DisplayId, at origin: Point) {
            placed.append(origin)
            online[display] = Rect(x: origin.x, y: origin.y, w: AgentDisplay.width, h: AgentDisplay.height)
        }

        func menuBarHeight(of display: DisplayId) -> Double { menuBar }
        var mainDisplay: Rect { OwnDesktopTests.main }

        func find(_ name: String) async throws -> FoundApp {
            guard let app = apps[name] else { throw PlatformError.failed(message: "There is no application named \"\(name)\".") }
            return FoundApp(name: app.name, bundleID: app.bundleID, url: app.url, pid: app.pid.flatMap { running.contains($0) ? $0 : nil })
        }

        var frontmostPID: Int32? { front }
        func isRunning(_ pid: Int32) -> Bool { running.contains(pid) }

        func launch(_ app: FoundApp) async throws -> Int32 {
            launches.append(app.name)
            running.insert(launchedPID)
            return launchedPID
        }

        func activate(_ pid: Int32) {
            activated.append(pid)
            front = pid
        }

        func askToQuit(_ pid: Int32) {
            askedToQuit.append(pid)
            guard quits else { return }
            running.remove(pid)
            all.removeAll { $0.pid == pid }
        }

        func windows(of pid: Int32) -> [DesktopWindow] { all.filter { $0.pid == pid } }
        func windows(on area: Rect) -> [DesktopWindow] { all.filter { area.contains($0.bounds.center) } }

        func openNewWindow(in pid: Int32) -> Bool {
            asksForNew.append(pid)
            return onNewWindow?(pid) ?? false
        }

        func move(_ window: DesktopWindow, to origin: Point, within area: Rect) -> Bool {
            guard let index = all.firstIndex(where: { $0.id == window.id }) else { return false }
            moves.append(window.id)
            all[index] = DesktopWindow(
                id: window.id, pid: window.pid, bounds: Rect(x: origin.x, y: origin.y, w: window.bounds.w, h: window.bounds.h)
            )
            return true
        }

        func raise(_ window: DesktopWindow) { raised.append(window.id) }

        func askToClose(_ window: DesktopWindow) {
            askedToClose.append(window.id)
            if closes { all.removeAll { $0.id == window.id } }
        }

        func movePointer(to point: Point) {
            pointerMoves.append(point)
            pointer = point
        }

        var now: TimeInterval { clock }

        func pause(_ seconds: TimeInterval) async {
            clock += seconds
            let due = later.filter { $0.at <= clock }
            later.removeAll { $0.at <= clock }
            due.forEach { $0.run() }
            let requests = meanwhile.filter { $0.at <= clock }
            meanwhile.removeAll { $0.at <= clock }
            for request in requests { await request.run() }
        }

        /// A window of an application as it opens them: on the user's main display.
        func window(_ id: UInt32, of pid: Int32, at x: Double = 300) -> DesktopWindow {
            DesktopWindow(id: id, pid: pid, bounds: Rect(x: x, y: 200, w: 600, h: 400))
        }

        func app(_ name: String, pid: Int32? = nil) {
            apps[name] = FoundApp(name: name, bundleID: "test." + name, url: URL(fileURLWithPath: "/Applications/\(name).app"), pid: pid)
            if let pid { running.insert(pid) }
        }
    }

    private struct Rig {
        let mac = FakeMac()
        let state = AgentDesktopState()
        let targets = AgentTargetStore(isAlive: { _ in true })
        let letGo = Recorder<Int32>()
        let controller: OwnDesktopController

        init() {
            let letGo = self.letGo
            controller = OwnDesktopController(
                system: mac, state: state, targets: targets, letGo: { letGo.add($0.pid) }, watches: false
            )
        }

        /// On its own desktop, as after the first `switch_desktop`.
        func there() async throws -> AgentDesktopState.Own {
            try await controller.switchDesktop(to: .own)
            return try XCTUnwrap(state.place)
        }
    }

    private final class Recorder<Value: Sendable>: @unchecked Sendable {
        private let lock = NSLock()
        private var values: [Value] = []
        func add(_ value: Value) { lock.withLock { values.append(value) } }
        var all: [Value] { lock.withLock { values } }
    }

    private func message(_ work: () async throws -> Void) async -> String {
        do {
            try await work()
            return ""
        } catch let PlatformError.failed(message) {
            return message
        } catch {
            return "\(error)"
        }
    }

    // MARK: 1. The display

    func testTheDisplayLiesDiagonalToAllRealOnesAndTouchesOneAtACorner() {
        let side = Rect(x: 1920, y: 30, w: 1680, h: 1050)
        let layouts: [[Rect]] = [
            [Self.main],
            [Self.main, side],
            // The box around these two has no display in its upper left corner.
            [Self.main, Rect(x: -1680, y: 400, w: 1680, h: 1050)],
            [Self.main, Rect(x: 200, y: -1050, w: 1680, h: 1050), side],
        ]
        for real in layouts {
            let origin = AgentDisplayPlacement.origin(real: real)
            let own = Rect(x: origin.x, y: origin.y, w: AgentDisplay.width, h: AgentDisplay.height)
            XCTAssertFalse(real.contains { AgentDisplayPlacement.sharesEdge($0, own) }, "\(real) \(own)")
            // Not apart from all of them either: its corner is the corner of a real display.
            let corners = { (r: Rect) in [r.x, r.x + r.w].flatMap { x in [r.y, r.y + r.h].map { Point(x: x, y: $0) } } }
            XCTAssertTrue(real.contains { !Set(corners($0)).isDisjoint(with: corners(own)) }, "\(real) \(own)")
        }
        XCTAssertEqual(AgentDisplayPlacement.origin(real: [Self.main]), Point(x: -1440, y: -900))
        XCTAssertTrue(AgentDisplayPlacement.sharesEdge(Self.main, side))
    }

    func testTheFirstSwitchMakesTheDisplayAndPlacesIt() async throws {
        let rig = Rig()
        XCTAssertEqual(rig.mac.created, 0)
        let own = try await rig.there()
        XCTAssertEqual(rig.mac.created, 1)
        XCTAssertEqual(rig.mac.placed, [Point(x: -1440, y: -900)])
        XCTAssertEqual(own.bounds, Rect(x: -1440, y: -900, w: 1440, h: 900))
        XCTAssertEqual(own.work, Rect(x: -1440, y: -870, w: 1440, h: 870))
        // Going back and coming again makes no second one.
        try await rig.controller.switchDesktop(to: .user)
        XCTAssertNil(rig.state.place)
        XCTAssertNotNil(rig.state.own)
        try await rig.controller.switchDesktop(to: .own)
        XCTAssertEqual(rig.mac.created, 1)
    }

    func testWithoutADisplayTheAgentStaysWhereItIsAndIsToldWhy() async {
        for refuses in [true, false] {
            let rig = Rig()
            // macOS refuses outright, or the display never appears among the others.
            if refuses { rig.mac.offered = nil } else { rig.mac.appears = false }
            rig.targets.set(AgentTarget(pid: 3))
            let said = await message { try await rig.controller.switchDesktop(to: .own) }
            XCTAssertTrue(said.contains("on the user's desktop"), said)
            XCTAssertEqual(rig.state.current, .user)
            XCTAssertNil(rig.state.own)
            XCTAssertEqual(rig.targets.current?.pid, 3)
            XCTAssertTrue(rig.mac.online.isEmpty)
        }
    }

    func testItGoesBackToItsCornerWhenTheDisplaysChange() async throws {
        let rig = Rig()
        _ = try await rig.there()
        // The user plugs a monitor in at the left.
        rig.mac.real = [Self.main, Rect(x: -1920, y: -200, w: 1920, h: 1080)]
        await rig.controller.displaysChanged()
        let wanted = AgentDisplayPlacement.origin(real: rig.mac.real)
        XCTAssertEqual(rig.mac.placed.last, wanted)
        XCTAssertEqual(rig.state.own?.bounds.x, wanted.x)
        // After sleep macOS has put it elsewhere, though nothing else has changed.
        rig.mac.online[7] = Self.fresh
        await rig.controller.displaysChanged()
        XCTAssertEqual(rig.state.own?.bounds, Rect(x: wanted.x, y: wanted.y, w: 1440, h: 900))
        let before = rig.mac.placed.count
        await rig.controller.displaysChanged()
        XCTAssertEqual(rig.mac.placed.count, before, "Nothing has changed, so nothing is placed")
        // While they are rearranged macOS leaves it out of the list for a moment. It is not gone for that.
        let mac = rig.mac
        mac.online = [:]
        mac.later.append((mac.clock + 0.3, { mac.online[7] = Rect(x: wanted.x, y: wanted.y, w: 1440, h: 900) }))
        await rig.controller.displaysChanged()
        XCTAssertNotNil(rig.state.own)
        XCTAssertEqual(mac.removed, 0)
    }

    func testADisplayThatIsGoneAnswersThatTheSessionIsLost() async throws {
        let rig = Rig()
        _ = try await rig.there()
        rig.mac.app("Editor")
        rig.mac.online = [:]
        await rig.controller.displaysChanged()
        XCTAssertTrue(rig.state.isLost)
        let backend = DesktopCaptureBackend(inner: FakeCapture(displays: [Self.display(1, Self.main)]), desktop: rig.state)
        for work in [{ _ = try await backend.displays() }, { try await rig.controller.openApp(named: "Editor") }] {
            do {
                try await work()
                XCTFail("Expected an error")
            } catch {
                guard case PlatformError.sessionLost = error else { return XCTFail("\(error)") }
            }
        }
        XCTAssertTrue(rig.mac.launches.isEmpty)
        // The next switch makes a new one.
        try await rig.controller.switchDesktop(to: .own)
        XCTAssertEqual(rig.mac.created, 2)
        XCTAssertFalse(rig.state.isLost)
    }

    // MARK: 2. and 3. What the core sees

    private static func display(_ id: DisplayId, _ bounds: Rect, primary: Bool = false) -> DisplayInfo {
        DisplayInfo(id: id, name: "Display \(id)", bounds: bounds, scale: 1, primary: primary)
    }

    private final class FakeCapture: CaptureBackend, @unchecked Sendable {
        final class Handle: DisplayStreamHandle, @unchecked Sendable {
            func stop() async {}
        }

        var all: [DisplayInfo]
        var excluded: [Set<String>] = []
        var onFrame: (@Sendable (CapturedFrame) -> Void)?

        init(displays: [DisplayInfo]) {
            all = displays
        }

        func displays() async throws -> [DisplayInfo] { all }

        func startStream(
            for display: DisplayInfo, options: CaptureOptions, excludedBundleIDs: Set<String>,
            onFrame: @escaping @Sendable (CapturedFrame) -> Void, onStoppedWithError: @escaping @Sendable (Error) -> Void
        ) async throws -> StartedDisplayStream {
            excluded.append(excludedBundleIDs)
            self.onFrame = onFrame
            return StartedDisplayStream(handle: Handle(), coveredExcludedBundleIDs: excludedBundleIDs)
        }

        func updateFilter(stream: any DisplayStreamHandle, display: DisplayInfo, excludedBundleIDs: Set<String>) async throws -> Set<String> {
            excluded.append(excludedBundleIDs)
            return excludedBundleIDs
        }
    }

    func testEachSideSeesOnlyItsOwnDisplays() async throws {
        let rig = Rig()
        let own = try await rig.there()
        let real = [Self.display(1, Self.main, primary: true), Self.display(2, Rect(x: 1920, y: 0, w: 1680, h: 1050))]
        let inner = FakeCapture(displays: real + [Self.display(7, own.bounds)])
        let backend = DesktopCaptureBackend(inner: inner, desktop: rig.state)

        // There: that display alone, and of it only what lies below its menu bar.
        let there = try await backend.displays()
        XCTAssertEqual(there, [DisplayInfo(id: 7, name: "Display 7", bounds: own.work, scale: 1, primary: true)])
        // The picture is taken of exactly the part that the core is told about.
        XCTAssertEqual(CaptureGeometry.sourceRect(of: there[0].bounds, on: own.bounds), CGRect(x: 0, y: 30, width: 1440, height: 870))
        XCTAssertNil(CaptureGeometry.sourceRect(of: Self.main, on: Self.main))

        // Here: as if it did not exist.
        try await rig.controller.switchDesktop(to: .user)
        let here = try await backend.displays()
        XCTAssertEqual(here, real)
    }

    func testWithoutSuchADesktopCaptureIsWhatItWas() async throws {
        let real = [Self.display(1, Self.main, primary: true), Self.display(2, Rect(x: 1920, y: 0, w: 1680, h: 1050))]
        let inner = FakeCapture(displays: real)
        let backend = DesktopCaptureBackend(inner: inner, desktop: AgentDesktopState())
        let seen = try await backend.displays()
        XCTAssertEqual(seen, real)
        let frames = Recorder<Point?>()
        _ = try await backend.startStream(
            for: real[0], options: CaptureOptions(maxFps: 5, excludedApps: []), excludedBundleIDs: ["a"],
            onFrame: { frames.add($0.cursor) }, onStoppedWithError: { _ in }
        )
        inner.onFrame?(Self.frame(of: 1))
        XCTAssertEqual(frames.all, [Point(x: 4, y: 4)], "The user's pointer is on the user's displays")
    }

    private static func frame(of display: DisplayId) -> CapturedFrame {
        CapturedFrame(display: display, seq: 1, width: 1, height: 1, stride: 4, pixels: Data(count: 4), cursor: Point(x: 4, y: 4))
    }

    func testExcludedApplicationsStayExcludedThereAndTheUsersPointerIsNotThere() async throws {
        let rig = Rig()
        let own = try await rig.there()
        let inner = FakeCapture(displays: [Self.display(1, Self.main), Self.display(7, own.bounds)])
        let backend = DesktopCaptureBackend(inner: inner, desktop: rig.state)
        let display = try await backend.displays()[0]
        let frames = Recorder<Point?>()
        let stream = try await backend.startStream(
            for: display, options: CaptureOptions(maxFps: 5, excludedApps: ["bank"]), excludedBundleIDs: ["bank", "freesky"],
            onFrame: { frames.add($0.cursor) }, onStoppedWithError: { _ in }
        )
        _ = try await backend.updateFilter(stream: stream.handle, display: display, excludedBundleIDs: ["bank", "mail"])
        XCTAssertEqual(inner.excluded, [["bank", "freesky"], ["bank", "mail"]])
        XCTAssertEqual(stream.coveredExcludedBundleIDs, ["bank", "freesky"])
        inner.onFrame?(Self.frame(of: 7))
        XCTAssertEqual(frames.all, [nil])
    }

    // MARK: 4. Its hands

    private final class FakeHands: AgentInputSystem, @unchecked Sendable {
        var isPermitted = true
        let ownPID: Int32 = 1
        var window: HitWindow?
        var front: Int32? = OwnDesktopTests.userApp
        var keyWindow: KeyWindow?
        var asked = 0
        var pressWorks = true
        var dragsFiles = false
        var calls: [String] = []

        func hitWindow(at point: Point) -> HitWindow? { window }
        func isSystemPrompt(pid: Int32) -> Bool { false }
        func prepare(pid: Int32, windowID: UInt32?) {}
        func letGo(of target: AgentTarget) {}
        func keyboardPID(for pid: Int32) -> Int32 { topWindowService ?? pid }

        func sendMouse(
            _ phase: MousePhase, button: MouseButton, to window: HitWindow, at point: Point, clickCount: UInt8,
            modifiers: CGEventFlags
        ) -> Bool {
            if phase != .moved { calls.append("\(phase) \(window.windowID)") }
            return true
        }

        func sendScroll(dx: Double, dy: Double, to window: HitWindow, at point: Point) -> Bool {
            calls.append("scroll \(window.windowID)")
            return true
        }

        func sendKey(keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: CGEventFlags, to pid: Int32) -> Bool {
            calls.append("key \(pid)")
            return true
        }

        func sendText(_ text: String, to pid: Int32) -> Bool {
            calls.append("text \(text) \(pid)")
            return true
        }

        func press(at point: Point, button: MouseButton, in window: HitWindow) -> Bool {
            calls.append("press \(window.windowID)")
            return pressWorks
        }

        func ownerHoldsButton() -> Bool { false }
        func expectDrag() {}
        func fileDragBegan() -> Bool { dragsFiles }
        func holdMouse(onPress: @escaping @Sendable () -> Void) { calls.append("hold") }
        func releaseMouse() {}

        func borrowPointer(at point: Point, for action: BorrowedAction) -> Bool {
            calls.append("borrow")
            return true
        }

        var frontmostPID: Int32? {
            asked += 1
            return front
        }

        func keyWindow(of pid: Int32) -> KeyWindow? {
            asked += 1
            return keyWindow
        }

        /// The topmost window of the application, wherever that is. Not asked on the agent's desktop.
        var topWindowService: Int32?
    }

    private struct Hands {
        let system = FakeHands()
        let targets = AgentTargetStore(isAlive: { _ in true })
        let state = AgentDesktopState()
        let backend: AgentInputBackend
        let own = AgentDesktopState.Own(displayID: 7, bounds: Rect(x: -1440, y: -900, w: 1440, h: 900), menuBar: 30)
        let clock = Recorder<TimeInterval>()

        init(away: Bool = true) {
            let clock = self.clock
            // Every question about the time is a little later, so that nothing is remembered between two steps.
            backend = AgentInputBackend(
                system: system, targets: targets, desktop: state,
                clock: { clock.add(1); return Double(clock.all.count) }, pause: { _ in }
            )
            state.own = own
            state.current = away ? .own : .user
        }

        /// A window on the agent's display, unless told otherwise.
        func window(
            _ id: UInt32 = 5, pid: Int32 = 40, layer: Int = 0, at bounds: Rect = Rect(x: -1400, y: -800, w: 600, h: 400),
            host: Int32? = nil
        ) -> HitWindow {
            HitWindow(windowID: id, pid: pid, layer: layer, origin: Point(x: bounds.x, y: bounds.y), hostPID: host, bounds: bounds)
        }

        /// As the core does it: it judges the window under the point, then presses and lets go.
        func click(_ window: HitWindow?, at point: Point = Point(x: -1300, y: -700)) -> Bool {
            system.window = window
            if let window { targets.note((window.windowID, window.pid), under: point) }
            let down = backend.postMouseButton(button: .left, down: true, at: point, clickCount: 1, modifiers: [])
            let up = backend.postMouseButton(button: .left, down: false, at: point, clickCount: 1, modifiers: [])
            return down && up
        }
    }

    func testThereItTouchesOnlyWindowsOfApplicationsOnThatDisplay() {
        let hands = Hands()
        XCTAssertTrue(hands.click(hands.window()))
        XCTAssertEqual(hands.system.calls, ["down 5", "up 5"])
        XCTAssertEqual(hands.targets.current, AgentTarget(pid: 40, windowID: 5))
        hands.system.calls = []

        // A window on the user's display, wherever the point is said to be.
        XCTAssertFalse(hands.click(hands.window(6, at: Rect(x: 100, y: 100, w: 600, h: 400))))
        XCTAssertFalse(hands.click(hands.window(6, at: Rect(x: 100, y: 100, w: 600, h: 400)), at: Point(x: 300, y: 300)))
        // Its menu bar, the Dock, the desktop itself and a window whose place nobody knows.
        XCTAssertFalse(hands.click(hands.window(8, layer: 24, at: Rect(x: -1440, y: -900, w: 1440, h: 30)), at: Point(x: -1000, y: -890)))
        XCTAssertFalse(hands.click(hands.window(9, layer: 20)))
        XCTAssertFalse(hands.click(hands.window(10, layer: -2_147_483_603)))
        XCTAssertFalse(hands.click(HitWindow(windowID: 11, pid: 40)))
        // A window there, but the point lies on that display's menu bar.
        XCTAssertFalse(hands.click(hands.window(), at: Point(x: -1300, y: -880)))
        XCTAssertEqual(hands.system.calls, [])
        // The menu of a pop-up button belongs to its application.
        XCTAssertTrue(hands.click(hands.window(12, layer: HitWindow.popUpMenuLayer)))

        // On the user's desktop none of this is asked.
        let here = Hands(away: false)
        XCTAssertTrue(here.click(here.window(6, at: Rect(x: 100, y: 100, w: 600, h: 400)), at: Point(x: 300, y: 300)))
        XCTAssertTrue(here.click(HitWindow(windowID: 11, pid: 40)))
    }

    func testThereTheUsersPointerIsNeverBorrowed() {
        // The panel for saving a file is drawn by a service, and takes no posted clicks.
        let hands = Hands()
        XCTAssertTrue(hands.click(hands.window(host: 77)))
        XCTAssertEqual(hands.system.calls, ["press 5"])
        hands.system.calls = []
        hands.system.pressWorks = false
        XCTAssertFalse(hands.click(hands.window(host: 77)))
        XCTAssertEqual(hands.system.calls, ["press 5"])
        hands.system.calls = []
        _ = hands.backend.postPointerMove(to: Point(x: -1300, y: -700), dragging: nil, modifiers: [])
        XCTAssertFalse(hands.backend.postScroll(dx: 0, dy: 1))
        XCTAssertEqual(hands.system.calls, [])

        // On the user's desktop it is borrowed for both, as before.
        let here = Hands(away: false)
        here.system.pressWorks = false
        XCTAssertTrue(here.click(here.window(host: 77)))
        _ = here.backend.postPointerMove(to: Point(x: -1300, y: -700), dragging: nil, modifiers: [])
        XCTAssertTrue(here.backend.postScroll(dx: 0, dy: 1))
        XCTAssertEqual(here.system.calls, ["press 5", "borrow", "borrow"])
    }

    func testThereNoDragHoldsTheUsersMouseAndFilesAreNotDragged() {
        func drag(_ hands: Hands) -> [Bool] {
            let from = Point(x: -1300, y: -700), to = Point(x: -1200, y: -650)
            hands.system.window = hands.window()
            hands.targets.note((5, 40), under: from)
            hands.targets.note((5, 40), under: to)
            return [
                hands.backend.postMouseButton(button: .left, down: true, at: from, clickCount: 1, modifiers: []),
                hands.backend.postPointerMove(to: to, dragging: .left, modifiers: []),
                hands.backend.postMouseButton(button: .left, down: false, at: to, clickCount: 1, modifiers: []),
            ]
        }
        // What is dragged within a window follows the events, and needs no hold.
        let hands = Hands()
        XCTAssertEqual(drag(hands), [true, true, true])
        XCTAssertEqual(hands.system.calls, ["down 5", "dragged 5", "up 5"])
        // Files follow the real pointer. The drag goes back to where it began, and fails.
        let files = Hands()
        files.system.dragsFiles = true
        XCTAssertEqual(drag(files), [true, false, false])
        XCTAssertEqual(files.system.calls, ["down 5", "dragged 5", "up 5"])
        XCTAssertFalse(files.system.calls.contains("hold"))
        // On the user's desktop the mouse is held for it, as before.
        let here = Hands(away: false)
        here.system.dragsFiles = true
        XCTAssertEqual(drag(here), [true, true, true])
        XCTAssertTrue(here.system.calls.contains("hold"))
    }

    func testThereKeysGoOnlyToAWindowOnThatDisplayAndNeverToWhatTheUserHasInFront() {
        let hands = Hands()
        let there = Rect(x: -1400, y: -800, w: 600, h: 400)
        XCTAssertTrue(hands.click(hands.window()))
        hands.system.calls = []

        hands.system.keyWindow = KeyWindow(bounds: there)
        XCTAssertTrue(hands.backend.postUnicodeText("a"))
        XCTAssertTrue(hands.backend.postKey(keyCode: 36, down: true, isModifier: false, modifiers: []))
        XCTAssertTrue(hands.backend.postKey(keyCode: 36, down: false, isModifier: false, modifiers: []))
        XCTAssertEqual(hands.system.calls, ["text a 40", "key 40", "key 40"])
        hands.system.calls = []

        // The user brings that application forward: what the agent types would land in their work.
        hands.system.front = 40
        XCTAssertFalse(hands.backend.postUnicodeText("b"))
        XCTAssertFalse(hands.backend.postKey(keyCode: 36, down: true, isModifier: false, modifiers: []))
        hands.system.front = Self.userApp
        XCTAssertTrue(hands.backend.postUnicodeText("c"))

        // The application's keys would go to a window that the user has on their own display.
        hands.system.keyWindow = KeyWindow(bounds: Rect(x: 100, y: 100, w: 600, h: 400))
        XCTAssertFalse(hands.backend.postUnicodeText("d"))
        // It has no window at all.
        hands.system.keyWindow = nil
        XCTAssertFalse(hands.backend.postUnicodeText("e"))
        XCTAssertEqual(hands.system.calls, ["text c 40"])

        // Its panel for saving is drawn by a service, and that takes the keys. The user has another
        // such panel of the same application open on their display, on top: its service gets nothing.
        hands.system.calls = []
        hands.system.topWindowService = 88
        hands.system.keyWindow = KeyWindow(bounds: there, hostPID: 77)
        XCTAssertTrue(hands.backend.postUnicodeText("g"))
        XCTAssertEqual(hands.system.calls, ["text g 77"])
        hands.system.topWindowService = nil

        // On the user's desktop nobody is asked, and the key goes where it always went.
        let here = Hands(away: false)
        here.system.front = 40
        XCTAssertTrue(here.click(here.window(at: Rect(x: 100, y: 100, w: 600, h: 400)), at: Point(x: 300, y: 300)))
        XCTAssertTrue(here.backend.postUnicodeText("f"))
        XCTAssertEqual(here.system.asked, 0)
    }

    // MARK: 5. Its questions

    func testQuestionsThereAreNeverAboutWhatTheUserHasInFront() {
        XCTAssertEqual(DesktopQuestions.application(target: nil, frontmost: 10, isAway: false), 10)
        XCTAssertEqual(DesktopQuestions.application(target: 40, frontmost: 10, isAway: false), 40)
        XCTAssertNil(DesktopQuestions.application(target: nil, frontmost: 10, isAway: true))
        XCTAssertEqual(DesktopQuestions.application(target: 40, frontmost: 10, isAway: true), 40)
    }

    func testOfAnApplicationsWindowsOnlyOneThatLiesThereIsAsked() {
        let own = AgentDesktopState.Own(displayID: 7, bounds: Rect(x: -1440, y: -900, w: 1440, h: 900), menuBar: 30)
        let users = Rect(x: 100, y: 100, w: 600, h: 400)
        let its = Rect(x: -1400, y: -800, w: 600, h: 400)
        let also = Rect(x: -700, y: -800, w: 600, h: 400)
        typealias Windows = [(id: UInt32?, bounds: Rect?)]
        let pick = { (windows: Windows, focused: Int?, target: UInt32?) in
            DesktopQuestions.window(among: windows, focused: focused, target: target, on: own)
        }
        let both: Windows = [(1, users), (2, its), (3, also)]
        // The focused one takes the keys, so that is the one to judge, whatever was clicked before.
        XCTAssertEqual(pick(both, 1, 3), 1)
        XCTAssertEqual(pick(both, 2, nil), 2)
        // The focus is in the user's window: the one it has clicked.
        XCTAssertEqual(pick(both, 0, 3), 2)
        // The focus is in the user's window, or the clicked window has gone to them: any that is there.
        XCTAssertEqual(pick(both, 0, nil), 1)
        XCTAssertEqual(pick(both, 0, 1), 1)
        // Never one of the user's, and none whose place is not known.
        XCTAssertNil(pick([(1, users)], 0, 1))
        XCTAssertNil(pick([(1, nil)], 0, 1))
        XCTAssertNil(pick([], nil, nil))
    }

    // MARK: 6. Applications there

    func testAnApplicationThatDoesNotRunIsStartedAndKeepsOutOfTheUsersWay() async throws {
        let rig = Rig()
        let own = try await rig.there()
        rig.mac.app("Editor")
        // Half a second after its start it shows a window, on the user's display, and comes forward.
        let (mac, controller) = (rig.mac, rig.controller)
        mac.later.append((mac.clock + 0.5, {
            mac.all.append(mac.window(1, of: 50))
            mac.front = 50
            controller.activated(pid: 50, bundleID: "test.Editor")
        }))
        let began = mac.clock
        try await rig.controller.openApp(named: "Editor")
        XCTAssertEqual(mac.launches, ["Editor"])
        // The front place went back at once, to who had it.
        XCTAssertEqual(mac.activated, [Self.userApp])
        XCTAssertEqual(mac.front, Self.userApp)
        // A moment later it comes forward once more by itself, while the user is typing.
        mac.clock += 1
        mac.front = 50
        controller.activated(pid: 50, bundleID: "test.Editor")
        XCTAssertEqual(mac.activated, [Self.userApp, Self.userApp])
        // It answers only once the window is there.
        XCTAssertTrue(own.holds(mac.all[0].bounds))
        XCTAssertTrue(own.work.contains(Point(x: mac.all[0].bounds.x, y: mac.all[0].bounds.y)))
        XCTAssertGreaterThanOrEqual(mac.clock - began, 0.5)
        XCTAssertLessThan(mac.clock - began, 12)
        XCTAssertEqual(rig.targets.current, AgentTarget(pid: 50, windowID: 1))
        XCTAssertTrue(mac.asksForNew.isEmpty)
    }

    func testAnApplicationThatOpensItsWindowThereByItselfIsThere() async throws {
        let rig = Rig()
        let own = try await rig.there()
        rig.mac.app("Editor")
        let mac = rig.mac
        // macOS remembers that its window was on that display the last time.
        mac.later.append((mac.clock + 0.4, {
            mac.all.append(DesktopWindow(id: 1, pid: 50, bounds: Rect(x: own.work.x + 50, y: own.work.y + 50, w: 600, h: 400)))
        }))
        let began = mac.clock
        try await rig.controller.openApp(named: "Editor")
        XCTAssertLessThan(mac.clock - began, 2)
        XCTAssertTrue(mac.moves.isEmpty && mac.asksForNew.isEmpty)
        XCTAssertEqual(mac.raised, [1], "What the agent has asked for lies on top there")
        XCTAssertEqual(rig.targets.current, AgentTarget(pid: 50, windowID: 1))
    }

    func testAnApplicationThatShowsNoWindowIsAskedForOneAndElseTheModelIsTold() async throws {
        let rig = Rig()
        _ = try await rig.there()
        rig.mac.app("Editor")
        let mac = rig.mac
        // Started without coming forward, many show nothing until they are asked.
        mac.onNewWindow = { pid in
            mac.all.append(mac.window(1, of: pid))
            return true
        }
        try await rig.controller.openApp(named: "Editor")
        XCTAssertEqual(mac.asksForNew, [50])
        XCTAssertEqual(mac.moves, [1])

        let silent = Rig()
        _ = try await silent.there()
        silent.mac.app("Editor")
        let began = silent.mac.clock
        let said = await message { try await silent.controller.openApp(named: "Editor") }
        XCTAssertTrue(said.contains("no window") && said.contains("switch_desktop"), said)
        XCTAssertEqual(silent.mac.asksForNew, [50], "Asked once, not again and again")
        XCTAssertLessThanOrEqual(silent.mac.clock - began, 12, "The core waits 14 s")
        XCTAssertTrue(silent.mac.moves.isEmpty)
    }

    func testARunningApplicationOpensANewWindowAndOnlyThatOneIsMoved() async throws {
        let rig = Rig()
        let own = try await rig.there()
        let mac = rig.mac
        mac.app("Browser", pid: 30)
        mac.all = [mac.window(1, of: 30), mac.window(2, of: 30, at: 900)]
        let users = mac.all
        let controller = rig.controller
        mac.onNewWindow = { pid in
            mac.later.append((mac.clock + 0.3, {
                mac.all.append(mac.window(3, of: pid))
                mac.front = pid
                controller.activated(pid: pid, bundleID: "test.Browser")
            }))
            return true
        }
        try await rig.controller.openApp(named: "Browser")
        XCTAssertTrue(mac.launches.isEmpty)
        XCTAssertEqual(mac.asksForNew, [30])
        XCTAssertEqual(mac.moves, [3])
        XCTAssertEqual(Array(mac.all.prefix(2)), users, "No window of the user has moved")
        XCTAssertTrue(own.holds(mac.all[2].bounds))
        XCTAssertEqual(mac.activated, [Self.userApp])
        XCTAssertEqual(rig.targets.current, AgentTarget(pid: 30, windowID: 3))

        // Asked again, it has a window there already: that one is taken, and no further one is opened.
        try await rig.controller.openApp(named: "Browser")
        XCTAssertEqual(mac.asksForNew, [30])
        XCTAssertEqual(mac.raised, [3, 3], "On top when it came, and again when it is asked for")
        XCTAssertEqual(mac.moves, [3])
    }

    func testWhatTheUserHasInFrontOrWhatOpensNothingIsLeftAloneAndTheModelIsTold() async throws {
        let rig = Rig()
        _ = try await rig.there()
        let mac = rig.mac
        mac.app("Browser", pid: 30)
        mac.all = [mac.window(1, of: 30)]
        mac.front = 30
        var said = await message { try await rig.controller.openApp(named: "Browser") }
        XCTAssertTrue(said.contains("in front on the user's desktop") && said.contains("switch_desktop"), said)
        XCTAssertTrue(mac.asksForNew.isEmpty)

        // Not in front, but it has no such menu item, or the item opens nothing.
        mac.front = Self.userApp
        for answers in [false, true] {
            mac.onNewWindow = { _ in answers }
            let began = mac.clock
            said = await message { try await rig.controller.openApp(named: "Browser") }
            XCTAssertTrue(said.contains("opened no new window") && said.contains("another application"), said)
            XCTAssertLessThanOrEqual(mac.clock - began, 6)
        }
        XCTAssertTrue(mac.moves.isEmpty)
        XCTAssertTrue(mac.activated.isEmpty)
        XCTAssertNil(rig.targets.current)
        XCTAssertEqual(mac.all, [mac.window(1, of: 30)])
    }

    func testWhatAStartedApplicationOpensLaterIsGatheredAndNothingOfARunningOne() async throws {
        let rig = Rig()
        let own = try await rig.there()
        let mac = rig.mac
        mac.app("Editor")
        mac.app("Browser", pid: 30)
        mac.all = [mac.window(1, of: 30)]
        mac.later.append((mac.clock + 0.2, { mac.all.append(mac.window(2, of: 50)) }))
        try await rig.controller.openApp(named: "Editor")
        // Its next document opens on the user's main display, as macOS will have it.
        mac.all.append(mac.window(3, of: 50))
        // And the user opens a window in their browser.
        mac.all.append(mac.window(4, of: 30, at: 900))
        await rig.controller.gatherWindows()
        XCTAssertEqual(mac.moves, [2, 3])
        XCTAssertTrue(mac.windows(of: 50).allSatisfy { own.holds($0.bounds) })
        XCTAssertFalse(mac.windows(of: 30).contains { own.holds($0.bounds) })
    }

    // MARK: The core does not wait

    func testAnApplicationThatComesAfterTheAgentHasLeftIsNotWhatItWorksIn() async throws {
        let rig = Rig()
        let own = try await rig.there()
        let (mac, controller) = (rig.mac, rig.controller)
        mac.app("Editor")
        // The user stops the task. The core does not wait for the application, and a new task begins
        // on the user's desktop, in an application of theirs.
        mac.running.insert(20)
        let targets = rig.targets
        mac.meanwhile.append((mac.clock + 0.3, {
            try? await controller.switchDesktop(to: .user)
            targets.set(AgentTarget(pid: 20, windowID: 9))
        }))
        mac.later.append((mac.clock + 0.6, { mac.all.append(mac.window(1, of: 50)) }))
        let said = await message { try await controller.openApp(named: "Editor") }
        XCTAssertTrue(said.contains("no longer on your own desktop"), said)
        XCTAssertEqual(rig.targets.current, AgentTarget(pid: 20, windowID: 9), "The new task keeps its own")
        XCTAssertEqual(rig.state.current, .user)
        // What was started for it still belongs to its desktop: it is gathered there, and quits with it.
        await controller.gatherWindows()
        XCTAssertTrue(mac.windows(of: 50).allSatisfy { own.holds($0.bounds) })
        await controller.close()
        XCTAssertEqual(mac.askedToQuit, [50])
    }

    func testAnApplicationThatIsStillStartingWhenItsDesktopEndsIsAskedToQuit() async throws {
        let rig = Rig()
        _ = try await rig.there()
        let (mac, controller) = (rig.mac, rig.controller)
        mac.app("Editor")
        mac.meanwhile.append((mac.clock + 0.3, { await controller.close() }))
        mac.later.append((mac.clock + 0.6, { mac.all.append(mac.window(1, of: 50)) }))
        let said = await message { try await controller.openApp(named: "Editor") }
        XCTAssertTrue(said.contains("no longer on your own desktop"), said)
        XCTAssertEqual(mac.askedToQuit, [50])
        XCTAssertNil(rig.targets.current)
        XCTAssertNil(rig.state.own)
        XCTAssertTrue(mac.moves.isEmpty)
    }

    func testANewWindowThatComesAfterTheAgentHasLeftIsStillClosedInTheEnd() async throws {
        for ends in [false, true] {
            let rig = Rig()
            let own = try await rig.there()
            let (mac, controller) = (rig.mac, rig.controller)
            mac.app("Browser", pid: 30)
            mac.all = [mac.window(1, of: 30)]
            mac.onNewWindow = { pid in
                mac.later.append((mac.clock + 0.6, { mac.all.append(mac.window(2, of: pid)) }))
                return true
            }
            // The agent goes back to the user's desktop, or its own is closed, before the window is there.
            mac.meanwhile.append((mac.clock + 0.3, {
                if ends { await controller.close() } else { try? await controller.switchDesktop(to: .user) }
            }))
            let said = await message { try await controller.openApp(named: "Browser") }
            XCTAssertFalse(said.isEmpty)
            XCTAssertNil(rig.targets.current, "Never what the agent works in on the user's desktop")
            XCTAssertEqual(mac.windows(of: 30).first, mac.window(1, of: 30), "The user's window is as it was")
            if ends {
                // No desktop is left to put it on, and before the user it must not stay.
                XCTAssertEqual(mac.askedToClose, [2])
            } else {
                XCTAssertTrue(own.holds(mac.all[1].bounds))
                await controller.close()
                XCTAssertEqual(mac.askedToClose, [2])
            }
            XCTAssertEqual(mac.all, [mac.window(1, of: 30)])
        }
    }

    func testADisplayThatAppearsAfterTheCoreHasGivenUpIsTakenAwayAgain() async throws {
        let rig = Rig()
        let (mac, controller) = (rig.mac, rig.controller)
        // macOS takes its time, the core gives up and closes what it has asked for.
        mac.appearsAt = mac.clock + 2
        mac.meanwhile.append((mac.clock + 1, { await controller.close() }))
        let said = await message { try await controller.switchDesktop(to: .own) }
        XCTAssertTrue(said.contains("on the user's desktop"), said)
        XCTAssertEqual(rig.state.current, .user)
        XCTAssertNil(rig.state.own)
        XCTAssertEqual(mac.created, 1)
        XCTAssertEqual(mac.removed, 1)
        XCTAssertTrue(mac.online.isEmpty)
        // And the next time it is made anew.
        mac.appearsAt = 0
        try await controller.switchDesktop(to: .own)
        XCTAssertEqual(mac.created, 2)
        XCTAssertTrue(rig.state.isAway)
    }

    // MARK: 7. What the user asks for comes to them

    func testAnApplicationTheUserClicksWhileItStartsStaysInFront() async throws {
        let rig = Rig()
        let own = try await rig.there()
        let mac = rig.mac
        mac.app("Editor")
        let controller = rig.controller
        mac.later.append((mac.clock + 0.3, { mac.all.append(mac.window(1, of: 50)) }))
        // While it starts the user clicks it in the Dock, or picks it with Command+Tab.
        mac.later.append((mac.clock + 0.5, {
            mac.userHasJustChosen = true
            mac.front = 50
            controller.activated(pid: 50, bundleID: "test.Editor")
        }))
        try await rig.controller.openApp(named: "Editor")
        await rig.controller.broughtForward(50)
        XCTAssertTrue(mac.activated.isEmpty, "Nobody takes it from them again")
        XCTAssertEqual(mac.front, 50)
        // Its window was with the agent and nowhere else, so it comes to them.
        XCTAssertTrue(Self.main.contains(mac.all[0].bounds.center))
        XCTAssertFalse(own.holds(mac.all[0].bounds))
        // And what they do with it from now on is not undone.
        mac.all.append(mac.window(2, of: 50))
        await rig.controller.gatherWindows()
        XCTAssertFalse(mac.all.contains { own.holds($0.bounds) })
    }

    func testLongAfterItsStartWhoeverBringsItForwardIsTheUser() async throws {
        let rig = Rig()
        _ = try await rig.there()
        let mac = rig.mac
        mac.app("Editor")
        mac.later.append((mac.clock + 0.2, { mac.all.append(mac.window(1, of: 50)) }))
        try await rig.controller.openApp(named: "Editor")
        // They type the name into Spotlight, with no click and no Command held.
        mac.clock += OwnDesktopController.frontWait + 0.1
        mac.front = 50
        rig.controller.activated(pid: 50, bundleID: "test.Editor")
        XCTAssertTrue(mac.activated.isEmpty)
    }

    func testWhatTheUserHasInFrontIsNotGathered() async throws {
        let rig = Rig()
        let own = try await rig.there()
        let mac = rig.mac
        mac.app("Editor")
        mac.later.append((mac.clock + 0.2, { mac.all.append(mac.window(1, of: 50)) }))
        try await rig.controller.openApp(named: "Editor")
        mac.all.append(mac.window(2, of: 50))
        mac.front = 50
        await rig.controller.gatherWindows()
        XCTAssertFalse(own.holds(mac.all[1].bounds))
        // An application that has quit is forgotten, and its number may be another's by now.
        mac.front = Self.userApp
        mac.running.remove(50)
        await rig.controller.gatherWindows()
        mac.running.insert(50)
        await rig.controller.gatherWindows()
        XCTAssertFalse(own.holds(mac.all[1].bounds))
    }

    func testAfterItsDisplayHasGoneNothingOfTheOldDesktopIsTheAgentsAnyMore() async throws {
        let rig = Rig()
        _ = try await rig.there()
        let mac = rig.mac
        mac.app("Editor")
        mac.later.append((mac.clock + 0.2, { mac.all.append(mac.window(1, of: 50)) }))
        try await rig.controller.openApp(named: "Editor")
        // macOS takes the display away, and puts the window before the user. It has something unsaved.
        mac.online = [:]
        mac.all = [mac.window(1, of: 50)]
        mac.quits = false
        await rig.controller.displaysChanged()
        // What was started for the agent is asked to go at once, and not left as if the user had opened it.
        XCTAssertEqual(mac.askedToQuit, [50])
        let own = try await rig.there()
        await rig.controller.gatherWindows()
        XCTAssertFalse(own.holds(mac.all[0].bounds), "What stays with its question is theirs now")
        XCTAssertNil(rig.targets.current)
        await rig.controller.close()
        XCTAssertEqual(mac.askedToQuit, [50], "And is not asked a second time")
    }

    func testAnApplicationTheUserBringsForwardComesToThemAndIsTheirs() async throws {
        let rig = Rig()
        let own = try await rig.there()
        let mac = rig.mac
        mac.app("Editor")
        mac.later.append((mac.clock + 0.2, { mac.all.append(mac.window(1, of: 50)) }))
        try await rig.controller.openApp(named: "Editor")
        XCTAssertTrue(own.holds(mac.all[0].bounds))
        // Long after its start the user clicks it in the Dock.
        mac.clock += 60
        mac.front = 50
        await rig.controller.broughtForward(50)
        XCTAssertTrue(Self.main.contains(mac.all[0].bounds.center))
        XCTAssertNil(rig.targets.current, "The agent no longer works in it")
        XCTAssertEqual(rig.letGo.all, [50])
        // From now on it is the user's: nothing gathers it back, and nothing asks it to quit.
        mac.all.append(mac.window(2, of: 50))
        await rig.controller.gatherWindows()
        XCTAssertFalse(mac.all.contains { own.holds($0.bounds) })
        await rig.controller.close()
        XCTAssertTrue(mac.askedToQuit.isEmpty)
        XCTAssertTrue(mac.running.contains(50))
    }

    func testAnApplicationWithWindowsOnBothSidesStaysAsItIs() async throws {
        let rig = Rig()
        _ = try await rig.there()
        let mac = rig.mac
        mac.app("Browser", pid: 30)
        mac.all = [mac.window(1, of: 30)]
        mac.onNewWindow = { pid in
            mac.all.append(mac.window(2, of: pid))
            return true
        }
        try await rig.controller.openApp(named: "Browser")
        let before = mac.all
        // The user goes on in their own window of it.
        mac.front = 30
        mac.clock += 60
        rig.controller.activated(pid: 30, bundleID: "test.Browser")
        await rig.controller.broughtForward(30)
        XCTAssertEqual(mac.all, before)
        XCTAssertTrue(mac.activated.isEmpty, "Nobody takes the front place from the user")
        XCTAssertEqual(rig.targets.current, AgentTarget(pid: 30, windowID: 2))
    }

    // MARK: 8. The end

    func testClosingAsksAndBringsWhatStaysToTheUser() async throws {
        let rig = Rig()
        let own = try await rig.there()
        let mac = rig.mac
        mac.app("Editor")
        mac.app("Browser", pid: 30)
        mac.all = [mac.window(1, of: 30)]
        mac.later.append((mac.clock + 0.2, { mac.all.append(mac.window(2, of: 50)) }))
        try await rig.controller.openApp(named: "Editor")
        mac.onNewWindow = { pid in
            mac.all.append(mac.window(3, of: pid))
            return true
        }
        try await rig.controller.openApp(named: "Browser")

        await rig.controller.close()
        XCTAssertEqual(mac.askedToQuit, [50])
        XCTAssertEqual(mac.askedToClose, [3])
        XCTAssertEqual(mac.all, [mac.window(1, of: 30)], "The user's window is as it was")
        XCTAssertTrue(mac.running.contains(30), "A running application is never asked to quit")
        XCTAssertEqual(mac.removed, 1)
        XCTAssertNil(rig.state.own)
        XCTAssertEqual(rig.state.current, .user)
        XCTAssertNil(rig.targets.current)
        _ = own
    }

    func testWhatHasSomethingUnsavedComesToTheUserWithItsQuestion() async throws {
        let rig = Rig()
        let own = try await rig.there()
        let mac = rig.mac
        mac.app("Editor")
        mac.app("Browser", pid: 30)
        mac.later.append((mac.clock + 0.2, { mac.all.append(mac.window(2, of: 50)) }))
        try await rig.controller.openApp(named: "Editor")
        mac.onNewWindow = { pid in
            mac.all.append(mac.window(3, of: pid))
            return true
        }
        try await rig.controller.openApp(named: "Browser")
        // Both ask whether to save, and wait for an answer.
        mac.quits = false
        mac.closes = false
        let began = mac.clock
        await rig.controller.close()
        XCTAssertLessThanOrEqual(mac.clock - began, 5, "The core waits 10 s")
        XCTAssertEqual(mac.askedToQuit, [50])
        XCTAssertEqual(mac.askedToClose, [3])
        // Nothing is killed: both still run, and their windows are before the user.
        XCTAssertTrue(mac.running.isSuperset(of: [30, 50]))
        XCTAssertEqual(mac.all.count, 2)
        XCTAssertTrue(mac.all.allSatisfy { Self.main.contains($0.bounds.center) && !own.holds($0.bounds) })
        XCTAssertEqual(mac.removed, 1)
    }

    func testEachDesktopKeepsTheApplicationTheAgentWorkedInThere() async throws {
        let rig = Rig()
        rig.mac.running.formUnion([20, 50])
        rig.targets.set(AgentTarget(pid: 20, windowID: 9))
        _ = try await rig.there()
        // What it worked in on the user's desktop is not what it works in here.
        XCTAssertNil(rig.targets.current)
        XCTAssertEqual(rig.letGo.all, [20])
        rig.targets.set(AgentTarget(pid: 50, windowID: 2))
        try await rig.controller.switchDesktop(to: .user)
        XCTAssertEqual(rig.targets.current, AgentTarget(pid: 20, windowID: 9))
        try await rig.controller.switchDesktop(to: .own)
        XCTAssertEqual(rig.targets.current, AgentTarget(pid: 50, windowID: 2))
        await rig.controller.close()
        XCTAssertEqual(rig.targets.current, AgentTarget(pid: 20, windowID: 9))
    }

    // MARK: 9. The user's pointer

    func testThePointerIsBroughtBackFromTheAgentsDisplay() async throws {
        let own = Rect(x: -1440, y: -900, w: 1440, h: 900)
        let real = [Self.main, Rect(x: 1920, y: 0, w: 1680, h: 1050)]
        XCTAssertNil(PointerGuard.home(for: Point(x: 5, y: 5), own: own, real: real))
        XCTAssertNil(PointerGuard.home(for: Point(x: 3000, y: 500), own: own, real: real))
        // Through the corner: back to just inside it.
        XCTAssertEqual(PointerGuard.home(for: Point(x: -1, y: -1), own: own, real: real), Point(x: 1, y: 1))
        let home = try XCTUnwrap(PointerGuard.home(for: Point(x: -700, y: -450), own: own, real: real))
        XCTAssertTrue(Self.main.contains(home))

        let rig = Rig()
        _ = try await rig.there()
        await rig.controller.keepPointerOut()
        XCTAssertTrue(rig.mac.pointerMoves.isEmpty, "A pointer that is where it belongs is left alone")
        rig.mac.pointer = Point(x: -3, y: -2)
        await rig.controller.keepPointerOut()
        XCTAssertEqual(rig.mac.pointerMoves, [Point(x: 1, y: 1)])
        // Also while the agent is back on the user's desktop: the display is still there.
        try await rig.controller.switchDesktop(to: .user)
        rig.mac.pointer = Point(x: -30, y: -20)
        await rig.controller.keepPointerOut()
        XCTAssertEqual(rig.mac.pointerMoves.count, 2)
        // Without a display nobody touches the pointer.
        await rig.controller.close()
        rig.mac.pointer = Point(x: -30, y: -20)
        await rig.controller.keepPointerOut()
        XCTAssertEqual(rig.mac.pointerMoves.count, 2)
    }

    // MARK: Menus there

    private static let menu = DesktopWindow(id: 90, pid: 50, bounds: Rect(x: -1300, y: -700, w: 290, h: 232))

    func testAMenuOfTheAgentsIsClosedTheMomentTheUserPressesAKey() async throws {
        let rig = Rig()
        _ = try await rig.there()
        let mac = rig.mac
        await rig.controller.closeMenus()
        XCTAssertTrue(mac.closedMenus.isEmpty, "Without a menu there is nothing to do")
        // The agent has opened a pop-up list, and thinks about what to choose.
        mac.openMenus = [Self.menu]
        await rig.controller.closeMenus()
        XCTAssertEqual(mac.closedMenus, [50])
        XCTAssertTrue(mac.openMenus.isEmpty)

        // The user's own menus, on their own displays, are never touched, wherever the agent is.
        mac.openMenus = [DesktopWindow(id: 91, pid: Self.userApp, bounds: Rect(x: 300, y: 30, w: 200, h: 300))]
        await rig.controller.closeMenus()
        await rig.controller.watchMenus()
        XCTAssertEqual(mac.closedMenus, [50])
    }

    func testOnTheUsersDesktopNoMenuIsClosed() async throws {
        let rig = Rig()
        _ = try await rig.there()
        try await rig.controller.switchDesktop(to: .user)
        let mac = rig.mac
        // Even one that is still open on its own display, where nobody works now.
        mac.openMenus = [Self.menu, DesktopWindow(id: 91, pid: Self.userApp, bounds: Rect(x: 300, y: 30, w: 200, h: 300))]
        rig.controller.userActed()
        await rig.controller.closeMenus()
        for _ in 0..<3 {
            mac.clock += 10
            await rig.controller.watchMenus()
        }
        XCTAssertTrue(mac.closedMenus.isEmpty)
        XCTAssertEqual(mac.openMenus.count, 2)
    }

    func testAMenuThatStaysOpenIsClosedAfterFiveSecondsWhoeverTypes() async throws {
        let rig = Rig()
        _ = try await rig.there()
        let mac = rig.mac
        mac.openMenus = [Self.menu]
        await rig.controller.watchMenus()
        mac.clock += 4.9
        await rig.controller.watchMenus()
        XCTAssertTrue(mac.closedMenus.isEmpty, "A model needs a moment between opening and choosing")
        mac.clock += 0.2
        await rig.controller.watchMenus()
        XCTAssertEqual(mac.closedMenus, [50])
        // Each menu has its own five seconds.
        await rig.controller.watchMenus()
        mac.openMenus = [Self.menu]
        await rig.controller.watchMenus()
        mac.clock += 3
        await rig.controller.watchMenus()
        XCTAssertEqual(mac.closedMenus, [50])
        mac.clock += 2.1
        await rig.controller.watchMenus()
        XCTAssertEqual(mac.closedMenus, [50, 50])
    }

    func testOnlyAKeyOfTheUsersOwnCountsAsOne() {
        let detector = TakeoverDetector(ownEventTag: 7, ownPID: 99)
        let key = { (tag: Int64, pid: Int32, down: Bool, repeats: Bool) in
            TapEvent(
                kind: .keyboard(keyCode: 38, isKeyDown: down, isAutoRepeat: repeats), eventSourceUserData: tag,
                sourcePID: pid, timestamp: 1
            )
        }
        XCTAssertTrue(detector.isUsersKey(key(0, 0, true, false)))
        XCTAssertFalse(detector.isUsersKey(key(7, 0, true, false)), "What FreeSky types is not the user")
        XCTAssertFalse(detector.isUsersKey(key(0, 99, true, false)))
        XCTAssertFalse(detector.isUsersKey(key(0, 0, true, true)), "A key held down is one key")
        XCTAssertFalse(detector.isUsersKey(TapEvent(kind: .pointer(.pressed), timestamp: 1)))
    }

    // MARK: What the core is told

    func testARefusalThereIsToldApartFromAnEventThatMacOSDidNotTake() {
        let hands = Hands()
        let input = InputController(backend: hands.backend, layout: MappedKeyboardLayout.usQWERTY)
        let there = Point(x: -1300, y: -700)
        let press = { (window: HitWindow?, at: Point) -> InputDispatchStatus in
            hands.system.window = window
            if let window { hands.targets.note((window.windowID, window.pid), under: at) }
            return input.perform(.button(button: .left, down: true, at: at, clickCount: 1))
        }
        // A window on the user's display, and the menu bar of its own.
        XCTAssertEqual(press(hands.window(6, at: Rect(x: 100, y: 100, w: 600, h: 400)), there), .notThere)
        XCTAssertEqual(press(hands.window(), Point(x: -1300, y: -880)), .notThere)
        // Nothing there at all is not a refusal.
        XCTAssertEqual(press(nil, there), .failed)

        XCTAssertEqual(press(hands.window(), there), .ok)
        XCTAssertEqual(input.perform(.button(button: .left, down: false, at: there, clickCount: 1)), .ok)
        // The user has brought the application forward meanwhile.
        hands.system.keyWindow = KeyWindow(bounds: Rect(x: -1400, y: -800, w: 600, h: 400))
        XCTAssertEqual(input.perform(.text(grapheme: "a")), .ok)
        hands.system.front = 40
        XCTAssertEqual(input.perform(.text(grapheme: "b")), .notThere)
        XCTAssertEqual(input.perform(.key(key: "enter", down: true)), .notThere)
        hands.system.front = Self.userApp
        XCTAssertEqual(input.perform(.text(grapheme: "c")), .ok, "The next one is judged anew")

        // On the user's desktop nothing is ever refused for this reason.
        let here = Hands(away: false)
        let usual = InputController(backend: here.backend, layout: MappedKeyboardLayout.usQWERTY)
        here.system.window = nil
        XCTAssertEqual(usual.perform(.button(button: .left, down: true, at: there, clickCount: 1)), .failed)
        XCTAssertEqual(usual.perform(.text(grapheme: "a")), .failed)
    }

    // MARK: The host

    private final class FakeLauncher: AppLaunching, @unchecked Sendable {
        var opened: [String] = []
        func openApp(named name: String) async throws { opened.append(name) }
    }

    private final class FakeOwnDesktop: OwnDesktopControlling, @unchecked Sendable {
        let state: AgentDesktopState
        var opened: [String] = []
        var closed = 0
        var refuses = false

        init(state: AgentDesktopState) {
            self.state = state
        }

        func switchDesktop(to desktop: Desktop) async throws {
            if refuses { throw PlatformError.failed(message: "macOS did not make a display.") }
            state.current = desktop
        }

        func close() async {
            closed += 1
            state.current = .user
        }

        func openApp(named name: String) async throws { opened.append(name) }
    }

    private final class NoAccessibility: AccessibilityBackend, @unchecked Sendable {
        func activeWindow() async -> WindowInfo? { nil }
        func windowAt(_ point: Point) async -> WindowInfo? { nil }
        func elementAt(_ point: Point) async -> Element? { nil }
        func focusedElement() async -> Element? { nil }
        func elements(limit: Int) async -> [Element] { [] }
    }

    private final class NoAudio: AudioBackend, @unchecked Sendable {
        func startInput(rate: UInt32, onSamples: @escaping @Sendable ([Int16]) -> Void) async throws {}
        func stopInput() async {}
        func play(rate: UInt32, samples: [Int16]) throws {}
        func stopPlayback() async -> UInt32 { 0 }
    }

    private final class NoInput: InputPostingBackend, @unchecked Sendable {
        var isPermitted: Bool { true }
        func postPointerMove(to point: Point, dragging: MouseButton?, modifiers: CGEventFlags) -> Bool { true }
        func postMouseButton(button: MouseButton, down: Bool, at point: Point, clickCount: UInt8, modifiers: CGEventFlags) -> Bool { true }
        func postScroll(dx: Double, dy: Double) -> Bool { true }
        func postKey(keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: CGEventFlags) -> Bool { true }
        func postUnicodeText(_ text: String) -> Bool { true }
    }

    private actor NoPermissions: PermissionSystemBackend {
        func status(for permission: Permission) async -> PermissionStatus { .granted }
        func request(_ permission: Permission) async -> PermissionStatus { .granted }
        func openSystemSettings(for permission: Permission) async {}
    }

    private func dispatcher(
        _ state: AgentDesktopState, launcher: FakeLauncher, ownDesktop: FakeOwnDesktop?
    ) -> HostDispatcher {
        HostDispatcher(
            capture: ScreenCaptureManager(backend: FakeCapture(displays: [])),
            input: InputController(backend: NoInput(), layout: MappedKeyboardLayout.usQWERTY),
            accessibility: NoAccessibility(),
            audio: NoAudio(),
            permissions: PermissionCoordinator(backend: NoPermissions()),
            secrets: InMemorySecretStore(),
            appLauncher: launcher,
            desktop: state,
            ownDesktop: ownDesktop
        )
    }

    func testTheHostGoesThereOpensThereAndComesBack() async {
        let state = AgentDesktopState()
        let launcher = FakeLauncher()
        let own = FakeOwnDesktop(state: state)
        let host = dispatcher(state, launcher: launcher, ownDesktop: own)
        let ok = #"{"ok":null}"#

        var reply = await host.handleRequest(.openApp(name: "Mail")).json
        XCTAssertEqual(reply, ok)
        XCTAssertEqual(launcher.opened, ["Mail"])

        reply = await host.handleRequest(.switchDesktop(to: .own)).json
        XCTAssertEqual(reply, ok)
        reply = await host.handleRequest(.openApp(name: "Editor")).json
        XCTAssertEqual(reply, ok)
        XCTAssertEqual(own.opened, ["Editor"])
        XCTAssertEqual(launcher.opened, ["Mail"], "There nothing is opened the user's way")

        reply = await host.handleRequest(.switchDesktop(to: .user)).json
        XCTAssertEqual(reply, ok)
        _ = await host.handleRequest(.openApp(name: "Notes"))
        XCTAssertEqual(launcher.opened, ["Mail", "Notes"])

        reply = await host.handleRequest(.closeOwnDesktop).json
        XCTAssertEqual(reply, ok)
        XCTAssertEqual(own.closed, 1)

        // The reason reaches the core in words.
        own.refuses = true
        reply = await host.handleRequest(.switchDesktop(to: .own)).json
        XCTAssertTrue(reply.contains(#""kind":"failed""#) && reply.contains(#""message":"macOS did not make a display.""#), reply)
        XCTAssertEqual(state.current, .user)
    }

    func testWithoutSuchADesktopTheHostSaysSoAndIsOtherwiseWhatItWas() async {
        let state = AgentDesktopState()
        let launcher = FakeLauncher()
        let host = dispatcher(state, launcher: launcher, ownDesktop: nil)
        var reply = await host.handleRequest(.switchDesktop(to: .own)).json
        XCTAssertTrue(reply.contains(#""kind":"unsupported""#), reply)
        reply = await host.handleRequest(.switchDesktop(to: .user)).json
        XCTAssertEqual(reply, #"{"ok":null}"#)
        reply = await host.handleRequest(.closeOwnDesktop).json
        XCTAssertEqual(reply, #"{"ok":null}"#)
        _ = await host.handleRequest(.openApp(name: "Mail"))
        XCTAssertEqual(launcher.opened, ["Mail"])
        XCTAssertFalse(state.isAway)
    }
}
