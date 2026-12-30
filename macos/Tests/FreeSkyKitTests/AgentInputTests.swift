import CoreGraphics
import XCTest
@testable import FreeSkyKit

final class AgentInputTests: XCTestCase {
    private final class FakeSystem: AgentInputSystem, @unchecked Sendable {
        enum Call: Equatable {
            case prepare(Int32, UInt32?)
            case letGo(Int32)
            case mouse(MousePhase, UInt32, Point, clicks: UInt8)
            case scroll(UInt32)
            case key(UInt16, down: Bool, Int32)
            case text(String, Int32)
            case press(Point)
            case showMenu(Point)
            case borrow(Point, BorrowedAction)
            case hold
            case release
        }

        var isPermitted = true
        let ownPID: Int32 = 1
        /// Judged by the core as soon as it is there, as in every action.
        var window: HitWindow? {
            didSet { if let window { onWindow?(window) } }
        }
        var onWindow: ((HitWindow) -> Void)?
        var dragsFiles = false
        var onOwnerPress: (() -> Void)?
        var prompts: Set<Int32> = []
        var panelServices: [Int32: Int32] = [:]
        var pressWorks = true
        var onPress: (() -> Void)?
        var holdsButton = false
        var opened: [HitWindow] = []
        var offersMenu = true
        var onMenuSearch: (() -> Void)?
        var calls: [Call] = []

        /// Without the passing pointer, which is tested on its own.
        var actions: [Call] {
            calls.filter { if case .mouse(.moved, _, _, _) = $0 { false } else { true } }
        }

        func hitWindow(at point: Point) -> HitWindow? { window }
        func isSystemPrompt(pid: Int32) -> Bool { prompts.contains(pid) }
        func prepare(pid: Int32, windowID: UInt32?) { calls.append(.prepare(pid, windowID)) }
        func letGo(of target: AgentTarget) { calls.append(.letGo(target.pid)) }
        func keyboardPID(for pid: Int32) -> Int32 { panelServices[pid] ?? pid }

        func sendMouse(
            _ phase: MousePhase, button: MouseButton, to window: HitWindow, at point: Point,
            clickCount: UInt8, modifiers: CGEventFlags
        ) -> Bool {
            calls.append(.mouse(phase, window.windowID, point, clicks: clickCount))
            return true
        }

        func sendScroll(dx: Double, dy: Double, to window: HitWindow, at point: Point) -> Bool {
            calls.append(.scroll(window.windowID))
            return true
        }

        func sendKey(keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: CGEventFlags, to pid: Int32) -> Bool {
            calls.append(.key(keyCode, down: down, pid))
            return true
        }

        func sendText(_ text: String, to pid: Int32) -> Bool {
            calls.append(.text(text, pid))
            return true
        }

        func press(at point: Point, button: MouseButton, in window: HitWindow) -> Bool {
            calls.append(.press(point))
            onPress?()
            return pressWorks
        }

        func expectMenu() { opened = [] }
        func openedWindows() -> [HitWindow] { opened }
        func menuAction(at point: Point, in window: HitWindow) -> (() -> Bool)? {
            onMenuSearch?()
            guard offersMenu else { return nil }
            return { [self] in
                calls.append(.showMenu(point))
                return true
            }
        }

        func ownerHoldsButton() -> Bool { holdsButton }
        func expectDrag() {}
        func fileDragBegan() -> Bool { dragsFiles }
        func holdMouse(onPress: @escaping @Sendable () -> Void) {
            if calls.last != .hold, onOwnerPress == nil { calls.append(.hold) }
            onOwnerPress = onPress
        }
        func releaseMouse() {
            calls.append(.release)
            onOwnerPress = nil
        }

        func borrowPointer(at point: Point, for action: BorrowedAction) -> Bool {
            calls.append(.borrow(point, action))
            return true
        }
    }

    private final class Clock: @unchecked Sendable {
        var now: TimeInterval = 100
        var waited: TimeInterval = 0
        var onWait: (() -> Void)?
    }

    private let system = FakeSystem()
    private let clock = Clock()
    private let at = Point(x: 200, y: 100)

    private func make(alive: @escaping @Sendable (Int32) -> Bool = { _ in true }) -> (AgentInputBackend, AgentTargetStore) {
        let clock = clock
        let targets = AgentTargetStore(isAlive: alive)
        let backend = AgentInputBackend(
            system: system, targets: targets, clock: { clock.now }, pause: { clock.now += $0; clock.waited += $0; clock.onWait?() }
        )
        let at = at
        system.onWindow = { targets.note(($0.windowID, $0.pid), under: at) }
        return (backend, targets)
    }

