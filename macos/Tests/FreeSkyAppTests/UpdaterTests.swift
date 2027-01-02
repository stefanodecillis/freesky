import AppKit
import Sparkle
import SwiftUI
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

@MainActor
final class UpdaterTests: XCTestCase {
    private final class Engine: UpdateEngine {
        var onEvent: ((UpdateEvent) -> Void)?
        var asked: [String] = []
        var restarts = 0
        /// It is being let go, and somebody waits for the end of that.
        var isLettingGo = false
        var end: (() -> Void)?

        func check(_ channel: UpdateChannel, gets: Bool) { asked.append("\(channel) \(gets ? "gets" : "looks")") }
        func letGo() { asked.append("lets go") }
        func holdsEnd(until end: @escaping () -> Void) -> Bool {
            if isLettingGo { self.end = end }
            return isLettingGo
        }
        func install() { restarts += 1 }
    }

    private let engine = Engine()
    private var time: TimeInterval = 0
    /// Nothing of a test stays in the settings of whoever runs it.
    private let file = NSTemporaryDirectory() + "freesky-tests-\(UUID().uuidString)"
    private lazy var defaults = UserDefaults(suiteName: file)!
    private var memory: UpdateMemory { UpdateMemory(defaults, build: "1") }
    /// The same, for the version that comes after it.
    private var laterMemory: UpdateMemory { UpdateMemory(defaults, build: "2") }
    private var isAlone = true
    private let start = Date(timeIntervalSince1970: 1_800_000_000)

    override func tearDown() async throws { try? FileManager.default.removeItem(atPath: file + ".plist") }

    /// Both have the same time.
    private func make(
        automatic: Bool = true, version: String = "0.1.0", channel: UpdateChannel = .stable
    ) -> (AppViewModel, Updater) {
        let updater = Updater(
            version: version, engine: engine, memory: memory, isAlone: { [unowned self] in isAlone },
            now: { [unowned self] in start + time }, uptime: { [unowned self] in time }
        )
        let vm = AppViewModel(core: DemoCore(), updater: updater)
        configure(vm, automatic: automatic, channel: channel)
        return (vm, updater)
    }

    private func configure(_ vm: AppViewModel, automatic: Bool = true, channel: UpdateChannel = .stable) {
        vm.apply(.configChanged(config: Config(updates: Updates(automatic: automatic, channel: channel))))
    }

    private func line(_ updater: Updater) -> String {
        Strings.Updates.line(updater.state, isAutomatic: updater.isAutomatic, now: start + time)
    }

    func testANewVersionGetsInPlaceWithoutAnybody() {
        let (vm, updater) = make()
        updater.tick()
        XCTAssertEqual(engine.asked, [])
        time = 60
        updater.tick()
        XCTAssertEqual(engine.asked, ["stable gets"])
        engine.onEvent?(.downloading("0.1.2", notes: nil))
        XCTAssertEqual(line(updater), "Downloading 0.1.2")
        time = 200
        engine.onEvent?(.ready("0.1.2"))
        XCTAssertEqual(line(updater), "0.1.2 is ready. It is put in place when you are not using FreeSky.")
        time = 299
        updater.tick()
        XCTAssertEqual(engine.restarts, 0)
        time = 300
        updater.tick()
        XCTAssertEqual(engine.restarts, 1)
        XCTAssertTrue(updater.mayQuit())
        XCTAssertTrue(laterMemory.takeRestart(now: start + time + 5))
        XCTAssertFalse(laterMemory.takeRestart(now: start + time + 5), "The next start is the user's own")
        _ = vm
    }

    func testEvenAShortLookAtTheBarPutsTheRestartOff() async {
        let (vm, updater) = make()
        engine.onEvent?(.ready("0.1.2"))
        time = 290
        // As the application watches it.
        withObservationTracking { _ = vm.use } onChange: { MainActor.assumeIsolated { updater.useChanged() } }
        vm.isPanelVisible = true
        vm.isPanelVisible = false
        time = 580
        updater.tick()
        XCTAssertEqual(engine.restarts, 0)
        time = 590
        updater.tick()
        XCTAssertEqual(engine.restarts, 1)
    }

