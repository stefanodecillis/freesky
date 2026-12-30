import AppKit
import SwiftUI
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

/// Listening on this Mac itself, as its owner sees and hears of it.
@MainActor
final class OnDeviceListeningTests: XCTestCase {
    private final class Core: FreeSkyCore, @unchecked Sendable {
        let events = AsyncStream<Event> { $0.finish() }
        private let lock = NSLock()
        private var sent: [Command] = []
        var commands: [Command] { lock.withLock { sent } }
        func send(_ command: Command) -> Bool { lock.withLock { sent.append(command) }; return true }
        func emergencyStop() {}
        func pushFrame(_ frame: CapturedFrame) {}
        func pushAudio(_ samples: [Int16]) {}
        func reportHumanActivity(_ activity: HumanActivity) {}
        func shutdown() {}
    }

    private static let bytes: UInt64 = 279_170_720
    private static let done: UInt64 = 85_200_000
    private let absent = OnDeviceSetup.absent(bytes: bytes)
    private let half = OnDeviceSetup.downloading(done: done, bytes: bytes, waiting: false)
    private let ready = OnDeviceSetup.ready(bytes: bytes)
    private let noRoom = OnDeviceSetup.failed(why: .noRoom, needed: 399_000_001, bytes: bytes)
    private let plan = Provider(id: "chatgpt", style: .openai, baseUrl: "https://api.openai.com/v1", account: .chatgpt)
    private let gemini = ModelRef(provider: "chatgpt", model: "gemini-3-flash")

    private func config(_ transcriber: ModelRef? = nil, isConnected: Bool = true) -> Config {
        var config = Config()
        if isConnected { config.providers = [plan] }
        config.transcriber = transcriber
        return config
    }

    private func model(_ setup: OnDeviceSetup, _ config: Config, core: Core = Core()) -> AppViewModel {
        let vm = AppViewModel(core: core)
        vm.apply(.configChanged(config: config))
        vm.apply(.onDevice(setup: setup))
        return vm
    }

    // MARK: - The row

    func testTheRowSaysHowFarItIs() {
        func fault(_ why: SetupFault) -> OnDeviceSetup { .failed(why: why, needed: 0, bytes: Self.bytes) }
        func loading(_ done: UInt64, waiting: Bool) -> OnDeviceSetup {
            .downloading(done: done, bytes: Self.bytes, waiting: waiting)
        }
        let offer = "You can type your tasks. To speak them, let this Mac listen."
        let needs = " It is free, needs one download of 279 MB, and understands English, Italian, French, German, Spanish, Portuguese and Japanese."
        let begins = "Getting ready to listen. You can go on meanwhile."
        let elsewhere = "or connect Gemini or OpenAI to speak."
        let bar = ListeningRow.Progress(done: Self.done, bytes: Self.bytes)
        let rows: [(OnDeviceSetup, ModelRef?, String, ListeningButton?, ListeningRow.Progress?)] = [
            (absent, nil, offer + needs, .setUp, nil),
            (noRoom, nil, offer + needs, .setUp, nil),
            (ready, nil, offer, .setUp, nil),
            (absent, .onDevice, begins, .cancel, nil),
            (loading(0, waiting: false), .onDevice, begins, .cancel, nil),
            (half, .onDevice, "Getting ready to listen: 85 of 279 MB. You can go on meanwhile.", .cancel, bar),
            (
                loading(Self.done, waiting: true), .onDevice,
                "The download is interrupted at 85 of 279 MB. It continues when the connection is back.", .cancel, bar
            ),
            (
                loading(0, waiting: true), .onDevice, "There is no connection. The download begins when it is back.",
                .cancel, .init(done: 0, bytes: Self.bytes)
            ),
            (ready, .onDevice, "Writes down what you say, on this Mac. The recording does not leave it.", nil, nil),
            (noRoom, .onDevice, "There is not enough room on this Mac. Free 400 MB, then try again.", .tryAgain, nil),
            (fault(.disk), .onDevice, "FreeSky could not save the download on this Mac.", .tryAgain, nil),
            (fault(.damaged), .onDevice, "The download arrived damaged. Try again, \(elsewhere)", .tryAgain, nil),
            (
                fault(.gone), .onDevice, "The download is not available any more. Update FreeSky, \(elsewhere)",
                .tryAgain, nil
            ),
        ]
        for (setup, chosen, line, button, progress) in rows {
            let row = ListeningRow(setup, config: config(chosen), offersModels: false)
            XCTAssertEqual(row?.line, line)
            XCTAssertEqual(row?.button, button, line)
            XCTAssertEqual(row?.progress, progress, line)
            XCTAssertEqual(row?.isFailure, button == .tryAgain, line)
        }
        for (setup, line) in [(absent, offer + needs), (ready, offer)] {
            let row = ListeningRow(setup, config: config(), offersModels: true)
            XCTAssertEqual(row?.line, line + " Or choose a model here.")
        }

        // It is only the second to listen.
        var both = config(.onDevice)
        both.live = ModelRef(provider: "chatgpt", model: "gpt-realtime-2.1")
        XCTAssertEqual(ListeningRow(ready, config: both, offersModels: true)?.line.hasPrefix("Writes down"), true)
        both.voice.repliesAloud = true
        XCTAssertEqual(
            ListeningRow(ready, config: both, offersModels: true)?.line, "Steps in when the voice model cannot listen."
        )

        // Nothing changes for whoever has another listener, or a Mac that cannot do it.
        XCTAssertNil(ListeningRow(absent, config: config(gemini), offersModels: true))
        XCTAssertNil(ListeningRow(.unsupported, config: config(), offersModels: false))
        XCTAssertEqual(
            model(.unsupported, config()).modelMenu(.listening).detail(.listening),
            Strings.Models.nobodyListens(isOffered: false)
        )
    }