    private func click(_ backend: AgentInputBackend, count: UInt8 = 1, modifiers: CGEventFlags = []) -> Bool {
        let down = backend.postMouseButton(button: .left, down: true, at: at, clickCount: count, modifiers: modifiers)
        return backend.postMouseButton(button: .left, down: false, at: at, clickCount: count, modifiers: modifiers) && down
    }

    // MARK: Target

    func testAClickMakesTheWindowUnderItTheTargetAndKeysFollowThere() {
        let (backend, targets) = make()
        system.window = HitWindow(windowID: 7, pid: 70)

        XCTAssertTrue(click(backend))
        XCTAssertTrue(backend.postUnicodeText("é"))

        XCTAssertEqual(targets.current, AgentTarget(pid: 70, windowID: 7))
        XCTAssertEqual(system.actions, [
            .prepare(70, 7), .mouse(.down, 7, at, clicks: 1), .mouse(.up, 7, at, clicks: 1),
            .prepare(70, nil), .text("é", 70),
        ])
    }

    private func judge(_ pid: Int32, _ targets: AgentTargetStore) {
        targets.noteWindow(of: pid)
        targets.noteFocus(of: pid)
    }

    func testWithoutATargetTheKeysGoToTheApplicationThatWasJudgedAndStayThere() {
        let (backend, targets) = make()
        judge(50, targets)
        XCTAssertTrue(backend.postUnicodeText("a"))
        judge(60, targets)
        XCTAssertTrue(backend.postUnicodeText("b"))
        XCTAssertEqual(targets.current?.pid, 50)
        XCTAssertEqual(system.calls.filter { if case .text = $0 { true } else { false } }, [.text("a", 50), .text("b", 50)])
    }

    func testNoApplicationGetsKeysUnlessItsWindowAndFocusWereJudged() {
        let (backend, targets) = make()
        XCTAssertFalse(backend.postUnicodeText("a"))
        targets.noteWindow(of: 50)
        XCTAssertFalse(backend.postUnicodeText("a"))
        targets.noteFocus(of: 60)
        XCTAssertFalse(backend.postUnicodeText("a"))
        XCTAssertEqual(system.calls, [])
    }

    func testWhenTheApplicationQuitsTheRestOfTheTextGoesNowhere() {
        final class Living: @unchecked Sendable { var pids: Set<Int32> = [50, 60] }
        let living = Living()
        let (backend, targets) = make(alive: { living.pids.contains($0) })
        judge(50, targets)
        XCTAssertTrue(backend.postUnicodeText("a"))
        living.pids = [60]
        // What watches for excluded applications asks for the window all the time, but judges nothing.
        targets.noteWindow(of: 60)
        XCTAssertFalse(backend.postUnicodeText("b"))
        XCTAssertFalse(backend.postKey(keyCode: 36, down: true, isModifier: false, modifiers: []))
        XCTAssertEqual(system.calls, [.prepare(50, nil), .text("a", 50)])
    }

    func testAnApplicationThatQuitIsNoTargetAnyMore() {
        let (_, targets) = make(alive: { $0 != 70 })
        targets.set(AgentTarget(pid: 70))
        XCTAssertNil(targets.current)
    }

    func testTheEndOfATaskLetsTheApplicationGo() {
        let (backend, targets) = make()
        targets.set(AgentTarget(pid: 70, windowID: 7))
        backend.finish()
        backend.finish()
        XCTAssertNil(targets.current)
        XCTAssertEqual(system.calls, [.letGo(70)])
    }

    func testKeysOfAPanelGoToTheServiceThatDrawsIt() {
        let (backend, targets) = make()
        targets.set(AgentTarget(pid: 70))
        system.panelServices[70] = 71
        XCTAssertTrue(backend.postUnicodeText("name"))
        XCTAssertEqual(system.calls, [.prepare(70, nil), .text("name", 71)])
    }

    func testAKeyIsReleasedWhereItWentDown() {
        let (backend, targets) = make()
        targets.set(AgentTarget(pid: 70))
        XCTAssertTrue(backend.postKey(keyCode: 55, down: true, isModifier: true, modifiers: .maskCommand))
        targets.set(AgentTarget(pid: 80))
        XCTAssertTrue(backend.postKey(keyCode: 55, down: false, isModifier: true, modifiers: []))
        XCTAssertEqual(system.calls, [.prepare(70, nil), .key(55, down: true, 70), .key(55, down: false, 70)])
    }