    /// The moment between the decision and the end is short, but somebody may just open the bar.
    func testWhoeverComesAtTheLastMomentIsNotThrownOut() {
        let (vm, updater) = make()
        engine.onEvent?(.ready("0.1.2"))
        time = 300
        updater.tick()
        vm.isPanelVisible = true
        XCTAssertEqual(engine.asked, [])
        XCTAssertFalse(updater.mayQuit())
        XCTAssertEqual(engine.asked, ["stable gets"], "Else it would be put in place, and FreeSky started, at any end")
        XCTAssertNil(updater.readyVersion)
        XCTAssertTrue(updater.mayQuit(), "Now it is the user who quits")
        XCTAssertFalse(laterMemory.takeRestart(now: start + time), "They start it themselves then")
        engine.onEvent?(.ready("0.1.2"))
        vm.isPanelVisible = false
        time = 700
        updater.tick()
        XCTAssertEqual(engine.restarts, 2)
        XCTAssertTrue(updater.mayQuit())
    }

    /// The installer still has its orders for about a second, and FreeSky was open again after that.
    func testWhoeverQuitsRightAfterThatDoesNotGetItBack() {
        let (vm, updater) = make()
        let delegate = AppDelegate()
        delegate.viewModel = vm
        var ends = 0
        delegate.endNow = { ends += 1 }
        func quit() -> NSApplication.TerminateReply { delegate.applicationShouldTerminate(NSApplication.shared) }

        engine.onEvent?(.ready("0.1.2"))
        time = 300
        updater.tick()
        vm.isPanelVisible = true
        XCTAssertEqual(quit(), .terminateCancel, "It is the installer that wants it")
        engine.isLettingGo = true
        XCTAssertEqual(quit(), .terminateLater)
        XCTAssertEqual(ends, 0)
        engine.end?()
        XCTAssertEqual(ends, 1)
        engine.isLettingGo = false
        XCTAssertEqual(quit(), .terminateNow, "The new version may be put in place then, and nobody starts it")
    }

    /// The core takes up to a second for its end, and what was still there until then looked as if it had not heard.
    func testNothingIsLeftToSeeWhileItEnds() throws {
        final class Core: FreeSkyCore, @unchecked Sendable {
            let events = AsyncStream<Event> { $0.finish() }
            var onShutdown: () -> Void = {}
            func send(_ command: Command) -> Bool { true }
            func emergencyStop() {}
            func pushFrame(_ frame: CapturedFrame) {}
            func pushAudio(_ samples: [Int16]) {}
            func reportHumanActivity(_ activity: HumanActivity) {}
            func shutdown() { onShutdown() }
        }
        let delegate = AppDelegate(), core = Core(), window = show(Text("Settings"))
        defer { window.orderOut(nil) }
        var wasSeen: [Bool] = []
        core.onShutdown = { MainActor.assumeIsolated { wasSeen.append(window.isVisible) } }
        (delegate.core, delegate.viewModel, delegate.endNow) = (core, make().0, {})
        engine.isLettingGo = true
        XCTAssertTrue(window.isVisible)
        XCTAssertEqual(delegate.applicationShouldTerminate(NSApplication.shared), .terminateLater)
        XCTAssertEqual(wasSeen, [false])
        delegate.applicationWillTerminate(Notification(name: NSApplication.willTerminateNotification))
        XCTAssertEqual(wasSeen, [false], "It is shut down once")
    }

    /// If the installer never answers, FreeSky has to end all the same.
    func testTheEndDoesNotWaitForEver() {
        let (vm, _) = make()
        let delegate = AppDelegate()
        delegate.viewModel = vm
        var ends = 0
        delegate.endNow = { ends += 1 }
        engine.isLettingGo = true
        XCTAssertEqual(delegate.applicationShouldTerminate(NSApplication.shared), .terminateLater)
        // As macOS waits for it.
        let start = Date()
        while ends == 0, Date().timeIntervalSince(start) < 8 {
            RunLoop.main.run(mode: .modalPanel, before: Date().addingTimeInterval(0.1))
        }
        XCTAssertEqual(ends, 1)
        XCTAssertEqual(Date().timeIntervalSince(start), 5, accuracy: 1)
    }

