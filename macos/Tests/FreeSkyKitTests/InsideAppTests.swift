import CoreGraphics
import XCTest
@testable import FreeSkyKit

/// The rules of working inside one application, each with a stand-in for macOS.
final class InsideAppTests: XCTestCase {
    private static let usersApp: Int32 = 10
    private static let browser: Int32 = 30
    private static let home = Rect(x: 400, y: 200, w: 800, h: 600)

    private final class FakeMac: InsideSystem, @unchecked Sendable {
        var clock: TimeInterval = 100
        var later: [(at: TimeInterval, run: () -> Void)] = []
        var meanwhile: [(at: TimeInterval, run: @Sendable () async -> Void)] = []

        var apps: [String: FoundApp] = [:]
        var running: Set<Int32> = [InsideAppTests.usersApp]
        var front: Int32? = InsideAppTests.usersApp
        var launches: [String] = []
        var launchedPID: Int32 = 50
        var activated: [Int32] = []
        var userHasJustChosen = false
        var excluded: Set<String> = []
        var offLimits: Set<String> = []
        var promptPIDs: Set<Int32> = []
        func isOffLimits(pid: Int32?, bundleID: String) -> Bool {
            offLimits.contains(bundleID) || pid.map(promptPIDs.contains) ?? false
        }
        var userIdle: TimeInterval = 60

        var all: [Int32: [AppWindow]] = [:]
        var keys: [Int32: UInt32] = [:]
        var asksForNew: [Int32] = []
        var onNewWindow: ((Int32) -> Bool)?
        var sheets: [UInt32: Rect] = [:]

        var roles: [String] = []
        var focusWorks = true
        var events: [String] = []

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

        func windows(of pid: Int32) -> [AppWindow] { all[pid] ?? [] }
        func keyWindow(of pid: Int32) -> UInt32? { keys[pid] }

        func openNewWindow(in pid: Int32) -> Bool {
            asksForNew.append(pid)
            return onNewWindow?(pid) ?? false
        }

        func bounds(of window: UInt32) -> Rect? {
            sheets[window] ?? all.values.joined().first { $0.id == window }?.bounds
        }

        func title(of window: UInt32, pid: Int32) -> String { "Window \(window)" }

        func window(of pid: Int32, at point: Point) -> UInt32? {
            if let sheet = sheets.first(where: { $0.value.contains(point) }) { return sheet.key }
            return all[pid]?.first { $0.bounds.contains(point) }?.id
        }

        func prepare(pid: Int32, window: UInt32) { events.append("prepare \(pid) \(window)") }
        func letGo(pid: Int32, window: UInt32) { events.append("let go \(pid)") }

        func mouse(
            _ kind: InsideMouse, pid: Int32, window: UInt32, at point: Point, local: Point, clickState: Int, phase: Int
        ) -> Bool {
            events.append("\(kind) \(window) screen \(Int(point.x)),\(Int(point.y)) local \(Int(local.x)),\(Int(local.y)) x\(clickState)")
            return true
        }

        func scroll(dx: Double, dy: Double, pid: Int32, window: UInt32, at point: Point, local: Point) -> Bool {
            events.append("scroll \(window) local \(Int(local.x)),\(Int(local.y))")
            return true
        }

        func key(keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: UInt64, pid: Int32) -> Bool {
            events.append("key \(keyCode) \(down ? "down" : "up") \(pid)")
            return true
        }

        func text(_ text: String, pid: Int32) -> Bool {
            events.append("text \(text) \(pid)")
            return true
        }

        func role(at point: Point, pid: Int32) -> String? { roles.isEmpty ? "AXButton" : roles.removeFirst() }

        func focus(at point: Point, pid: Int32) -> Bool {
            events.append("focus \(Int(point.x)),\(Int(point.y))")
            return focusWorks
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

        func wait(_ seconds: TimeInterval) { clock += seconds }

        func app(_ name: String, pid: Int32? = nil) {
            apps[name] = FoundApp(name: name, bundleID: "test." + name, url: URL(fileURLWithPath: "/Applications/\(name).app"), pid: pid)
            if let pid { running.insert(pid) }
        }

        /// A browser the user has open, with one window that has its keyboard.
        func openBrowser() {
            app("Browser", pid: InsideAppTests.browser)
            all[InsideAppTests.browser] = [AppWindow(id: 1, bounds: InsideAppTests.home)]
            keys[InsideAppTests.browser] = 1
        }

        /// What was sent, without the preparing.
        var sent: [String] { events.filter { !$0.hasPrefix("prepare") } }
    }

    private final class Counter: @unchecked Sendable {
        private let lock = NSLock()
        private var value = 0
        func add() { lock.withLock { value += 1 } }
        var count: Int { lock.withLock { value } }
    }

    private struct Rig {
        let mac = FakeMac()
        let place = AgentPlace()
        let targets = AgentTargetStore(isAlive: { _ in true })
        let changes = Counter()
        let controller: InsideController
        let hands: InsideInputBackend

        init() {
            let (changes, mac) = (self.changes, self.mac)
            controller = InsideController(
                system: mac, place: place, targets: targets, onChange: { changes.add() },
                isExcluded: { mac.excluded.contains($0) }, watches: false
            )
            hands = InsideInputBackend(system: mac, place: place)
        }

        /// Inside the user's browser, as after `work_inside`.
        func inside() async throws {
            mac.openBrowser()
            _ = try await controller.workInside("Browser")
            mac.events = []
        }

        /// As the core does it: press and let go at a point of the picture.
        func click(_ point: Point, count: UInt8 = 1) -> Bool {
            // A press that was refused is not let go of.
            guard hands.postMouseButton(button: .left, down: true, at: point, clickCount: count, modifiers: []) else { return false }
            return hands.postMouseButton(button: .left, down: false, at: point, clickCount: count, modifiers: [])
        }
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

    // MARK: Going inside