    func testItsButtonsSetUpCancelAndTryAgain() {
        let core = Core()
        let vm = model(half, config(.onDevice), core: core)
        vm.press(.setUp)
        vm.press(.tryAgain)
        XCTAssertEqual(core.commands, [.listenOnDevice, .listenOnDevice])
        // The core knows who listened before, and brings them back.
        vm.press(.cancel)
        vm.removeOnDevice()
        XCTAssertEqual(core.commands.suffix(2), [.removeOnDevice, .removeOnDevice])
    }

    // MARK: - The menu

    func testTheMenuOffersThisMacOnceAndOnlyForListening() {
        let lists = ["chatgpt": ModelList.known(DemoCore.models)]
        func menu(_ purpose: Purpose, _ setup: OnDeviceSetup, _ config: Config) -> ModelMenu {
            ModelMenu(purpose, config: config, lists: lists, onDevice: setup)
        }
        for setup in [absent, half, noRoom, ready] {
            for chosen in [nil, ModelRef.onDevice, ModelRef(provider: "on_device", model: "another"), gemini] {
                let menu = menu(.listening, setup, config(chosen))
                XCTAssertEqual(menu.onDevice?.name, "On this Mac")
                let others = menu.recommended + menu.groups.flatMap(\.choices)
                XCTAssertFalse(others.contains { $0.provider == "on_device" })
                XCTAssertEqual(menu.chosen == menu.onDevice, chosen?.isOnDevice == true, "The tick stands beside it")
            }
        }
        XCTAssertNil(menu(.tasks, ready, config(.onDevice)).onDevice)
        XCTAssertNil(menu(.voice, ready, config(.onDevice)).onDevice)
        let old = menu(.listening, .unsupported, config(.onDevice))
        XCTAssertNil(old.onDevice)
        XCTAssertEqual(old.chosen?.name, "On this Mac", "Nobody reads the name of a model, not even before the core has told")
    }

    func testChoosingItIsAChangeOfTheSettings() throws {
        let core = Core()
        let vm = model(absent, config(), core: core)
        let here = try XCTUnwrap(vm.modelMenu(.listening).onDevice)
        vm.choose(ModelRef(provider: here.provider, model: here.model), for: .listening)
        XCTAssertEqual(core.commands, [.setConfig(config: config(.onDevice))])
    }