    func testTextWaitsUntilWhatAShortcutOpenedIsThere() {
        let (backend, targets) = make()
        targets.set(AgentTarget(pid: 70))
        XCTAssertTrue(backend.postUnicodeText("a"))
        XCTAssertTrue(backend.postKey(keyCode: 36, down: true, isModifier: false, modifiers: []))
        XCTAssertTrue(backend.postUnicodeText("b"))
        XCTAssertEqual(clock.waited, 0)

        XCTAssertTrue(backend.postKey(keyCode: 5, down: true, isModifier: false, modifiers: [.maskCommand, .maskShift]))
        XCTAssertTrue(backend.postUnicodeText("/"))
        XCTAssertTrue(backend.postUnicodeText("t"))
        XCTAssertEqual(clock.waited, AgentInputBackend.settleTime, accuracy: 0.001)

        system.panelServices[70] = 71
        XCTAssertTrue(backend.postKey(keyCode: 36, down: true, isModifier: false, modifiers: []))
        XCTAssertTrue(backend.postKey(keyCode: 36, down: true, isModifier: false, modifiers: []))
        XCTAssertEqual(
            clock.waited, AgentInputBackend.settleTime + AgentInputBackend.panelSettleTime, accuracy: 0.001
        )
    }

    func testStopEndsTheWaitAndNothingIsTypedAfterIt() {
        let (backend, targets) = make()
        targets.set(AgentTarget(pid: 70))
        system.panelServices[70] = 71
        XCTAssertTrue(backend.postKey(keyCode: 5, down: true, isModifier: false, modifiers: [.maskCommand]))
        let sent = system.calls.count
        clock.onWait = { [clock] in if clock.waited > 0.1 { backend.interruptWait() } }
        XCTAssertFalse(backend.postUnicodeText("/"))
        XCTAssertLessThan(clock.waited, 0.13)
        XCTAssertEqual(system.calls.count, sent)
    }

    func testStopJustBeforeTheWaitCountsUntilEverythingIsLetGo() {
        let (backend, targets) = make()
        targets.set(AgentTarget(pid: 70))
        system.panelServices[70] = 71
        XCTAssertTrue(backend.postKey(keyCode: 5, down: true, isModifier: false, modifiers: [.maskCommand]))
        backend.interruptWait()
        XCTAssertFalse(backend.postUnicodeText("/"))
        XCTAssertEqual(clock.waited, 0)

        // The next task starts afresh, and still waits for the panel.
        backend.cancelPress()
        XCTAssertTrue(backend.postUnicodeText("/"))
        XCTAssertEqual(clock.waited, AgentInputBackend.panelSettleTime, accuracy: 0.001)

        // Nor does it outlive the wait it was about.
        backend.interruptWait()
        clock.now += 1
        XCTAssertTrue(backend.postKey(keyCode: 5, down: true, isModifier: false, modifiers: [.maskCommand]))
        XCTAssertTrue(backend.postUnicodeText("/"))
    }

    func testStopReachesAKeyThatIsWaitingWithTheControllerLocked() {
        let (backend, targets) = make()
        let input = InputController(backend: backend, layout: MappedKeyboardLayout.usQWERTY)
        targets.set(AgentTarget(pid: 70))
        system.panelServices[70] = 71
        XCTAssertEqual(input.perform(.key(key: "g", down: true)), .ok)
        let sent = system.calls.count
        let interrupted = expectation(description: "the stop does not wait for the key")
        clock.onWait = { [clock] in
            clock.onWait = nil
            DispatchQueue.global().async {
                input.interruptWait()
                interrupted.fulfill()
            }
            self.wait(for: [interrupted], timeout: 5)
        }
        XCTAssertEqual(input.perform(.text(grapheme: "/")), .failed)
        XCTAssertLessThan(clock.waited, 0.05)
        XCTAssertEqual(system.calls.count, sent)
    }

    // MARK: What must never be touched

    func testPromptsOfMacOSAndFreeSkyItselfGetNothing() {
        let (backend, targets) = make()
        system.prompts = [90]
        for pid: Int32 in [90, system.ownPID] {
            system.window = HitWindow(windowID: 9, pid: pid, layer: 8)
            XCTAssertFalse(click(backend))
            XCTAssertTrue(backend.postPointerMove(to: at, dragging: nil, modifiers: []))
            XCTAssertFalse(backend.postScroll(dx: 0, dy: 3))
            targets.clear()
            judge(pid, targets)
            XCTAssertFalse(backend.postUnicodeText("a"))
            XCTAssertFalse(backend.postKey(keyCode: 36, down: true, isModifier: false, modifiers: []))
            targets.clear()
        }
        XCTAssertEqual(system.calls, [])
    }

    func testAPromptOfMacOSWithinAnApplicationGetsNothing() {
        let (backend, targets) = make()
        system.prompts = [90]
        system.window = HitWindow(windowID: 7, pid: 70, hostPID: 90)
        XCTAssertFalse(click(backend))
        targets.set(AgentTarget(pid: 70))
        system.panelServices[70] = 90
        XCTAssertFalse(backend.postUnicodeText("a"))
        XCTAssertFalse(backend.postKey(keyCode: 36, down: true, isModifier: false, modifiers: []))
        XCTAssertEqual(system.calls, [])
    }