    /// The installer has its orders, but has not told FreeSky to quit yet.
    func testWhoeverQuitsJustBeforeARestartDoesNotGetItBack() throws {
        let (vm, updater) = make()
        var quits = 0
        vm.onQuit = { quits += 1 }
        func quit() throws {
            _ = NSApplication.shared
            let menu = NSMenu()
            PanelMenu.fill(menu, for: vm)
            menu.performActionForItem(at: try XCTUnwrap(menu.items.firstIndex { $0.title == Strings.Panel.quit }))
        }
        engine.onEvent?(.ready("0.1.2"))
        try quit()
        XCTAssertEqual(engine.asked, [], "It is put in place at the end, and not started")
        time = 300
        updater.tick()
        vm.isPanelVisible = true
        try quit()
        XCTAssertEqual(engine.asked, ["lets go"])
        XCTAssertTrue(updater.mayQuit())
        XCTAssertFalse(laterMemory.takeRestart(now: start + time), "They start it themselves then")
        updater.restart()
        try quit()
        XCTAssertEqual(engine.asked, ["lets go"], "This restart is what the user wants")
        XCTAssertEqual(quits, 3)
        XCTAssertTrue(laterMemory.takeRestart(now: start + time))
    }

    /// The real engine, with Sparkle's part played by the test.
    func testTheEndWaitsUntilTheInstallerIsGone() async throws {
        let engine = SparkleEngine(starts: false)
        let sparkle = SPUUpdater(
            hostBundle: .main, applicationBundle: .main,
            userDriver: SPUStandardUserDriver(hostBundle: .main, delegate: nil), delegate: nil
        )
        var (events, orders, ends) = ([UpdateEvent](), 0, 0)
        engine.onEvent = { events.append($0) }
        func finishRound() { engine.updater(sparkle, didFinishUpdateCycleFor: .updatesInBackground, error: nil) }

        _ = engine.updater(sparkle, willInstallUpdateOnQuit: .empty()) { orders += 1 }
        XCTAssertFalse(engine.holdsEnd { ends += 1 }, "Whatever is ready may be put in place at the end")
        engine.install()
        XCTAssertTrue(engine.updaterShouldRelaunchApplication(sparkle))
        engine.check(.stable, gets: true)
        XCTAssertFalse(engine.updaterShouldRelaunchApplication(sparkle))
        XCTAssertEqual(orders, 2)
        XCTAssertTrue(engine.holdsEnd { ends += 1 })
        // The round has ended, but nobody has sent the installer away yet.
        finishRound()
        try await Task.sleep(for: .seconds(1.3))
        XCTAssertEqual(ends, 0)
        // The next one has not found it any more.
        finishRound()
        XCTAssertEqual(ends, 1)
        try await Task.sleep(for: .seconds(1.3))
        XCTAssertEqual(ends, 1)
        XCTAssertEqual(events, [.ready("")], "Nothing new is looked for")
    }

    /// The engine waits a second more before it looks for something new, and must not do that any more then.
    func testWhoeverQuitsWhenTheInstallerHasJustGoneDoesNotWaitForANewVersion() async throws {
        let engine = SparkleEngine(starts: false)
        let sparkle = SPUUpdater(
            hostBundle: .main, applicationBundle: .main,
            userDriver: SPUStandardUserDriver(hostBundle: .main, delegate: nil), delegate: nil
        )
        var (events, ends) = ([UpdateEvent](), 0)
        engine.onEvent = { events.append($0) }
        func finishRound() { engine.updater(sparkle, didFinishUpdateCycleFor: .updatesInBackground, error: nil) }

        _ = engine.updater(sparkle, willInstallUpdateOnQuit: .empty()) {}
        engine.check(.stable, gets: true)
        finishRound()
        try await Task.sleep(for: .seconds(1.3))
        finishRound()
        XCTAssertTrue(engine.holdsEnd { ends += 1 })
        XCTAssertEqual(ends, 0)
        try await Task.sleep(for: .seconds(1.3))
        XCTAssertEqual(ends, 1)
        XCTAssertEqual(events, [.ready("")], "Nothing new is looked for")
    }

