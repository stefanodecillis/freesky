import AppKit
import Sparkle
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

@MainActor
final class UpdaterTests: XCTestCase {
    private final class Engine: UpdateEngine {
        var onEvent: ((UpdateEvent) -> Void)?
        var asked: [String] = []
        var restarts = 0

        func check(_ channel: UpdateChannel, gets: Bool) { asked.append("\(channel) \(gets ? "gets" : "looks")") }
        func install() { restarts += 1 }
    }

    private let engine = Engine()
    private var time: TimeInterval = 0
    /// Nothing of a test stays in the settings of whoever runs it.
    private let file = NSTemporaryDirectory() + "freesky-tests-\(UUID().uuidString)"
    private lazy var defaults = UserDefaults(suiteName: file)!
    private var memory: UpdateMemory { UpdateMemory(defaults) }
    private let start = Date(timeIntervalSince1970: 1_800_000_000)

    override func tearDown() async throws { try? FileManager.default.removeItem(atPath: file + ".plist") }

    /// Both have the same time.
    private func make(automatic: Bool = true) -> (AppViewModel, Updater) {
        let updater = Updater(
            version: "0.1.0", engine: engine, memory: memory, now: { [unowned self] in start + time },
            uptime: { [unowned self] in time }
        )
        let vm = AppViewModel(core: DemoCore(), updater: updater)
        configure(vm, automatic: automatic)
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
        XCTAssertTrue(memory.takeRestart(now: start + time + 5))
        XCTAssertFalse(memory.takeRestart(now: start + time + 5), "The next start is the user's own")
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
        XCTAssertFalse(updater.mayQuit())
        XCTAssertFalse(memory.takeRestart(now: start + time), "It did not come to that")
        XCTAssertTrue(updater.mayQuit(), "Now it is the user who quits")
        XCTAssertTrue(memory.takeRestart(now: start + time), "It is started again all the same, and must not listen then")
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
        XCTAssertTrue(memory.takeRestart(now: start + time + 5), "It comes back without the bar and the microphone")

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

    /// It was marked for a quiet start, and then nothing came of it.
    func testAFailedRestartLeavesTheNextStartAlone() {
        let (_, updater) = make()
        engine.onEvent?(.ready("0.1.2"))
        updater.restart()
        engine.onEvent?(.failed(.notInstalled))
        XCTAssertFalse(memory.takeRestart(now: start + time))
        memory.markRestart(start)
        XCTAssertFalse(memory.takeRestart(now: start + 3600), "Too long ago to be the reason")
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
        XCTAssertTrue(choose("Check for Updates..."))
        XCTAssertEqual(engine.asked, ["stable gets"])
        XCTAssertEqual(opened, 1)
        XCTAssertEqual(vm.selectedSettingsSection, .general)
        engine.onEvent?(.found("0.1.2", notes: nil))
        XCTAssertTrue(choose("0.1.2 Is Available..."))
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

    func testOnlyAWrongSignatureIsCalledOne() {
        func failure(_ error: SUError, because cause: SUError? = nil) -> UpdateFailure {
            let cause = cause.map { NSError(domain: SUSparkleErrorDomain, code: Int($0.rawValue)) }
            return SparkleEngine.failure(NSError(
                domain: SUSparkleErrorDomain, code: Int(error.rawValue),
                userInfo: cause.map { [NSUnderlyingErrorKey: $0] } ?? [:]
            ))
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
}