    func testTheSheetForAnotherModelDoesNotBeginWithThisMac() {
        XCTAssertEqual(model(ready, config(.onDevice)).modelToChange(for: .listening), ModelRef(provider: "chatgpt"))
        XCTAssertEqual(model(ready, config(gemini)).modelToChange(for: .listening), gemini)
    }

    // MARK: - Testing

    func testItIsTestedOnlyWhenItIsReady() {
        let core = Core()
        let vm = model(half, config(.onDevice), core: core)
        XCTAssertEqual(vm.chosenModels, [], "Nothing can be tested, and the button says so")
        vm.testChosenModels()
        XCTAssertEqual(core.commands, [])

        let failed = Event.providerTested(provider: "on_device", model: "granite-speech-5.0", error: "No.", latencyMs: 0)
        vm.apply(failed)
        XCTAssertNil(vm.chosenTest(for: .listening), "How far it is matters more")
        vm.apply(.onDevice(setup: ready))
        XCTAssertNil(vm.chosenTest(for: .listening), "That was about another download")
        vm.apply(failed)
        XCTAssertEqual(vm.chosenTest(for: .listening)?.error, "No.")
        vm.testChosenModels()
        XCTAssertEqual(core.commands, [.testProvider(provider: "on_device", model: "granite-speech-5.0")])
    }

    // MARK: - In reach

    func testTheRowsAreInReachWithoutAService() {
        for (setup, chosen, isConnected, models, connected) in [
            (absent, nil, false, false, false), (absent, .onDevice, false, true, false),
            (ready, .onDevice, false, true, true), (ready, nil, false, false, true), (absent, nil, true, true, true),
        ] as [(OnDeviceSetup, ModelRef?, Bool, Bool, Bool)] {
            let vm = model(setup, config(chosen, isConnected: isConnected))
            XCTAssertEqual([vm.showsModels, vm.showsConnected], [models, connected], "\(setup)")
        }

        // In the windows themselves. The bar of the download is there only with its row.
        for setup in [half, noRoom] {
            let vm = model(setup, config(.onDevice, isConnected: false))
            let settings = show(AISettingsView(viewModel: vm).formStyle(.grouped).frame(width: 600, height: 600))
            let first = show(FirstRunView(viewModel: vm))
            for window in [settings, first] {
                XCTAssertEqual(all(NSProgressIndicator.self, in: window.contentView).count, setup == half ? 1 : 0)
                window.orderOut(nil)
            }
        }
    }

    func testTheSheetOffersItAndTellsHowItGoes() throws {
        let core = Core()
        let vm = model(absent, config(), core: core)
        vm.apply(.connecting(step: .done(provider: "chatgpt")))
        // A click beside the button must not open a page on the Mac of whoever runs the tests.
        let nowhere = OpenURLAction { _ in .discarded }
        let window = show(ConnectSheet(viewModel: vm, request: ConnectRequest(.chatGPT)).environment(\.openURL, nowhere))
        defer { window.orderOut(nil) }
        let indicators = { self.all(NSProgressIndicator.self, in: window.contentView).count }
        // The small button is the first thing above the large one.
        for y in stride(from: 60.0, to: 110, by: 8) where core.commands.isEmpty {
            try click(window, at: NSPoint(x: 200, y: y))
        }
        XCTAssertEqual(core.commands, [.listenOnDevice])
        vm.apply(.configChanged(config: config(.onDevice)))
        vm.apply(.onDevice(setup: half))
        settle()
        XCTAssertEqual(indicators(), 1)

        // Whoever has set it up before is not told of it here.
        let other = model(half, config(.onDevice))
        other.apply(.connecting(step: .done(provider: "chatgpt")))
        let quiet = show(ConnectSheet(viewModel: other, request: ConnectRequest(.chatGPT)))
        defer { quiet.orderOut(nil) }
        XCTAssertEqual(all(NSProgressIndicator.self, in: quiet.contentView).count, 0)
    }