    func testItTakesTheWindowThatHasTheApplicationsKeyboardAndChangesNothing() async throws {
        let rig = Rig()
        let mac = rig.mac
        mac.openBrowser()
        mac.all[Self.browser]?.append(AppWindow(id: 2, bounds: Rect(x: 50, y: 50, w: 600, h: 400)))
        mac.keys[Self.browser] = 2
        mac.running.insert(20)
        rig.targets.set(AgentTarget(pid: 20, windowID: 9))
        let window = try await rig.controller.workInside("Browser")
        XCTAssertEqual(window, WindowInfo(appId: "test.Browser", appName: "Browser", title: "Window 2", bounds: Rect(x: 50, y: 50, w: 600, h: 400)))
        XCTAssertEqual(rig.place.inside, InsideWindow(pid: Self.browser, windowID: 2, appID: "test.Browser", appName: "Browser"))
        XCTAssertEqual(rig.targets.current, AgentTarget(pid: Self.browser, windowID: 2))
        // The user's application was neither started nor brought forward, and no window was opened.
        XCTAssertTrue(mac.launches.isEmpty && mac.activated.isEmpty && mac.asksForNew.isEmpty)
        XCTAssertEqual(mac.front, Self.usersApp)

        await rig.controller.leave()
        XCTAssertNil(rig.place.inside)
        XCTAssertNil(rig.place.pictured)
        XCTAssertEqual(rig.targets.current, AgentTarget(pid: 20, windowID: 9), "Back where it was on the whole screen")
        XCTAssertEqual(mac.events, ["let go \(Self.browser)"])
    }

    func testWithoutAWindowToWorkInItOpensOneOrSaysSo() async throws {
        // Minimised, or on another desktop: those are the user's to bring back.
        for hidden in [AppWindow(id: 1, bounds: Self.home, isMinimised: true), AppWindow(id: 1, bounds: Self.home, isOnScreen: false)] {
            let rig = Rig()
            let mac = rig.mac
            mac.app("Browser", pid: Self.browser)
            mac.all[Self.browser] = [hidden]
            mac.keys[Self.browser] = 1
            mac.onNewWindow = { pid in
                mac.later.append((mac.clock + 0.3, { mac.all[pid]?.append(AppWindow(id: 2, bounds: InsideAppTests.home)) }))
                return true
            }
            let window = try await rig.controller.workInside("Browser")
            XCTAssertEqual(mac.asksForNew, [Self.browser])
            XCTAssertEqual(rig.place.inside?.windowID, 2)
            XCTAssertEqual(window.title, "Window 2")
            XCTAssertEqual(mac.all[Self.browser]?.first, hidden, "The user's window is as it was")
        }

        // It has no such menu item, or the item opens nothing.
        for answers in [false, true] {
            let rig = Rig()
            rig.mac.app("Browser", pid: Self.browser)
            rig.mac.onNewWindow = { _ in answers }
            rig.targets.set(AgentTarget(pid: 20))
            let began = rig.mac.clock
            let said = await message { _ = try await rig.controller.workInside("Browser") }
            XCTAssertTrue(said.contains("no window to work in") && said.contains("whole screen"), said)
            XCTAssertLessThan(rig.mac.clock - began, 6)
            XCTAssertNil(rig.place.inside)
            XCTAssertEqual(rig.targets.current?.pid, 20, "Nothing has changed")
        }
    }

    func testAnApplicationThatDoesNotRunIsStartedAndDoesNotStayInFront() async throws {
        let rig = Rig()
        let (mac, controller) = (rig.mac, rig.controller)
        mac.app("Editor")
        // Half a second after its start it shows a window and comes forward.
        mac.later.append((mac.clock + 0.5, {
            mac.all[50] = [AppWindow(id: 7, bounds: InsideAppTests.home)]
            mac.keys[50] = 7
            mac.front = 50
            controller.activated(pid: 50, bundleID: "test.Editor")
        }))
        let began = mac.clock
        let window = try await controller.workInside("Editor")
        XCTAssertEqual(mac.launches, ["Editor"])
        XCTAssertEqual(mac.activated, [Self.usersApp], "The front place went back at once, to who had it")
        XCTAssertEqual(window.appId, "test.Editor")
        XCTAssertLessThan(mac.clock - began, 15)
        // A moment later it comes forward once more by itself, while the user is typing.
        mac.clock += 1
        mac.front = 50
        controller.activated(pid: 50, bundleID: "test.Editor")
        XCTAssertEqual(mac.activated, [Self.usersApp, Self.usersApp])
    }

    func testAnApplicationThatShowsNoWindowIsAskedForOneAndElseTheModelIsTold() async throws {
        let rig = Rig()
        let mac = rig.mac
        mac.app("Editor")
        mac.onNewWindow = { pid in
            mac.all[pid] = [AppWindow(id: 7, bounds: InsideAppTests.home)]
            return true
        }
        _ = try await rig.controller.workInside("Editor")
        XCTAssertEqual(mac.asksForNew, [50])

        let silent = Rig()
        silent.mac.app("Editor")
        let began = silent.mac.clock
        let said = await message { _ = try await silent.controller.workInside("Editor") }
        XCTAssertTrue(said.contains("no window to work in"), said)
        XCTAssertEqual(silent.mac.asksForNew, [50], "Asked once, not again and again")
        XCTAssertLessThanOrEqual(silent.mac.clock - began, 13, "The core waits 15 s")
        XCTAssertNil(silent.place.inside)
    }

    func testWhereTheAgentMustNotWorkNothingIsStartedOrOpened() async throws {
        // FreeSky itself, a window in which macOS asks for a password, an application the user has excluded.
        for (forbid, words) in [
            ({ (mac: FakeMac) in mac.offLimits = ["test.Editor", "test.Browser"] }, "Only the user"),
            ({ (mac: FakeMac) in mac.promptPIDs = [50, InsideAppTests.browser] }, "Only the user"),
            ({ (mac: FakeMac) in mac.excluded = ["test.Editor", "test.Browser"] }, "excluded"),
        ] {
            for name in ["Editor", "Browser"] {
                let rig = Rig()
                let mac = rig.mac
                mac.app("Editor")
                mac.app("Browser", pid: Self.browser)
                mac.onNewWindow = { _ in true }
                mac.later.append((mac.clock + 0.2, { mac.all[50] = [AppWindow(id: 7, bounds: InsideAppTests.home)] }))
                forbid(mac)
                let said = await message { _ = try await rig.controller.workInside(name) }
                // What is started only then turns out to be a prompt is at least never worked in.
                if name == "Editor", !mac.promptPIDs.isEmpty {
                    XCTAssertEqual(mac.launches, ["Editor"])
                } else {
                    XCTAssertTrue(mac.launches.isEmpty && mac.asksForNew.isEmpty, "\(name): \(mac.launches) \(mac.asksForNew)")
                }
                XCTAssertTrue(said.contains(words), "\(name): \(said)")
                XCTAssertNil(rig.place.inside)
            }
        }

        // And if it becomes one while the agent is inside, its hands stay off.
        let rig = Rig()
        try await rig.inside()
        rig.mac.promptPIDs = [Self.browser]
        XCTAssertFalse(rig.click(Point(x: 500, y: 300)))
        XCTAssertFalse(rig.hands.postUnicodeText("a"))
        XCTAssertFalse(rig.hands.postScroll(dx: 0, dy: 10))
        XCTAssertTrue(rig.mac.sent.isEmpty, "\(rig.mac.sent)")
    }