    func testADialogInFrontGetsNoKeysWhileTheAgentWorksSomewhereElse() {
        let (backend, targets) = make()
        system.prompts = [90]
        targets.set(AgentTarget(pid: 70))
        XCTAssertTrue(backend.postKey(keyCode: 36, down: true, isModifier: false, modifiers: []))
        XCTAssertEqual(system.calls, [.prepare(70, nil), .key(36, down: true, 70)])
    }

    // MARK: Routes

    func testRoutes() {
        XCTAssertEqual(DeliveryRoute.choose(for: HitWindow(windowID: 1, pid: 2)), .posted)
        XCTAssertEqual(DeliveryRoute.choose(for: HitWindow(windowID: 1, pid: 2, layer: 101)), .posted)
        XCTAssertEqual(DeliveryRoute.choose(for: HitWindow(windowID: 1, pid: 2, layer: -2_147_483_603)), .posted)
        XCTAssertEqual(DeliveryRoute.choose(for: HitWindow(windowID: 1, pid: 2, hostPID: 71)), .pressed)
        XCTAssertEqual(DeliveryRoute.choose(for: HitWindow(windowID: 1, pid: 2, layer: 1000, isVeiledMenu: true)), .pressed)
        for layer in [20, 24, 25] {
            XCTAssertEqual(DeliveryRoute.choose(for: HitWindow(windowID: 1, pid: 2, layer: layer)), .pressed)
        }
    }

    func testAMenuKeepsItsWindowAsTheTargetAndIsNotDisturbedByFocus() {
        let (backend, targets) = make()
        targets.set(AgentTarget(pid: 70, windowID: 7))
        system.window = HitWindow(windowID: 8, pid: 70, layer: HitWindow.popUpMenuLayer)
        XCTAssertTrue(click(backend))
        XCTAssertEqual(targets.current, AgentTarget(pid: 70, windowID: 7))
        XCTAssertEqual(system.actions, [.mouse(.down, 8, at, clicks: 1), .mouse(.up, 8, at, clicks: 1)])
    }

    func testTheSecondClickOfADoubleClickFollowsAtOnce() {
        let (backend, _) = make()
        system.window = HitWindow(windowID: 7, pid: 70)
        XCTAssertTrue(click(backend))
        XCTAssertTrue(click(backend, count: 2))
        XCTAssertEqual(system.actions.filter { $0 == .prepare(70, 7) }.count, 1)
        XCTAssertEqual(system.actions.last, .mouse(.up, 7, at, clicks: 2))
    }

    func testThePanelIsPressedThroughAccessibilityOnceAtTheRelease() {
        let (backend, _) = make()
        system.window = HitWindow(windowID: 7, pid: 70, hostPID: 71)
        XCTAssertTrue(backend.postMouseButton(button: .left, down: true, at: at, clickCount: 1, modifiers: []))
        XCTAssertEqual(system.calls, [])
        XCTAssertTrue(backend.postMouseButton(button: .left, down: false, at: at, clickCount: 1, modifiers: []))
        XCTAssertEqual(system.calls, [.press(at)])
    }

    func testThePointerIsBorrowedOnlyWhenPressingFails() {
        let (backend, _) = make()
        system.window = HitWindow(windowID: 7, pid: 70, layer: 24)
        system.pressWorks = false
        XCTAssertTrue(click(backend))
        XCTAssertEqual(system.calls, [.press(at), .borrow(at, .click(.left, clickCount: 1, modifiers: []))])
    }

    func testNothingIsPressedWhenSomethingElseCameUpMeanwhile() {
        let (backend, _) = make()
        let panel = HitWindow(windowID: 7, pid: 70, hostPID: 71)
        let other = HitWindow(windowID: 9, pid: 80)
        system.window = panel
        XCTAssertTrue(backend.postMouseButton(button: .left, down: true, at: at, clickCount: 1, modifiers: []))
        system.onWindow = nil
        system.window = other
        XCTAssertFalse(backend.postMouseButton(button: .left, down: false, at: at, clickCount: 1, modifiers: []))
        XCTAssertEqual(system.calls, [])

        // Or while Accessibility tried.
        system.window = panel
        system.pressWorks = false
        system.onPress = { [system] in system.window = other }
        XCTAssertFalse(click(backend))
        XCTAssertEqual(system.calls, [.press(at)])
    }

    func testAClickNeedsTheWindowThatWasJudgedUnderThePoint() {
        let (backend, targets) = make()
        system.onWindow = nil
        system.window = HitWindow(windowID: 7, pid: 70)
        XCTAssertFalse(click(backend), "nothing was judged")
        for other in [(UInt32(9), Int32(80)), (9, 70), (7, 80)] {
            targets.note((other.0, other.1), under: at)
            XCTAssertFalse(click(backend))
        }
        targets.note((7, 70), under: at)
        targets.note(nil, under: at)
        XCTAssertFalse(click(backend), "it is not known any more")
        XCTAssertEqual(system.calls, [])
        targets.note((7, 70), under: at)
        XCTAssertTrue(click(backend))
    }