    // MARK: - The bar

    func testTheBarSaysHowItGoesOnAfterSomebodyWantedToSpeak() {
        func loading(_ done: UInt64, waiting: Bool = false) -> OnDeviceSetup {
            .downloading(done: done, bytes: 1000, waiting: waiting)
        }
        let nobody = "Nothing is set up to listen to you."
        let meanwhile = "You can type meanwhile."
        let back = "It continues when the connection is back. You can type meanwhile."
        let rows: [(OnDeviceSetup, ModelRef?, String, String, ListeningButton?)] = [
            (absent, nil, nobody, "This Mac can do it, with one download of 279 MB.", .setUp),
            (ready, nil, nobody, "This Mac can do it.", .setUp),
            (absent, .onDevice, "Getting ready to listen.", meanwhile, nil),
            (loading(9), .onDevice, "Getting ready to listen.", meanwhile, nil),
            (loading(409), .onDevice, "Getting ready to listen: 40 %.", meanwhile, nil),
            (loading(409, waiting: true), .onDevice, "Getting ready to listen: 40 %.", back, nil),
            (ready, .onDevice, "FreeSky can listen now.", "Turn on the microphone and speak.", nil),
            (
                noRoom, .onDevice, "Listening could not be set up.",
                "There is not enough room on this Mac. Free 400 MB, then try again.", .tryAgain
            ),
        ]
        for (setup, chosen, text, detail, button) in rows {
            let vm = model(setup, config(chosen))
            XCTAssertNil(vm.bar.caption, "Never by itself: \(text)")
            vm.apply(.onDeviceNeeded)
            XCTAssertEqual(vm.bar.caption?.text, text)
            XCTAssertEqual(vm.bar.caption?.detail, detail)
            XCTAssertEqual(vm.bar.caption?.button, button, text)
            XCTAssertEqual(vm.bar.caption?.isProblem, button == .tryAgain, "Only a failure is red: \(text)")
            for state in [SessionState.executing, .humanControl, .awaitingConfirmation] {
                vm.apply(.state(state: state))
                vm.apply(.onDeviceNeeded)
                XCTAssertEqual(vm.bar.caption?.text, text, "\(state)")
                XCTAssertNil(vm.bar.caption?.button, "The core would refuse it")
            }
        }
        let vm = model(.unsupported, config())
        vm.apply(.onDeviceNeeded)
        XCTAssertNil(vm.bar.caption)
    }

    func testTheBarSaysItUntilItIsOver() {
        let live = ModelRef(provider: "chatgpt", model: "gpt-realtime-2.1")
        var speaking = config(.onDevice)
        speaking.live = live
        let other = config(gemini)
        let ends: [(String, @MainActor (AppViewModel) -> Void)] = [
            ("closed", { $0.minimisePanel() }),
            ("dismissed", { $0.dismissListening() }),
            ("a task", { $0.apply(.state(state: .executing)) }),
            ("the microphone", { $0.apply(.capturing(screen: true, microphone: true)) }),
            ("another listener", { $0.apply(.configChanged(config: other)) }),
            ("a voice model", { $0.apply(.configChanged(config: speaking)) }),
        ]
        for (name, end) in ends {
            let vm = model(half, config(.onDevice))
            vm.isPanelVisible = true
            vm.apply(.onDeviceNeeded)
            // These are not the end of it.
            vm.apply(.capturing(screen: true, microphone: false))
            vm.apply(.configChanged(config: config(.onDevice)))
            vm.apply(.onDevice(setup: ready))
            XCTAssertNotNil(vm.bar.caption, name)
            end(vm)
            XCTAssertNil(vm.bar.caption, name)
        }
    }