    func testIfTheCoreHasGoneElsewhereMeanwhileNothingIsTaken() async throws {
        let rig = Rig()
        let (mac, controller) = (rig.mac, rig.controller)
        mac.app("Editor")
        rig.targets.set(AgentTarget(pid: 20, windowID: 9))
        // The user stops the task while the application starts, and the core leaves.
        mac.meanwhile.append((mac.clock + 0.3, { await controller.leave() }))
        mac.later.append((mac.clock + 0.6, { mac.all[50] = [AppWindow(id: 7, bounds: InsideAppTests.home)] }))
        let said = await message { _ = try await controller.workInside("Editor") }
        XCTAssertFalse(said.isEmpty)
        XCTAssertNil(rig.place.inside)
        XCTAssertEqual(rig.targets.current, AgentTarget(pid: 20, windowID: 9))
    }

    // MARK: The front place

    func testWhatTheUserBringsForwardThemselvesStaysInFront() async throws {
        let rig = Rig()
        let (mac, controller) = (rig.mac, rig.controller)
        mac.app("Editor")
        mac.later.append((mac.clock + 0.6, { mac.all[50] = [AppWindow(id: 7, bounds: InsideAppTests.home)] }))
        // While it starts the user clicks it in the Dock, or picks it with Command+Tab.
        mac.later.append((mac.clock + 0.3, {
            mac.userHasJustChosen = true
            mac.front = 50
            controller.activated(pid: 50, bundleID: "test.Editor")
        }))
        _ = try await controller.workInside("Editor")
        XCTAssertTrue(mac.activated.isEmpty, "Nobody takes it from them again")
        XCTAssertEqual(mac.front, 50)
    }

    func testAnApplicationThatComesForwardByItselfGivesTheFrontPlaceBack() async throws {
        let rig = Rig()
        try await rig.inside()
        let mac = rig.mac
        // The user goes on in another application of theirs.
        mac.front = 11
        mac.running.insert(11)
        rig.controller.activated(pid: 11, bundleID: "test.Mail")
        XCTAssertTrue(mac.activated.isEmpty)
        // A shortcut of the agent's makes the browser come forward, long after it went inside.
        mac.clock += 60
        mac.front = Self.browser
        rig.controller.activated(pid: Self.browser, bundleID: "test.Browser")
        XCTAssertEqual(mac.activated, [11], "Back to what the user had last")
        // The user clicks the browser themselves: theirs.
        mac.userHasJustChosen = true
        mac.front = Self.browser
        rig.controller.activated(pid: Self.browser, bundleID: "test.Browser")
        XCTAssertEqual(mac.activated, [11])
        // On the whole screen nobody is sent back at all.
        await rig.controller.leave()
        mac.userHasJustChosen = false
        rig.controller.activated(pid: Self.browser, bundleID: "test.Browser")
        XCTAssertEqual(mac.activated, [11])
    }

    func testItFollowsTheWindowItsOwnStepsOpenAndNotOneTheUserChooses() async throws {
        let rig = Rig()
        try await rig.inside()
        let mac = rig.mac
        await rig.controller.follow()
        XCTAssertEqual(rig.changes.count, 0, "Nothing has changed, so nobody is told")
        // A step of the agent's opens a dialog, which gets the application's keyboard.
        mac.all[Self.browser]?.append(AppWindow(id: 5, bounds: Rect(x: 500, y: 300, w: 400, h: 200)))
        mac.keys[Self.browser] = 5
        await rig.controller.follow()
        XCTAssertEqual(rig.place.inside?.windowID, 5)
        XCTAssertEqual(rig.targets.current, AgentTarget(pid: Self.browser, windowID: 5))
        XCTAssertEqual(rig.changes.count, 1, "Its picture has to follow")
        // The user moves that window.
        mac.all[Self.browser]?[1] = AppWindow(id: 5, bounds: Rect(x: 600, y: 350, w: 400, h: 200))
        await rig.controller.follow()
        XCTAssertEqual(rig.changes.count, 2)
        // The user brings the browser forward and goes to another window of theirs: that one is theirs.
        mac.front = Self.browser
        mac.keys[Self.browser] = 1
        await rig.controller.follow()
        XCTAssertEqual(rig.place.inside?.windowID, 5)
        XCTAssertEqual(rig.changes.count, 2)
        // Back behind the user's windows, the agent's step closes that window and another comes in its
        // place, and an application in the background names no key window: it goes on in the new one.
        mac.front = Self.usersApp
        mac.keys[Self.browser] = nil
        mac.all[Self.browser] = [AppWindow(id: 1, bounds: Self.home, isMinimised: true), AppWindow(id: 8, bounds: Self.home)]
        await rig.controller.follow()
        XCTAssertEqual(rig.place.inside?.windowID, 8)
        // While its window is there and no other is named, it stays where it is.
        mac.all[Self.browser]?.append(AppWindow(id: 9, bounds: Self.home))
        await rig.controller.follow()
        XCTAssertEqual(rig.place.inside?.windowID, 8)
    }

    // MARK: Its hands

    func testAClickGoesToTheWindowByNumberWithAPressFarOutsideBefore() async throws {
        let rig = Rig()
        try await rig.inside()
        XCTAssertTrue(rig.click(Point(x: 500, y: 260)))
        XCTAssertEqual(rig.mac.events, [
            "prepare \(Self.browser) 1",
            "moved 1 screen 500,260 local 100,60 x0",
            "down 1 screen -1,-1 local -10000,-10000 x1",
            "up 1 screen -1,-1 local -10000,-10000 x1",
            "down 1 screen 500,260 local 100,60 x1",
            "up 1 screen 500,260 local 100,60 x1",
        ])
        // The second press of a double click follows the first at once.
        rig.mac.events = []
        XCTAssertTrue(rig.click(Point(x: 500, y: 260), count: 2))
        XCTAssertEqual(rig.mac.sent, ["down 1 screen 500,260 local 100,60 x2", "up 1 screen 500,260 local 100,60 x2"])
    }