    /// Of the same place or another, it is the user's as well, and they may be in the middle of something in it.
    func testItDoesNotRestartWhileAnotherFreeSkyRuns() {
        let (_, updater) = make()
        engine.onEvent?(.ready("0.1.2"))
        isAlone = false
        time = 10_000
        updater.tick()
        XCTAssertEqual(engine.restarts, 0)
        isAlone = true
        updater.tick()
        XCTAssertEqual(engine.restarts, 1)
    }

    /// The bar may be only its edge then, and the question is gone after a restart.
    func testAQuestionThatNobodyHasAnsweredKeepsItFromRestarting() {
        let (vm, _) = make()
        vm.apply(.question(text: "Which of the two?"))
        XCTAssertFalse(vm.isPanelVisible)
        XCTAssertTrue(vm.use.isAny)
        vm.dismissWord()
        XCTAssertFalse(vm.use.isAny)
    }

    /// One that waits for the connection goes on after a restart as well as before.
    func testAWaitingDownloadDoesNotKeepItFromRestarting() {
        let (vm, _) = make()
        vm.apply(.onDevice(setup: .downloading(done: 1, bytes: 10, waiting: false)))
        XCTAssertTrue(vm.use.isAny)
        vm.apply(.onDevice(setup: .downloading(done: 1, bytes: 10, waiting: true)))
        XCTAssertFalse(vm.use.isAny)
    }

    func testWhoeverLeavesTheNightlyVersionsGetsNoOtherOne() {
        let nightly = "0.2.0-nightly.20261230"
        for automatic in [true, false] {
            let (vm, updater) = make(automatic: automatic, channel: .nightly)
            let next = automatic ? ["stable gets"] : ["lets go"]
            func leave() { configure(vm, automatic: automatic) }
            func comeBack() { configure(vm, automatic: automatic, channel: .nightly) }

            // It is ready, and would be put in place at the end.
            updater.get()
            engine.onEvent?(.downloading(nightly, isNightly: true, notes: nil))
            engine.onEvent?(.ready(nightly))
            engine.asked = []
            leave()
            XCTAssertEqual(engine.asked, next)
            XCTAssertEqual(updater.state, automatic ? .checking : .current(checked: nil))
            updater.restart()
            XCTAssertEqual(engine.restarts, 0)
            if automatic { engine.onEvent?(.nothingNew) }

            // It is still on its way, and nothing can stop it before it is ready.
            comeBack()
            if !automatic { updater.get() }
            engine.onEvent?(.downloading(nightly, isNightly: true, notes: nil))
            engine.asked = []
            leave()
            XCTAssertEqual(line(updater), "Looking for a new version")
            XCTAssertEqual(engine.asked, [])
            engine.onEvent?(.ready(nightly))
            XCTAssertNil(updater.readyVersion)
            XCTAssertEqual(engine.asked, next)
            if automatic { engine.onEvent?(.nothingNew) }

            // It is only found after that.
            comeBack()
            if !automatic { updater.get() }
            engine.asked = []
            leave()
            engine.onEvent?(.downloading(nightly, isNightly: true, notes: nil))
            XCTAssertEqual(line(updater), "Looking for a new version")
            engine.onEvent?(.failed(.unreachable))
            XCTAssertEqual(engine.asked, next)
            if automatic { engine.onEvent?(.nothingNew) }

            // They have thought about it again.
            comeBack()
            if !automatic { updater.get() }
            engine.onEvent?(.downloading(nightly, isNightly: true, notes: nil))
            engine.asked = []
            leave()
            comeBack()
            engine.onEvent?(.ready(nightly))
            XCTAssertEqual(updater.readyVersion, nightly)
            XCTAssertEqual(engine.asked, [])
        }
    }