    func testAccessibilityHasNoDoubleClickSoThePointerIsBorrowed() {
        let (backend, _) = make()
        system.window = HitWindow(windowID: 7, pid: 70, hostPID: 71)
        XCTAssertTrue(click(backend, count: 2))
        XCTAssertEqual(system.calls, [.borrow(at, .click(.left, clickCount: 2, modifiers: []))])
    }

    func testThePointerIsNeverBorrowedWhileTheOwnerHoldsAButton() {
        let (backend, _) = make()
        system.window = HitWindow(windowID: 7, pid: 70, hostPID: 71)
        system.pressWorks = false
        system.holdsButton = true
        XCTAssertFalse(click(backend))
        XCTAssertTrue(backend.postPointerMove(to: at, dragging: nil, modifiers: []))
        XCTAssertFalse(backend.postScroll(dx: 0, dy: 3))
        XCTAssertEqual(system.calls, [.press(at)])
    }

    // MARK: Menus

    private func rightClick(_ backend: AgentInputBackend, modifiers: CGEventFlags = []) -> Bool {
        let down = backend.postMouseButton(button: .right, down: true, at: at, clickCount: 1, modifiers: modifiers)
        return backend.postMouseButton(button: .right, down: false, at: at, clickCount: 1, modifiers: modifiers) && down
    }

    func testAMenuThatDoesNotOpenForTheClickIsAskedForThroughAccessibility() {
        let (backend, targets) = make()
        system.window = HitWindow(windowID: 7, pid: 70)
        XCTAssertTrue(rightClick(backend))
        XCTAssertEqual(system.actions, [
            .prepare(70, 7), .mouse(.down, 7, at, clicks: 1), .mouse(.up, 7, at, clicks: 1), .showMenu(at),
        ])
        XCTAssertEqual(clock.waited, AgentInputBackend.menuTime, accuracy: 0.03)
        XCTAssertEqual(targets.current, AgentTarget(pid: 70, windowID: 7))

        // The click was sent all the same.
        system.calls = []
        system.offersMenu = false
        XCTAssertTrue(rightClick(backend))
        XCTAssertFalse(system.calls.contains(.showMenu(at)))
    }

    func testAMenuThatOpensIsNotAskedForAgainBecauseThatWouldCloseIt() {
        let (backend, _) = make()
        system.window = HitWindow(windowID: 7, pid: 70)
        // Its own, wherever it lies, or one that a service draws for it.
        for menu in [HitWindow(windowID: 8, pid: 70, layer: 1000), HitWindow(windowID: 8, pid: 71, layer: 101)] {
            clock.waited = 0
            clock.onWait = { [system, clock] in if clock.waited > 0.1 { system.opened = [menu] } }
            XCTAssertTrue(rightClick(backend))
            XCTAssertFalse(system.calls.contains(.showMenu(at)))
            XCTAssertLessThan(clock.waited, 0.2, "nobody waits longer than the menu takes")
        }
        // A slow application had not even seen the click when the time was up.
        clock.onWait = nil
        system.onMenuSearch = { [system] in system.opened = [HitWindow(windowID: 8, pid: 70, layer: 101)] }
        XCTAssertTrue(rightClick(backend))
        XCTAssertFalse(system.calls.contains(.showMenu(at)))
        // What another application shows meanwhile is not this menu.
        system.onMenuSearch = nil
        clock.onWait = { [system] in system.opened = [HitWindow(windowID: 8, pid: 99, layer: 25)] }
        XCTAssertTrue(rightClick(backend))
        XCTAssertTrue(system.calls.contains(.showMenu(at)))
    }

    func testOnlyAPlainRightClickAsksForAMenuAndNotAfterAStop() {
        let (backend, _) = make()
        system.window = HitWindow(windowID: 7, pid: 70)
        XCTAssertTrue(click(backend))
        XCTAssertTrue(rightClick(backend, modifiers: .maskShift))
        XCTAssertEqual(clock.waited, 0)
        clock.onWait = { backend.interruptWait() }
        XCTAssertTrue(rightClick(backend))
        backend.cancelPress()
        // Also while the application is asked for it.
        clock.onWait = nil
        system.onMenuSearch = { backend.interruptWait() }
        XCTAssertTrue(rightClick(backend))
        backend.cancelPress()
        XCTAssertFalse(system.calls.contains(.showMenu(at)))
        system.onMenuSearch = nil
        XCTAssertTrue(rightClick(backend))
        XCTAssertTrue(system.calls.contains(.showMenu(at)), "the stop was about the earlier click")
        system.calls = []
        // Or something else came up at the place.
        clock.onWait = { [system] in
            system.onWindow = nil
            system.window = HitWindow(windowID: 9, pid: 80)
        }
        XCTAssertTrue(rightClick(backend))
        XCTAssertFalse(system.calls.contains(.showMenu(at)))
    }