    func testAWindowThatWasMovedSinceThePictureIsStillHitInTheSamePlace() async throws {
        let rig = Rig()
        try await rig.inside()
        // The user drags the window away after the picture was taken.
        rig.mac.all[Self.browser] = [AppWindow(id: 1, bounds: Rect(x: 900, y: 500, w: 800, h: 600))]
        XCTAssertTrue(rig.click(Point(x: 500, y: 260)))
        XCTAssertEqual(rig.mac.sent.last, "up 1 screen 1000,560 local 100,60 x1")
        // And makes it so small that the place is no longer in it: nothing is sent anywhere.
        rig.mac.events = []
        rig.mac.all[Self.browser] = [AppWindow(id: 1, bounds: Rect(x: 900, y: 500, w: 90, h: 50))]
        XCTAssertFalse(rig.click(Point(x: 500, y: 260)))
        XCTAssertFalse(rig.hands.wasRefusedThere, "It is not the user's doing, and waiting does not help")
        XCTAssertTrue(rig.mac.sent.isEmpty)
    }

    func testWhileTheUserUsesThatApplicationItKeepsItsHandsOff() async throws {
        let rig = Rig()
        try await rig.inside()
        let mac = rig.mac
        // In front, and touched a moment ago.
        mac.front = Self.browser
        mac.userIdle = 0.5
        XCTAssertFalse(rig.click(Point(x: 500, y: 260)))
        XCTAssertTrue(rig.hands.wasRefusedThere)
        XCTAssertFalse(rig.hands.postUnicodeText("a"))
        XCTAssertTrue(rig.hands.wasRefusedThere)
        XCTAssertFalse(rig.hands.postScroll(dx: 0, dy: 1))
        XCTAssertTrue(mac.sent.isEmpty)
        // In front, but they have left it alone for a while.
        mac.userIdle = 3
        XCTAssertTrue(rig.click(Point(x: 500, y: 260)))
        XCTAssertFalse(rig.hands.wasRefusedThere)
        // They type busily, in another application.
        mac.front = Self.usersApp
        mac.userIdle = 0
        XCTAssertTrue(rig.hands.postUnicodeText("a"))
        // The window is closed.
        mac.all[Self.browser] = []
        XCTAssertFalse(rig.click(Point(x: 500, y: 260)))
        XCTAssertTrue(rig.hands.wasRefusedThere)
    }

    func testAListIsNotOpenedButChosenFromByTyping() async throws {
        let rig = Rig()
        try await rig.inside()
        let mac = rig.mac
        // As the prompt asks: click the list, type the beginning of the entry, press enter, in one reply.
        mac.roles = ["AXPopUpButton"]
        XCTAssertTrue(rig.click(Point(x: 500, y: 260)))
        XCTAssertTrue(rig.hands.postUnicodeText("Bus"))
        XCTAssertTrue(rig.hands.postKey(keyCode: 36, down: true, isModifier: false, modifiers: []))
        XCTAssertTrue(rig.hands.postKey(keyCode: 36, down: false, isModifier: false, modifiers: []))
        // No press on it, so no menu that would take the keyboard of the whole Mac, and no Enter that
        // would send the form the list is in.
        XCTAssertEqual(mac.sent, ["focus 500,260", "text Bus \(Self.browser)"])
        // An Enter that belongs to nothing of the kind is sent as always.
        mac.events = []
        XCTAssertTrue(rig.hands.postKey(keyCode: 36, down: true, isModifier: false, modifiers: []))
        XCTAssertTrue(rig.hands.postKey(keyCode: 36, down: false, isModifier: false, modifiers: []))
        XCTAssertEqual(mac.sent, ["key 36 down \(Self.browser)", "key 36 up \(Self.browser)"])
        // A list that does not take the keyboard cannot be chosen from, and is not opened either.
        mac.events = []
        mac.roles = ["AXPopUpButton"]
        mac.focusWorks = false
        XCTAssertFalse(rig.click(Point(x: 500, y: 260)))
        XCTAssertEqual(mac.sent, ["focus 500,260"])
    }

    func testWhatWouldOpenAMenuIsRefused() async throws {
        let rig = Rig()
        try await rig.inside()
        let mac = rig.mac
        for role in ["AXMenuButton", "AXMenuBarItem"] {
            mac.roles = [role]
            XCTAssertFalse(rig.click(Point(x: 500, y: 260)), role)
            XCTAssertTrue(rig.hands.wasNotFromInside, role)
        }
        // A context menu.
        XCTAssertFalse(rig.hands.postMouseButton(button: .right, down: true, at: Point(x: 500, y: 260), clickCount: 1, modifiers: []))
        XCTAssertTrue(mac.sent.isEmpty)
        XCTAssertFalse(rig.hands.wasRefusedThere, "The model is to go to the whole screen for it, not to wait")
        XCTAssertTrue(rig.hands.wasNotFromInside)
        // The core hears which of the two it was, and the model the sentence that belongs to it.
        let input = InputController(backend: rig.hands, layout: MappedKeyboardLayout.usQWERTY)
        let place = Point(x: 500, y: 260)
        XCTAssertEqual(input.perform(.button(button: .right, down: true, at: place, clickCount: 1)), .notFromInside)
        mac.roles = ["AXMenuButton"]
        XCTAssertEqual(input.perform(.button(button: .left, down: true, at: place, clickCount: 1)), .notFromInside)
        // A list that does not take the keyboard cannot be chosen from here.
        mac.roles = ["AXPopUpButton"]
        mac.focusWorks = false
        XCTAssertEqual(input.perform(.button(button: .left, down: true, at: place, clickCount: 1)), .notFromInside)
        // Beside the window there is nothing of this application.
        XCTAssertEqual(input.perform(.button(button: .left, down: true, at: Point(x: 10, y: 10), clickCount: 1)), .notFromInside)
        // While the user uses the application it is their turn, whatever was asked for.
        mac.front = Self.browser
        mac.userIdle = 0.5
        XCTAssertEqual(input.perform(.button(button: .left, down: true, at: place, clickCount: 1)), .notThere)
        mac.front = Self.usersApp
        XCTAssertEqual(input.perform(.button(button: .left, down: true, at: place, clickCount: 1)), .ok)
        XCTAssertFalse(rig.hands.wasNotFromInside)
    }