    /// The nightly list has those as well.
    func testAStableVersionIsKeptWhateverTheUserWants() {
        let (vm, updater) = make(channel: .nightly)
        engine.onEvent?(.downloading("0.1.2", notes: nil))
        engine.onEvent?(.ready("0.1.2"))
        configure(vm)
        configure(vm, channel: .nightly)
        XCTAssertEqual(updater.readyVersion, "0.1.2")
        XCTAssertEqual(engine.asked, [])
    }

    func testWhoeverComesBackFromTheNightlyVersionsIsToldWhatToExpect() throws {
        let (vm, updater) = make(version: "0.2.0-nightly.20261230", channel: .nightly)
        XCTAssertFalse(updater.isAhead)
        configure(vm)
        XCTAssertTrue(updater.isAhead)
        engine.onEvent?(.nothingNew)
        XCTAssertTrue(updater.isAhead)
        try withVoiceOver {
            var opened: [URL] = []
            let window = show(UpdateSettings(viewModel: vm).frame(width: 600).environment(\.openURL, OpenURLAction {
                opened.append($0)
                return .handled
            }))
            defer { window.orderOut(nil) }
            XCTAssertTrue(told(.staticText, "accessibilityValue", in: window).contains(
                "This nightly version is newer than the last stable one. The next stable version will replace it."
            ))
            let link = elements(.link, in: window.contentView).first {
                $0.value(forKey: "accessibilityLabel") as? String == "Download the Last Stable Version"
            }
            _ = try XCTUnwrap(link).perform(NSSelectorFromString("accessibilityPerformPress"))
            XCTAssertEqual(opened, [Updater.stable])
        }
        engine.onEvent?(.downloading("0.2.0", notes: nil))
        XCTAssertFalse(updater.isAhead, "There it is")
        engine.onEvent?(.ready("0.2.0"))
        XCTAssertFalse(updater.isAhead)
        XCTAssertFalse(make().1.isAhead, "A stable one is running")
        XCTAssertEqual(Updater.stable.absoluteString,
                       "https://github.com/stefanodecillis/freesky/releases/latest/download/FreeSky.dmg")
    }

    func testTheUserGetsItAtOnceAndIsAskedOnlyWhenATaskWouldEnd() {
        let (vm, updater) = make()
        var questions: [() -> Void] = []
        vm.onAskToRestart = { questions.append($0) }
        vm.restartToUpdate()
        XCTAssertEqual(engine.restarts, 0, "There is nothing yet")
        engine.onEvent?(.ready("0.1.2"))
        vm.isSettingsWindowThere = true
        for state in [SessionState.executing, .humanControl, .awaitingConfirmation] {
            vm.apply(.state(state: state))
            vm.restartToUpdate()
        }
        XCTAssertEqual(questions.count, 3)
        XCTAssertEqual(engine.restarts, 0, "Not before the answer, and never after \"Later\"")
        questions[2]()
        XCTAssertEqual(engine.restarts, 1)
        XCTAssertTrue(updater.mayQuit(), "The user has asked for it, with a task and the settings open")
        XCTAssertTrue(laterMemory.takeRestart(now: start + time + 5), "It comes back without the bar and the microphone")

        vm.apply(.state(state: .listening))
        vm.restartToUpdate()
        XCTAssertEqual(questions.count, 3)
        XCTAssertEqual(engine.restarts, 2)
        // It took a while to answer, and by then it could not be installed any more.
        engine.onEvent?(.failed(.notInstalled))
        questions[0]()
        XCTAssertEqual(engine.restarts, 2)
    }