    func testAnEntryOfAVeiledMenuIsPressedAndNeverClickedThrough() {
        let (backend, targets) = make()
        targets.set(AgentTarget(pid: 70, windowID: 7))
        system.window = HitWindow(windowID: 8, pid: 70, layer: 1000, isVeiledMenu: true)
        XCTAssertTrue(click(backend))
        XCTAssertEqual(system.calls, [.press(at)], "no focus, which would close it, and no events")
        XCTAssertEqual(targets.current, AgentTarget(pid: 70, windowID: 7))

        system.pressWorks = false
        XCTAssertFalse(click(backend), "a borrowed pointer would click what lies below")
        XCTAssertTrue(backend.postPointerMove(to: at, dragging: nil, modifiers: []))
        XCTAssertFalse(backend.postScroll(dx: 0, dy: 3))
        XCTAssertEqual(system.calls, [.press(at), .press(at)])
    }

    func testEscapeReachesTheMenuOfTheDockAndOnlyWhileItIsOpen() {
        let (backend, targets) = make()
        let escape = AgentInputBackend.escapeKey
        let press = {
            backend.postKey(keyCode: escape, down: true, isModifier: false, modifiers: [])
                && backend.postKey(keyCode: escape, down: false, isModifier: false, modifiers: [])
        }
        system.window = HitWindow(windowID: 25, pid: 30, layer: 20)
        system.onPress = { [system] in system.opened = [HitWindow(windowID: 26, pid: 31, layer: 101)] }
        XCTAssertTrue(rightClick(backend))
        judge(50, targets)
        XCTAssertTrue(press())
        XCTAssertEqual(system.calls, [.press(at), .key(escape, down: true, 31), .key(escape, down: false, 31)])

        system.opened = []
        system.calls = []
        XCTAssertTrue(press())
        XCTAssertEqual(system.calls, [.prepare(50, nil), .key(escape, down: true, 50), .key(escape, down: false, 50)])
    }

    func testAfterTheDockTheWorkGoesOnInWhatCameForward() {
        let (backend, targets) = make()
        targets.set(AgentTarget(pid: 70))
        system.window = HitWindow(windowID: 25, pid: 30, layer: 20)
        XCTAssertTrue(click(backend))
        XCTAssertNil(targets.current)
    }

    func testADragStaysWithTheWindowItBeganIn() {
        let (backend, targets) = make()
        system.window = HitWindow(windowID: 7, pid: 70)
        let to = Point(x: 400, y: 300)
        targets.note((8, 80), under: to)
        XCTAssertTrue(backend.postMouseButton(button: .left, down: true, at: at, clickCount: 1, modifiers: []))
        system.window = HitWindow(windowID: 8, pid: 80)
        XCTAssertTrue(backend.postPointerMove(to: to, dragging: .left, modifiers: []))
        XCTAssertTrue(backend.postMouseButton(button: .left, down: false, at: to, clickCount: 1, modifiers: []))
        XCTAssertEqual(system.actions, [
            .prepare(70, 7), .mouse(.down, 7, at, clicks: 1), .hold,
            .mouse(.dragged, 7, to, clicks: 1), .mouse(.up, 7, to, clicks: 1), .release,
        ])
    }

    private func beginDrag(files: Bool) -> AgentInputBackend {
        let (backend, _) = make()
        system.window = HitWindow(windowID: 7, pid: 70)
        system.dragsFiles = files
        XCTAssertTrue(backend.postMouseButton(button: .left, down: true, at: at, clickCount: 1, modifiers: []))
        for step in 1...50 {
            clock.now += 0.008
            XCTAssertTrue(backend.postPointerMove(to: Point(x: 200 + Double(step), y: 100), dragging: .left, modifiers: []))
        }
        return backend
    }

    func testTheRealMouseIsHeldBackAsLongAsFilesAreDraggedAndNoLongerForText() {
        _ = beginDrag(files: true)
        XCTAssertFalse(system.calls.contains(.release))
        system.calls = []
        system.onOwnerPress = nil
        _ = beginDrag(files: false)
        XCTAssertEqual(system.calls.filter { $0 == .release }.count, 1)
        XCTAssertNil(system.onOwnerPress)
    }

    private let takenBack: [FakeSystem.Call] = [
        .mouse(.dragged, 7, Point(x: 200, y: 100), clicks: 1), .mouse(.up, 7, Point(x: 200, y: 100), clicks: 1), .release,
    ]