    func testKeysGoToTheProcessOnlyWhileItsWindowTakesThem() async throws {
        let rig = Rig()
        try await rig.inside()
        let mac = rig.mac
        XCTAssertTrue(rig.hands.postKey(keyCode: 17, down: true, isModifier: false, modifiers: .maskCommand))
        XCTAssertTrue(rig.hands.postKey(keyCode: 17, down: false, isModifier: false, modifiers: .maskCommand))
        XCTAssertEqual(mac.sent, ["key 17 down \(Self.browser)", "key 17 up \(Self.browser)"])
        // Another window of the application has its keyboard: one of the user's.
        mac.events = []
        mac.all[Self.browser]?.append(AppWindow(id: 2, bounds: Rect(x: 0, y: 0, w: 300, h: 300)))
        mac.keys[Self.browser] = 2
        XCTAssertFalse(rig.hands.postUnicodeText("secret"))
        XCTAssertTrue(rig.hands.wasRefusedThere)
        XCTAssertTrue(mac.sent.isEmpty)
    }

    func testTheUserAtWorkDoesNotStopItsKeys() async throws {
        let rig = Rig()
        try await rig.inside()
        // The core interrupts whatever waits whenever the user does something. Nothing waits here.
        rig.hands.interruptWait()
        XCTAssertTrue(rig.hands.postUnicodeText("a"))
        XCTAssertTrue(rig.hands.postKey(keyCode: 45, down: true, isModifier: false, modifiers: .maskCommand))
        XCTAssertTrue(rig.hands.postKey(keyCode: 45, down: false, isModifier: false, modifiers: .maskCommand))
        // What follows a shortcut waits for what it opens, and a stop during that wait ends it.
        rig.hands.interruptWait()
        XCTAssertFalse(rig.hands.postUnicodeText("b"))
        // The next shortcut begins anew.
        XCTAssertTrue(rig.hands.postKey(keyCode: 45, down: true, isModifier: false, modifiers: .maskCommand))
        XCTAssertTrue(rig.hands.postUnicodeText("c"))
        XCTAssertEqual(rig.mac.sent.filter { $0.hasPrefix("text") }, ["text a \(Self.browser)", "text c \(Self.browser)"])
    }

    func testWithoutAnAnswerWhichWindowTakesTheKeysNoneAreSent() async throws {
        let rig = Rig()
        try await rig.inside()
        // An application that was started in the background says so until it is told that it is active.
        // With one window there is nowhere else for the keys to arrive.
        rig.mac.keys[Self.browser] = nil
        XCTAssertTrue(rig.hands.postUnicodeText("a"))
        XCTAssertEqual(rig.mac.events, ["prepare \(Self.browser) 1", "text a \(Self.browser)"])
        rig.mac.events = []
        // With two, nobody knows which of them takes them.
        rig.mac.all[Self.browser]?.append(AppWindow(id: 2, bounds: Rect(x: 50, y: 50, w: 600, h: 400)))
        XCTAssertFalse(rig.hands.postUnicodeText("a"))
        XCTAssertFalse(rig.hands.postKey(keyCode: 0, down: true, isModifier: false, modifiers: []))
        XCTAssertTrue(rig.mac.sent.isEmpty, "\(rig.mac.sent)")
        XCTAssertFalse(rig.hands.wasRefusedThere, "Not the user: it failed")
    }

    func testPointsOfAPictureOfAnotherWindowAreNotUsed() async throws {
        let rig = Rig()
        try await rig.inside()
        let mac = rig.mac
        // Its own step has opened another window, and the agent works there now.
        mac.all[Self.browser]?.append(AppWindow(id: 2, bounds: Rect(x: 1300, y: 100, w: 800, h: 600)))
        mac.keys[Self.browser] = 2
        await rig.controller.follow()
        XCTAssertEqual(rig.place.inside?.windowID, 2)
        XCTAssertNil(rig.place.pictured)
        // The core has seen only the old window so far.
        XCTAssertFalse(rig.click(Point(x: 500, y: 300)))
        XCTAssertTrue(mac.sent.isEmpty, "\(mac.sent)")
        // A picture of the old window that arrives late changes nothing.
        rig.place.show(Self.home, of: 1)
        XCTAssertFalse(rig.click(Point(x: 500, y: 300)))
        XCTAssertTrue(mac.sent.isEmpty, "\(mac.sent)")
        rig.place.show(Rect(x: 1300, y: 100, w: 800, h: 600), of: 2)
        XCTAssertTrue(rig.click(Point(x: 1700, y: 300)))
        XCTAssertTrue(mac.sent.contains("down 2 screen 1700,300 local 400,200 x1"), "\(mac.sent)")
    }

    func testASheetThatCameSinceTheCoreLookedThereIsNotClicked() async throws {
        let rig = Rig()
        try await rig.inside()
        let mac = rig.mac
        let questions = PlaceAccessibilityBackend(whole: WholeScreen(), place: rig.place, system: mac) { _, _ in nil }
        let point = Point(x: 500, y: 300)
        _ = await questions.windowAt(point)
        mac.sheets[5] = Rect(x: 450, y: 250, w: 300, h: 200)
        XCTAssertFalse(rig.click(point), "It was judged as the window, and is a sheet now")
        XCTAssertTrue(mac.sent.isEmpty, "\(mac.sent)")
        // Looked at again, it is the sheet that was judged.
        _ = await questions.elementAt(point)
        XCTAssertTrue(rig.click(point))
        XCTAssertTrue(mac.sent.contains("down 5 screen 500,300 local 50,50 x1"), "\(mac.sent)")
        // And one that has gone meanwhile is no place to click either.
        mac.sheets[5] = nil
        mac.events = []
        XCTAssertFalse(rig.click(point))
        XCTAssertTrue(mac.sent.isEmpty, "\(mac.sent)")
    }

    func testASheetOfTheApplicationIsClickedInItsOwnPlace() async throws {
        let rig = Rig()
        try await rig.inside()
        // A sheet for saving hangs from the window, and is a window of its own.
        rig.mac.sheets[8] = Rect(x: 600, y: 230, w: 400, h: 300)
        XCTAssertTrue(rig.click(Point(x: 650, y: 260)))
        XCTAssertEqual(rig.mac.sent.last, "up 8 screen 650,260 local 50,30 x1")
    }