    func testAProblemThatComesLaterIsShownFirst() {
        let vm = model(half, config(.onDevice))
        vm.apply(.state(state: .listening))
        vm.apply(.problem(message: "Old", hint: nil))
        vm.apply(.question(text: "Which one?"))
        vm.apply(.onDeviceNeeded)
        XCTAssertEqual(vm.bar.caption?.kind, .listening(.gettingReady), "Before an older problem and the agent's word")
        vm.apply(.problem(message: "New", hint: nil))
        XCTAssertEqual(vm.bar.caption?.text, "New")
        vm.dismissProblem()
        XCTAssertEqual(vm.bar.caption?.kind, .listening(.gettingReady))
        vm.dismissListening()
        XCTAssertEqual(vm.bar.caption?.text, "Which one?")
    }

    // MARK: - VoiceOver

    func testNobodyIsToldOfEachPerCent() {
        let vm = model(absent, config())
        var said: [String] = []
        vm.onAnnounce = { text, _ in said.append(text) }
        vm.apply(.onDeviceNeeded)
        XCTAssertEqual(said, ["Nothing is set up to listen to you. This Mac can do it, with one download of 279 MB."])
        vm.apply(.configChanged(config: config(.onDevice)))
        XCTAssertEqual(said.last, "Getting ready to listen. You can type meanwhile.")
        let before = vm.bar.caption
        for done in stride(from: UInt64(0), to: Self.bytes, by: 20_000_000) {
            vm.apply(.onDevice(setup: .downloading(done: done, bytes: Self.bytes, waiting: done > 200_000_000)))
        }
        XCTAssertEqual(said.count, 2)
        XCTAssertNotEqual(vm.bar.caption?.text, before?.text)
        XCTAssertEqual(vm.bar.caption?.id, before?.id, "It does not come anew either")
        vm.apply(.onDevice(setup: ready))
        XCTAssertEqual(said.last, "FreeSky can listen now. Turn on the microphone and speak.")
        XCTAssertNotEqual(vm.bar.caption?.id, before?.id)
        XCTAssertEqual(said.count, 3)
    }

    func testAnOpenWindowTellsEachStageOnceAndPolitely() {
        let windows: [(String, @MainActor (AppViewModel) -> Void)] = [
            ("settings", { $0.areSettingsOpen = true }), ("setup", { $0.isSetupOpen = true }), ("none", { _ in }),
        ]
        for (name, open) in windows {
            let vm = AppViewModel(core: Core())
            var said: [String] = []
            vm.onAnnounce = { text, isUrgent in
                said.append(text)
                XCTAssertFalse(isUrgent)
            }
            open(vm)
            vm.apply(.onDevice(setup: absent))
            vm.apply(.configChanged(config: config()))
            XCTAssertEqual(said, [], "Nothing has happened yet")
            vm.apply(.configChanged(config: config(.onDevice)))
            for setup in [half, half, noRoom, noRoom, half, ready, ready] { vm.apply(.onDevice(setup: setup)) }
            XCTAssertEqual(said, name == "none" ? [] : [
                "Getting ready to listen.",
                "Listening could not be set up. There is not enough room on this Mac. Free 400 MB, then try again.",
                "Getting ready to listen.", "FreeSky can listen now.",
            ], name)
        }
    }

    func testWhatIsReadyFromBeforeIsNoNews() {
        for isConfigFirst in [true, false] {
            let vm = AppViewModel(core: Core())
            var said: [String] = []
            vm.onAnnounce = { text, _ in said.append(text) }
            // The first setup opens with the first settings.
            vm.onInitialConfigReceived = { _ in vm.isSetupOpen = true }
            let events = [Event.configChanged(config: config(.onDevice)), .onDevice(setup: ready)]
            for event in isConfigFirst ? events : events.reversed() { vm.apply(event) }
            XCTAssertEqual(said, [])
        }
    }

    func testTheSetupSaysWhetherItIsOpen() {
        let vm = AppViewModel(core: Core())
        let controller = FirstRunWindowController(viewModel: vm, tracker: OwnWindowTracker { _ in })
        let window = OutsideWindow()
        window.alphaValue = 0
        controller.newWindow = { window }
        controller.bringForward = { _ in }
        controller.show()
        XCTAssertTrue(vm.isSetupOpen)
        window.close()
        settle()
        XCTAssertFalse(vm.isSetupOpen)
    }
}