    /// Nothing is pressed or typed any more while the new version takes over.
    func testTheTaskIsStoppedBeforeTheRestart() {
        final class Core: FreeSkyCore, @unchecked Sendable {
            let events = AsyncStream<Event> { $0.finish() }
            var commands: [Command] = []
            func send(_ command: Command) -> Bool { commands.append(command); return true }
            func emergencyStop() {}
            func pushFrame(_ frame: CapturedFrame) {}
            func pushAudio(_ samples: [Int16]) {}
            func reportHumanActivity(_ activity: HumanActivity) {}
            func shutdown() {}
        }
        let core = Core()
        let vm = AppViewModel(core: core, updater: Updater(version: "0.1.0", engine: engine, memory: memory))
        engine.onEvent?(.ready("0.1.2"))
        for (state, commands) in [(SessionState.executing, [Command.stop]), (.listening, [])] {
            vm.apply(.state(state: .executing))
            vm.onAskToRestart = { answer in
                // The task may have ended by itself while the question was there.
                vm.apply(.state(state: state))
                core.commands = []
                answer()
            }
            vm.restartToUpdate()
            XCTAssertEqual(core.commands, commands)
        }
        XCTAssertEqual(engine.restarts, 2)
    }

    func testWithoutTheAutomaticNothingHappensUnasked() {
        let (_, updater) = make(automatic: false)
        time = 100_000
        updater.tick()
        XCTAssertEqual(engine.asked, [])
        updater.check()
        XCTAssertEqual(engine.asked, ["stable looks"])
        engine.onEvent?(.found("0.1.2", notes: nil))
        XCTAssertEqual(line(updater), "0.1.2 is available.")
        updater.get()
        XCTAssertEqual(engine.asked.last, "stable gets")
        engine.onEvent?(.downloading("0.1.2", notes: nil))
        engine.onEvent?(.ready("0.1.2"))
        XCTAssertEqual(line(updater), "0.1.2 is ready. It is put in place when you quit FreeSky.")
        time = 200_000
        updater.tick()
        XCTAssertEqual(engine.restarts, 0)
    }

    func testAChangeInTheSettingsIsFollowedAtOnce() {
        let (vm, updater) = make()
        XCTAssertEqual(engine.asked, [], "The first settings are no change")
        configure(vm, channel: .nightly)
        XCTAssertEqual(engine.asked, ["nightly gets"])
        // Not twice at a time, but what comes is of the wrong channel by then.
        configure(vm)
        XCTAssertEqual(engine.asked.count, 1)
        engine.onEvent?(.nothingNew)
        XCTAssertEqual(engine.asked, ["nightly gets", "stable gets"])
        XCTAssertEqual(updater.state, .checking)
        engine.onEvent?(.nothingNew)
        XCTAssertEqual(line(updater), "Up to date, checked just now")
        configure(vm, automatic: false)
        configure(vm, automatic: false, channel: .nightly)
        XCTAssertEqual(engine.asked.count, 2)
        XCTAssertEqual(line(updater), "Not checked yet")
        configure(vm, channel: .nightly)
        XCTAssertEqual(engine.asked.last, "nightly gets")
    }

    func testAFailureIsToldAndTriedAgain() {
        let (_, updater) = make()
        time = 60
        updater.tick()
        engine.onEvent?(.failed(.unreachable))
        XCTAssertTrue(updater.canCheck)
        time = 60 + 3600
        updater.tick()
        XCTAssertEqual(engine.asked.count, 2)
        engine.onEvent?(.nothingNew)
        time += 2 * 3600 + 30
        XCTAssertEqual(line(updater), "Up to date, checked 2 hours ago")
        // Known to the next start as well.
        XCTAssertEqual(Updater(engine: engine, memory: memory).state, .current(checked: start + 60 + 3600))
    }

    /// All of it would come once more.
    func testWhatCameAndCouldNotBeUsedIsNotGotEveryHour() {
        for failure in [UpdateFailure.notGenuine, .noRoom, .notInstalled, .broken] {
            let (_, updater) = make()
            engine.onEvent?(.failed(failure))
            engine.asked = []
            time += 6 * 3600 - 1
            updater.tick()
            XCTAssertEqual(engine.asked, [], "\(failure)")
            time += 1
            updater.tick()
            XCTAssertEqual(engine.asked, ["stable gets"], "\(failure)")
        }
    }