    func testOnTheWholeScreenEverythingGoesToTheHandsItAlwaysWentTo() async throws {
        final class Recorder: InputPostingBackend, @unchecked Sendable {
            var calls: [String] = []
            var isPermitted: Bool { true }
            func postPointerMove(to point: Point, dragging: MouseButton?, modifiers: CGEventFlags) -> Bool { calls.append("move"); return true }
            func postMouseButton(button: MouseButton, down: Bool, at point: Point, clickCount: UInt8, modifiers: CGEventFlags) -> Bool { calls.append("button"); return true }
            func postScroll(dx: Double, dy: Double) -> Bool { calls.append("scroll"); return true }
            func postKey(keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: CGEventFlags) -> Bool { calls.append("key"); return true }
            func postUnicodeText(_ text: String) -> Bool { calls.append("text"); return true }
            func cancelPress() { calls.append("cancel") }
        }
        let rig = Rig()
        let whole = Recorder()
        let hands = PlaceInputBackend(whole: whole, inside: rig.hands, place: rig.place)
        let point = Point(x: 500, y: 260)
        func all() {
            _ = hands.postPointerMove(to: point, dragging: nil, modifiers: [])
            _ = hands.postMouseButton(button: .right, down: true, at: point, clickCount: 1, modifiers: [])
            _ = hands.postScroll(dx: 0, dy: 1)
            _ = hands.postKey(keyCode: 36, down: true, isModifier: false, modifiers: [])
            _ = hands.postUnicodeText("a")
        }
        all()
        XCTAssertEqual(whole.calls, ["move", "button", "scroll", "key", "text"])
        XCTAssertTrue(rig.mac.events.isEmpty)
        XCTAssertFalse(hands.wasRefusedThere)

        try await rig.inside()
        whole.calls = []
        all()
        XCTAssertTrue(whole.calls.isEmpty, "Inside an application the user's pointer and front application are left alone")
        XCTAssertFalse(rig.mac.events.isEmpty)
        hands.cancelPress()
        XCTAssertEqual(whole.calls, ["cancel"])
    }

    // MARK: Its picture

    private final class FakeScreens: CaptureBackend, @unchecked Sendable {
        final class Handle: DisplayStreamHandle, @unchecked Sendable {
            func stop() async {}
        }

        let all = [
            DisplayInfo(id: 1, name: "Main", bounds: Rect(x: 0, y: 0, w: 1920, h: 1080), scale: 1, primary: true),
            DisplayInfo(id: 2, name: "Side", bounds: Rect(x: 1920, y: 0, w: 1680, h: 1050), scale: 2, primary: false),
        ]
        var started: [DisplayId] = []
        var updated = 0

        func displays() async throws -> [DisplayInfo] { all }

        func startStream(
            for display: DisplayInfo, options: CaptureOptions, excludedBundleIDs: Set<String>,
            onFrame: @escaping @Sendable (CapturedFrame) -> Void, onStoppedWithError: @escaping @Sendable (Error) -> Void
        ) async throws -> StartedDisplayStream {
            started.append(display.id)
            return StartedDisplayStream(handle: Handle(), coveredExcludedBundleIDs: [])
        }

        func updateFilter(stream: any DisplayStreamHandle, display: DisplayInfo, excludedBundleIDs: Set<String>) async throws -> Set<String> {
            updated += 1
            return []
        }
    }

    private final class FakeWindows: WindowCaptureBackend, @unchecked Sendable {
        var started: [(window: InsideWindow, bounds: Rect, scale: Double)] = []

        func startStream(
            for window: InsideWindow, bounds: Rect, scale: Double, options: CaptureOptions,
            onFrame: @escaping @Sendable (CapturedFrame) -> Void, onStoppedWithError: @escaping @Sendable (Error) -> Void
        ) async throws -> any DisplayStreamHandle {
            started.append((window, bounds, scale))
            return FakeScreens.Handle()
        }

        func scale(at bounds: Rect) async -> Double { 2 }
    }

    func testInsideAnApplicationTheOneDisplayIsItsWindow() async throws {
        let rig = Rig()
        let (screens, windows, mac) = (FakeScreens(), FakeWindows(), rig.mac)
        let capture = PlaceCaptureBackend(whole: screens, window: windows, place: rig.place) { mac.bounds(of: $0) }
        let options = CaptureOptions(maxFps: 5, excludedApps: [])

        // On the whole screen it is what it was, to the letter.
        var seen = try await capture.displays()
        XCTAssertEqual(seen, screens.all)
        _ = try await capture.startStream(for: seen[0], options: options, excludedBundleIDs: ["bank"], onFrame: { _ in }, onStoppedWithError: { _ in })
        XCTAssertEqual(screens.started, [1])
        XCTAssertTrue(windows.started.isEmpty)

        try await rig.inside()
        seen = try await capture.displays()
        XCTAssertEqual(seen, [DisplayInfo(id: AgentPlace.displayID, name: "Browser", bounds: Self.home, scale: 2, primary: true)])
        let stream = try await capture.startStream(for: seen[0], options: options, excludedBundleIDs: ["bank"], onFrame: { _ in }, onStoppedWithError: { _ in })
        XCTAssertEqual(windows.started.map(\.window.windowID), [1])
        XCTAssertEqual(windows.started.first?.bounds, Self.home)
        XCTAssertEqual(screens.started, [1], "No display of the user's is recorded for it")
        // Nothing of any other application is in the picture, so every excluded one is left out.
        XCTAssertEqual(stream.coveredExcludedBundleIDs, ["bank"])
        let covered = try await capture.updateFilter(stream: stream.handle, display: seen[0], excludedBundleIDs: ["bank", "mail"])
        XCTAssertEqual(covered, ["bank", "mail"])
        XCTAssertEqual(screens.updated, 0)

        // The window is moved: the picture follows by itself. The points the core sends are still
        // counted from where it was told the window is, until it asks and is told again.
        mac.all[Self.browser] = [AppWindow(id: 1, bounds: Rect(x: 100, y: 100, w: 800, h: 600))]
        seen = try await capture.displays()
        XCTAssertEqual(seen[0].bounds, Rect(x: 100, y: 100, w: 800, h: 600))
        XCTAssertEqual(rig.place.pictured, Self.home)
        XCTAssertEqual(rig.place.local(Point(x: 450, y: 230)), Point(x: 50, y: 30))
        let host = HostDispatcher(
            capture: ScreenCaptureManager(backend: capture),
            input: InputController(backend: NoInput(), layout: MappedKeyboardLayout.usQWERTY),
            accessibility: WholeScreen(), audio: NoAudio(), permissions: PermissionCoordinator(backend: NoPermissions()),
            secrets: InMemorySecretStore(), appLauncher: Launcher(), inside: rig.controller, place: rig.place
        )
        let told = await host.handleRequest(.displays).json
        XCTAssertTrue(told.contains("\"ok\""), told)
        XCTAssertEqual(rig.place.pictured, Rect(x: 100, y: 100, w: 800, h: 600))
        XCTAssertEqual(rig.place.local(Point(x: 150, y: 130)), Point(x: 50, y: 30))

        // The window is closed.
        mac.all[Self.browser] = []
        do {
            _ = try await capture.displays()
            XCTFail("Expected an error")
        } catch {
            guard case PlatformError.sessionLost = error else { return XCTFail("\(error)") }
        }
    }