    func testAButtonOfTheOwnerTakesTheDragBack() {
        let backend = beginDrag(files: true)
        system.calls = []
        system.onOwnerPress?()
        XCTAssertEqual(system.calls, takenBack)
        XCTAssertFalse(backend.postPointerMove(to: at, dragging: .left, modifiers: []))
        XCTAssertFalse(backend.postMouseButton(button: .left, down: false, at: at, clickCount: 1, modifiers: []))
        XCTAssertEqual(system.calls, takenBack)
    }

    func testNothingIsDroppedOnWhatWasNotJudged() {
        let to = Point(x: 250, y: 100)
        for now in [HitWindow(windowID: 9, pid: 80), HitWindow(windowID: 9, pid: 90), nil] {
            system.prompts = [90]
            let backend = beginDrag(files: true)
            system.calls = []
            system.onWindow = nil
            system.window = now
            XCTAssertFalse(backend.postMouseButton(button: .left, down: false, at: to, clickCount: 1, modifiers: []))
            XCTAssertEqual(system.calls, takenBack)
        }
    }

    func testStoppingTakesTheDragBack() {
        let backend = beginDrag(files: true)
        system.calls = []
        backend.cancelPress()
        XCTAssertFalse(backend.postMouseButton(button: .left, down: false, at: Point(x: 250, y: 100), clickCount: 1, modifiers: []))
        XCTAssertEqual(system.calls, takenBack)
    }

    func testNoDragBeginsWhileTheOwnerHoldsAButton() {
        let (backend, _) = make()
        system.window = HitWindow(windowID: 7, pid: 70)
        XCTAssertTrue(backend.postMouseButton(button: .left, down: true, at: at, clickCount: 1, modifiers: []))
        system.holdsButton = true
        XCTAssertFalse(backend.postPointerMove(to: Point(x: 300, y: 300), dragging: .left, modifiers: []))
    }

    func testAPassingPointerIsNotToldAtEveryStep() {
        let (backend, _) = make()
        system.window = HitWindow(windowID: 7, pid: 70)
        for step in 0..<10 {
            clock.now += 0.008
            XCTAssertTrue(backend.postPointerMove(to: Point(x: Double(step), y: 0), dragging: nil, modifiers: []))
        }
        XCTAssertEqual(system.calls.count, 3)
    }

    // MARK: Stop

    private func stop(whileOver window: HitWindow, then expected: [FakeSystem.Call]) {
        let (backend, _) = make()
        let input = InputController(backend: backend, layout: MappedKeyboardLayout(unshifted: [:], shifted: [:]))
        system.window = window
        XCTAssertEqual(input.perform(.button(button: .left, down: true, at: at, clickCount: 1)), .ok)
        system.calls = []
        input.releaseAll()
        input.releaseAll()
        XCTAssertEqual(system.calls, expected)
        XCTAssertEqual(input.currentHeldButtons, [])
    }

    func testStoppingLeavesNoButtonPressed() {
        stop(whileOver: HitWindow(windowID: 7, pid: 70), then: [.mouse(.up, 7, at, clicks: 1)])
    }

    func testStoppingDoesNotPressWhatWasNotPressedYet() {
        stop(whileOver: HitWindow(windowID: 7, pid: 70, hostPID: 71), then: [])
    }

    func testEveryPressIsShown() {
        final class Shown: @unchecked Sendable { var points: [Point] = [] }
        let shown = Shown()
        let (backend, _) = make()
        let layout = MappedKeyboardLayout(unshifted: [:], shifted: [:])
        let input = InputController(backend: backend, layout: layout, onPress: { shown.points.append($0) })
        system.window = HitWindow(windowID: 7, pid: 70)
        _ = input.perform(.button(button: .left, down: true, at: at, clickCount: 1))
        _ = input.perform(.button(button: .left, down: false, at: at, clickCount: 1))
        XCTAssertEqual(shown.points, [at])
    }
}

final class TakeoverRuleTests: XCTestCase {
    private final class Around: TakeoverSurroundings, @unchecked Sendable {
        var targetPID: Int32? = 70
        var frontmostPID: Int32? = 50
        var ownWindowHasKeyboard = false
        var under: Int32? = 50
        func pidUnderPointer(at point: Point) -> Int32? { under }
        func isMuteShortcut(keyCode: UInt16, modifiers: ShortcutModifiers) -> Bool {
            keyCode == 49 && modifiers == [.option, .shift]
        }
    }

    private let around = Around()
    private var time: TimeInterval = 0

    private func detector() -> TakeoverDetector { TakeoverDetector(ownPID: 1, surroundings: around) }

    private func pointer(_ use: PointerUse) -> TapEvent {
        TapEvent(kind: .pointer(use), location: Point(x: 5, y: 5), timestamp: 1)
    }