    /// It was marked for a quiet start, and then nothing came of it.
    func testAFailedRestartLeavesTheNextStartAlone() {
        let (_, updater) = make()
        engine.onEvent?(.ready("0.1.2"))
        updater.restart()
        engine.onEvent?(.failed(.notInstalled))
        XCTAssertFalse(laterMemory.takeRestart(now: start + time))
        memory.markRestart(start)
        XCTAssertFalse(laterMemory.takeRestart(now: start + 3600), "Too long ago to be the reason")
        // Sparkle has ended it and could do no more. Whoever opens it now wants to see it.
        memory.markRestart(start)
        XCTAssertFalse(memory.takeRestart(now: start + 5), "It is still the old one")
        XCTAssertFalse(laterMemory.takeRestart(now: start + 5))
    }

    func testABuildOfOnesOwnAndAWrongPlaceSaySoAndAskNobody() {
        for (updater, words) in [
            (Updater(memory: memory), "This is a build of your own. It does not update itself."),
            (Updater(place: .locked, memory: memory),
             "FreeSky cannot update itself, because this account may not change it where it is."),
            (Updater(place: .passing, memory: memory), "To update itself, FreeSky has to be in the Applications folder."),
        ] {
            updater.follow(Updates())
            updater.follow(Updates(channel: .nightly))
            updater.check()
            XCTAssertFalse(updater.isAble)
            XCTAssertEqual(line(updater), words)
        }
    }

    func testTheMenuOffersWhatThereIsToDo() {
        let (vm, updater) = make()
        var opened = 0
        vm.onShowSettings = { opened += 1 }
        func choose(_ title: String) -> Bool {
            _ = NSApplication.shared
            let menu = NSMenu()
            PanelMenu.fill(menu, for: vm)
            guard let item = menu.items.firstIndex(where: { $0.title == title && $0.isEnabled }) else { return false }
            menu.performActionForItem(at: item)
            return true
        }
        XCTAssertTrue(choose("Check for Updates…"))
        XCTAssertEqual(engine.asked, ["stable gets"])
        XCTAssertEqual(opened, 1)
        XCTAssertEqual(vm.selectedSettingsSection, .general)
        engine.onEvent?(.found("0.1.2", notes: nil))
        XCTAssertTrue(choose("0.1.2 Is Available…"))
        engine.onEvent?(.ready("0.1.2"))
        var questions = 0
        vm.onAskToRestart = { _ in questions += 1 }
        vm.apply(.state(state: .executing))
        XCTAssertTrue(choose("Restart to Update"))
        XCTAssertEqual([questions, engine.restarts], [1, 0])
        vm.apply(.state(state: .idle))
        XCTAssertTrue(choose("Restart to Update"))
        XCTAssertEqual(engine.restarts, 1)
        XCTAssertEqual(updater.readyVersion, "0.1.2")
    }

    func testAMinimisedWindowIsStillInUse() throws {
        let (vm, _) = make()
        let (_, window) = try open(vm)
        NotificationCenter.default.post(name: NSWindow.didMiniaturizeNotification, object: window())
        XCTAssertFalse(vm.areSettingsOpen)
        XCTAssertTrue(vm.use.isAny)
        window().close()
        XCTAssertFalse(vm.use.isAny)
    }

    /// As `scripts/release/appcast.sh` writes it.
    func testNightlyVersionsAreOnlyForThoseWhoWantThem() {
        XCTAssertEqual(SparkleEngine.channels(for: .stable), [])
        XCTAssertEqual(SparkleEngine.channels(for: .nightly), ["nightly"])
    }

    private func failure(_ error: SUError, because cause: NSError?, room: Int64? = nil) -> UpdateFailure {
        SparkleEngine.failure(NSError(
            domain: SUSparkleErrorDomain, code: Int(error.rawValue),
            userInfo: cause.map { [NSUnderlyingErrorKey: $0] } ?? [:]
        ), room: room)
    }