    func testAnExcludedApplicationIsNotRecordedFromInsideEither() async throws {
        let rig = Rig()
        try await rig.inside()
        let (windows, mac) = (FakeWindows(), rig.mac)
        let capture = PlaceCaptureBackend(whole: FakeScreens(), window: windows, place: rig.place) { mac.bounds(of: $0) }
        let display = try await capture.displays()[0]
        let said = await message {
            _ = try await capture.startStream(
                for: display, options: CaptureOptions(maxFps: 5, excludedApps: ["test.Browser"]),
                excludedBundleIDs: ["test.Browser"], onFrame: { _ in }, onStoppedWithError: { _ in }
            )
        }
        XCTAssertTrue(said.contains("excluded"), said)
        XCTAssertTrue(windows.started.isEmpty)
    }

    // MARK: Its questions

    private final class WholeScreen: AccessibilityBackend, @unchecked Sendable {
        var asked: [String] = []
        var elementsToReturn: [Element] = []
        func activeWindow() async -> WindowInfo? { asked.append("active"); return WindowInfo(appId: "users", appName: "Mail", title: "Inbox", bounds: nil) }
        func windowAt(_ point: Point) async -> WindowInfo? { asked.append("window"); return WindowInfo(appId: "users", appName: "Mail", title: "Inbox", bounds: nil) }
        func elementAt(_ point: Point) async -> Element? { asked.append("element"); return Element(role: "button", name: "Send") }
        func focusedElement() async -> Element? { asked.append("focused"); return nil }
        func elements(limit: Int) async -> [Element] { asked.append("elements"); return elementsToReturn }
        func inSight(limit: Int) async -> [WindowInSight] {
            asked.append("in_sight")
            return [WindowInSight(window: WindowInfo(appId: "users", appName: "Mail", title: "Inbox", bounds: nil), elements: elementsToReturn)]
        }
    }

    func testQuestionsInsideAreAboutThatWindowWhateverLiesOverIt() async throws {
        let rig = Rig()
        let (whole, mac) = (WholeScreen(), rig.mac)
        let points = Counter()
        let asked = PlaceAccessibilityBackend(whole: whole, place: rig.place, system: mac) { point, pid in
            points.add()
            return Element(role: "button", name: "at \(Int(point.x)),\(Int(point.y)) of \(pid)")
        }
        // On the whole screen every question goes where it always went.
        var window = await asked.activeWindow()
        XCTAssertEqual(window?.appName, "Mail")
        var visible = await asked.inSight(limit: 40)
        XCTAssertEqual(visible.first?.window.appName, "Mail")
        var element = await asked.elementAt(Point(x: 500, y: 260))
        XCTAssertEqual(element?.name, "Send")
        XCTAssertEqual(points.count, 0)

        try await rig.inside()
        whole.asked = []
        whole.elementsToReturn = [Element(role: "button", name: "Reload", bounds: Rect(x: 920, y: 510, w: 60, h: 24), enabled: true)]
        window = await asked.activeWindow()
        XCTAssertEqual(window, WindowInfo(appId: "test.Browser", appName: "Browser", title: "Window 1", bounds: Self.home))
        window = await asked.windowAt(Point(x: 500, y: 260))
        XCTAssertEqual(window?.appId, "test.Browser", "Never the window of the user's that lies over it")
        window = await asked.windowAt(Point(x: 100, y: 100))
        XCTAssertNil(window)
        // The window has moved since the picture: the control is looked for where the place is now.
        mac.all[Self.browser] = [AppWindow(id: 1, bounds: Rect(x: 900, y: 500, w: 800, h: 600))]
        element = await asked.elementAt(Point(x: 500, y: 260))
        XCTAssertEqual(element?.name, "at 1000,560 of \(Self.browser)")
        element = await asked.elementAt(Point(x: 100, y: 100))
        XCTAssertNil(element)
        XCTAssertTrue(whole.asked.isEmpty, "The user's front application is not asked about")
        // inSight inside an app returns only that window with coordinates mapped back to the pictured origin.
        visible = await asked.inSight(limit: 40)
        XCTAssertEqual(visible.count, 1)
        XCTAssertEqual(visible[0].window.appId, "test.Browser")
        XCTAssertEqual(visible[0].elements.first?.bounds, Rect(x: 420, y: 210, w: 60, h: 24))
        XCTAssertEqual(whole.asked, ["elements"], "Must never ask whole-screen inSight while inside an app")
    }

    // MARK: The host

    private final class NoAudio: AudioBackend, @unchecked Sendable {
        var isVoiceProcessingOn = false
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
        func isAsking() async -> Bool { false }
    }

    private final class Launcher: AppLaunching, @unchecked Sendable {
        var opened: [String] = []
        func openApp(named name: String) async throws { opened.append(name) }
        func defaultBrowser() -> String? { nil }
    }

    private func host(_ inside: (any InsideControlling)?, launcher: Launcher = Launcher()) -> HostDispatcher {
        HostDispatcher(
            capture: ScreenCaptureManager(backend: FakeScreens()),
            input: InputController(backend: NoInput(), layout: MappedKeyboardLayout.usQWERTY),
            accessibility: WholeScreen(),
            audio: NoAudio(),
            permissions: PermissionCoordinator(backend: NoPermissions()),
            secrets: InMemorySecretStore(),
            appLauncher: launcher,
            inside: inside
        )
    }