    private func key(_ code: UInt16 = 0, at time: TimeInterval = 1) -> TapEvent {
        TapEvent(kind: .keyboard(keyCode: code, isKeyDown: true, isAutoRepeat: false), timestamp: time)
    }

    func testMovingTheMouseNeverCounts() {
        var detector = detector()
        around.under = 70
        XCTAssertEqual(detector.process(pointer(.moved)), .ignore)
    }

    func testClickAndScrollCountOnlyInTheApplicationTheAgentWorksIn() {
        var detector = detector()
        for use in [PointerUse.pressed, .dragged, .scrolled] {
            XCTAssertEqual(detector.process(pointer(use)), .ignore)
        }
        around.under = 70
        for use in [PointerUse.pressed, .dragged, .scrolled] {
            XCTAssertEqual(detector.process(pointer(use)), .activity(.pointer))
        }
    }

    func testWhenItIsNotKnownWhereTheOwnerClickedItCounts() {
        var detector = detector()
        around.under = nil
        XCTAssertEqual(detector.process(pointer(.pressed)), .activity(.pointer))
        around.frontmostPID = nil
        XCTAssertEqual(detector.process(key()), .activity(.keyboard))
    }

    func testADragCountsWhereItBegan() {
        var detector = detector()
        XCTAssertEqual(detector.process(pointer(.pressed)), .ignore)
        around.under = 70
        XCTAssertEqual(detector.process(pointer(.dragged)), .ignore)
    }

    func testAKeyCountsOnlyWhileThatApplicationIsInFront() {
        var detector = detector()
        XCTAssertEqual(detector.process(key()), .ignore)
        XCTAssertEqual(detector.process(TapEvent(kind: .modifierChanged, timestamp: 1)), .ignore)
        around.frontmostPID = 70
        XCTAssertEqual(detector.process(key()), .activity(.keyboard))
    }

    func testMutingDoesNotCount() {
        var detector = detector()
        around.frontmostPID = 70
        func space(_ modifiers: ShortcutModifiers) -> TapEvent {
            TapEvent(
                kind: .keyboard(keyCode: 49, isKeyDown: true, isAutoRepeat: false), modifiers: modifiers, timestamp: 1
            )
        }
        // The keys that are held for it go down first.
        XCTAssertEqual(detector.process(TapEvent(kind: .modifierChanged, timestamp: 1)), .ignore)
        XCTAssertEqual(detector.process(space([.option, .shift])), .ignore)
        XCTAssertEqual(detector.process(space([.shift])), .activity(.keyboard))
        // Where the agent shares the owner's keyboard, a key that is held changes what it types.
        var shared = TakeoverDetector(ownPID: 1)
        XCTAssertEqual(shared.process(TapEvent(kind: .modifierChanged, timestamp: 1)), .activity(.keyboard))
        XCTAssertEqual(shared.process(space([.option, .shift])), .activity(.keyboard))
    }

    func testTypingToFreeSkyDoesNotCount() {
        var detector = detector()
        around.frontmostPID = 70
        around.ownWindowHasKeyboard = true
        XCTAssertEqual(detector.process(key()), .ignore)
    }

    func testNothingCountsBeforeTheAgentHasATarget() {
        var detector = detector()
        around.targetPID = nil
        around.under = nil
        around.frontmostPID = nil
        XCTAssertEqual(detector.process(pointer(.pressed)), .ignore)
        XCTAssertEqual(detector.process(pointer(.scrolled)), .ignore)
        XCTAssertEqual(detector.process(key()), .ignore)
    }

    func testEscapeTwiceStopsWhateverIsInFront() {
        for (target, ownKeyboard) in [(Int32?.none, false), (70, false), (70, true)] {
            var detector = detector()
            around.targetPID = target
            around.ownWindowHasKeyboard = ownKeyboard
            XCTAssertEqual(detector.process(key(TakeoverDetector.escapeKeyCode, at: 1)), .ignore)
            XCTAssertEqual(detector.process(key(TakeoverDetector.escapeKeyCode, at: 1.4)), .activity(.emergencyStop))
        }
    }

    func testOwnEventsAreKnownByTagAndByProcess() {
        var detector = detector()
        around.under = 70
        let tagged = TapEvent(
            kind: .pointer(.pressed), eventSourceUserData: InputController.injectedEventTag, timestamp: 1
        )
        XCTAssertEqual(detector.process(tagged), .ignore)
        XCTAssertEqual(detector.process(TapEvent(kind: .pointer(.pressed), sourcePID: 1, timestamp: 1)), .ignore)
        XCTAssertEqual(detector.process(TapEvent(kind: .pointer(.pressed), sourcePID: 2, timestamp: 1)), .activity(.pointer))
    }
}