    func testOnlyAWrongSignatureIsCalledOne() {
        func failure(_ error: SUError, because cause: SUError? = nil) -> UpdateFailure {
            self.failure(error, because: cause.map { NSError(domain: SUSparkleErrorDomain, code: Int($0.rawValue)) })
        }
        XCTAssertEqual(failure(.downloadError), .unreachable)
        XCTAssertEqual(failure(.signatureError), .notGenuine)
        XCTAssertEqual(failure(.appcastParseError), .notGenuine)
        XCTAssertEqual(failure(.installationError), .notInstalled)
        // This is how Sparkle tells of an archive that somebody has changed.
        XCTAssertEqual(failure(.installationError, because: .validationError), .notGenuine)
        XCTAssertEqual(failure(.installationError, because: .fileCopyFailure), .notInstalled)
        XCTAssertEqual(SparkleEngine.failure(NSError(domain: NSCocoaErrorDomain, code: 1)), .notInstalled)
    }

    /// The words are Sparkle's, from its `SPUAppcastSigningValidator`: it has no number for this. The trial with the
    /// real one shows whether they are still the same.
    func testTheLoginPageOfAHotelIsNoForgery() {
        func answer(_ words: String) -> NSError {
            NSError(domain: SUSparkleErrorDomain, code: Int(SUError.validationError.rawValue), userInfo: [
                NSLocalizedDescriptionKey: words,
            ])
        }
        let unsigned = answer("Failed to validate the appcast because there is no EdDSA signature in the appcast")
        XCTAssertEqual(failure(.appcastParseError, because: unsigned), .unreachable)
        XCTAssertEqual(failure(.appcastParseError, because: answer("The signature does not match")), .notGenuine)
    }

    func testAFullDiskIsNotTheFaultOfTheNetwork() {
        func cause(_ domain: String, _ code: Int, because: NSError? = nil) -> NSError {
            NSError(domain: domain, code: code, userInfo: because.map { [NSUnderlyingErrorKey: $0] } ?? [:])
        }
        for full in [
            cause(NSPOSIXErrorDomain, Int(ENOSPC)), cause(NSPOSIXErrorDomain, Int(EDQUOT)),
            cause(NSCocoaErrorDomain, NSFileWriteOutOfSpaceError),
            cause(NSURLErrorDomain, NSURLErrorCannotWriteToFile), cause(NSURLErrorDomain, NSURLErrorCannotCreateFile),
            cause(NSURLErrorDomain, NSURLErrorUnknown, because: cause(NSPOSIXErrorDomain, Int(ENOSPC))),
        ] {
            XCTAssertEqual(failure(.downloadError, because: full), .noRoom, "\(full)")
            XCTAssertEqual(failure(.installationError, because: full), .noRoom, "\(full)")
        }
        let offline = cause(NSURLErrorDomain, NSURLErrorNotConnectedToInternet)
        XCTAssertEqual(failure(.downloadError, because: offline, room: 0), .unreachable)
        // What unpacks it only says that it could not.
        XCTAssertEqual(failure(.unarchivingError, because: nil, room: 100_000_000), .noRoom)
        XCTAssertEqual(failure(.unarchivingError, because: nil, room: 100_000_000_000), .notInstalled)
    }

    func testEveryFailureHasASentenceOfItsOwn() {
        let (_, updater) = make()
        for (failure, words) in [
            (UpdateFailure.unreachable, "New versions cannot be reached at the moment."),
            (.notGenuine, "The update could not be verified, so it was not installed."),
            (.noRoom, "There is not enough room on this Mac for the new version."),
            (.notInstalled, "The new version could not be installed."),
            (.broken, "The part of FreeSky that updates it does not start. Download FreeSky again to repair it."),
        ] {
            engine.onEvent?(.failed(failure))
            XCTAssertEqual(line(updater), words)
            XCTAssertTrue(updater.canCheck)
        }
    }
}