    func testTheHostSaysWhatItStillHoldsOfTheMac() async throws {
        let audio = NoAudio()
        let host = HostDispatcher(
            capture: ScreenCaptureManager(backend: FakeScreens()),
            input: InputController(backend: NoInput(), layout: MappedKeyboardLayout.usQWERTY),
            accessibility: WholeScreen(), audio: audio, permissions: PermissionCoordinator(backend: NoPermissions()),
            secrets: InMemorySecretStore(), appLauncher: Launcher()
        )
        // As the core asks, see crates/freesky-ffi/tests/host.rs
        let request = try FreeSkyJSON.decode(HostRequest.self, from: #"{"type":"held"}"#)
        var held = await host.handleRequest(request).json
        XCTAssertEqual(held, #"{"ok":[]}"#)
        audio.isVoiceProcessingOn = true
        held = await host.handleRequest(request).json
        XCTAssertEqual(held, #"{"ok":["voice_processing"]}"#)
        XCTAssertEqual(HostRequestLane.lane(for: request), .concurrent, "Also while an audio request hangs")
    }

    func testTheHostGoesInsideSaysWhereItIsAndLeaves() async throws {
        let rig = Rig()
        rig.mac.openBrowser()
        let host = host(rig.controller)
        var reply = await host.handleRequest(.workInside(app: "Browser")).json
        let answer = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(reply.utf8)) as? [String: [String: Any]])
        XCTAssertEqual(answer["ok"]?["app_id"] as? String, "test.Browser")
        XCTAssertEqual(answer["ok"]?["app_name"] as? String, "Browser")
        XCTAssertEqual(answer["ok"]?["title"] as? String, "Window 1")
        XCTAssertNotNil(rig.place.inside)

        reply = await host.handleRequest(.leaveApp).json
        XCTAssertEqual(reply, #"{"ok":null}"#)
        XCTAssertNil(rig.place.inside)

        // Why not reaches the core in words.
        reply = await host.handleRequest(.workInside(app: "Nothing")).json
        XCTAssertTrue(reply.contains(#""kind":"failed""#) && reply.contains("no application named"), reply)
        XCTAssertNil(rig.place.inside)
    }

    func testWithoutItTheHostSaysSoAndIsWhatItWas() async {
        let launcher = Launcher()
        let host = host(nil, launcher: launcher)
        var reply = await host.handleRequest(.workInside(app: "Browser")).json
        XCTAssertTrue(reply.contains(#""kind":"unsupported""#), reply)
        reply = await host.handleRequest(.leaveApp).json
        XCTAssertEqual(reply, #"{"ok":null}"#)
        _ = await host.handleRequest(.openApp(name: "Mail"))
        XCTAssertEqual(launcher.opened, ["Mail"])
    }

    // MARK: The messages

    func testTheMessagesAreWrittenAsTheCoreWritesThem() throws {
        let json = { (value: any Encodable) in FreeSkyJSON.encodeString(value) }
        for (text, request) in [(#"{"type":"work_inside","app":"Safari"}"#, HostRequest.workInside(app: "Safari")), (#"{"type":"leave_app"}"#, .leaveApp)] {
            XCTAssertEqual(try FreeSkyJSON.decode(HostRequest.self, from: text), request)
            XCTAssertEqual(try FreeSkyJSON.decode(HostRequest.self, from: json(request)), request)
            // Between the stop of one recording and the start of the next, in that order.
            XCTAssertEqual(HostRequestLane.lane(for: request), .capture)
        }
        XCTAssertEqual(try FreeSkyJSON.decode(Event.self, from: #"{"type":"inside","app":"Safari","waiting":false}"#), .inside(app: "Safari", waiting: false))
        XCTAssertEqual(try FreeSkyJSON.decode(Event.self, from: #"{"type":"inside","app":null,"waiting":false}"#), .inside(app: nil, waiting: false))
        XCTAssertEqual(try FreeSkyJSON.decode(Event.self, from: #"{"type":"inside","app":"Safari","waiting":true}"#), .inside(app: "Safari", waiting: true))
        let picture = Picture(width: 2, height: 1, jpeg: Data([0xFF, 0xD8, 0xFF]))
        let text = #"{"type":"inside_picture","picture":{"width":2,"height":1,"jpeg":"/9j/"}}"#
        XCTAssertEqual(try FreeSkyJSON.decode(Event.self, from: text), .insidePicture(picture: picture))
        XCTAssertThrowsError(try FreeSkyJSON.decode(Command.self, from: #"{"type":"close_own_desktop"}"#))

        // Swift sends the whole configuration back with every change, so what it does not keep is lost.
        XCTAssertFalse(Config().lab.insideApps)
        XCTAssertFalse(Config().lab.textFirst)
        XCTAssertFalse(try FreeSkyJSON.decode(Config.self, from: "{}").lab.insideApps)
        XCTAssertFalse(try FreeSkyJSON.decode(Config.self, from: "{}").lab.textFirst)
        let config = try FreeSkyJSON.decode(Config.self, from: #"{"lab":{"inside_apps":true,"text_first":true}}"#)
        let roundTripped = try FreeSkyJSON.decode(Command.self, from: json(Command.setConfig(config: config)))
        XCTAssertEqual(roundTripped, .setConfig(config: config))
        XCTAssertTrue(config.lab.insideApps)
        XCTAssertTrue(config.lab.textFirst)

        let old = #"{"desktop":"macOS 15.0","detects_takeover":true,"global_escape":true,"hides_own_windows":true,"excludes_apps":true,"overlays":true,"own_keyboard":true}"#
        XCTAssertFalse(try FreeSkyJSON.decode(Capabilities.self, from: old).insideApps)
        let capabilities = try FreeSkyJSON.decode(Capabilities.self, from: old.replacingOccurrences(of: "}", with: #","inside_apps":true}"#))
        XCTAssertTrue(capabilities.insideApps)
        XCTAssertTrue(json(capabilities).contains(#""inside_apps":true"#))
        // It needs the agent's own pointer and keyboard.
        let here = Capabilities.currentMacOS()
        XCTAssertTrue(!here.insideApps || here.ownKeyboard)
    }
}
