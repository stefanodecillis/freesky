import AppKit
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

/// Connecting an AI and choosing models, without a window.
@MainActor
final class ConnectionTests: XCTestCase {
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

    private let claude = Provider(id: "anthropic", style: .anthropic, baseUrl: "https://api.anthropic.com/v1")
    private let proxy = Provider(id: "my-server", style: .auto, baseUrl: "https://my-server.example.org/v1")
    private let plan = Provider(id: "chatgpt", style: .openai, baseUrl: "https://api.openai.com/v1", account: .chatgpt)

    func testAServiceIsKnownByWhereItIsReached() {
        XCTAssertEqual(AIService.of(claude), .claude)
        XCTAssertEqual(AIService.of(plan), .chatGPT)
        XCTAssertEqual(AIService.of(Provider(id: "openai", style: .openai, baseUrl: "https://api.openai.com/v1")), .openAI)
        // Called like one, but at another address.
        let disguised = Provider(id: "gemini", style: .gemini, baseUrl: "https://my-server.example.org:8080/v1beta")
        XCTAssertEqual(AIService.of(disguised), .server)
        XCTAssertEqual([disguised.displayName, disguised.host], ["gemini", "my-server.example.org:8080"])

        let offered = AIService.offered(besides: [claude, proxy])
        XCTAssertFalse(offered.contains(.claude))
        XCTAssertTrue(offered.contains(.server), "There may be more than one")
        XCTAssertEqual(AIService.offered(besides: []).first, .chatGPT)
    }

    func testTheMenuShowsTheBestFirstAndKeepsWhatIsChosen() {
        var config = Config()
        config.providers = [proxy]
        config.agent = ModelRef(provider: "my-server", model: "claude-sonnet-5-6")
        config.live = ModelRef(provider: "my-server", model: "not-in-the-list")
        let lists = ["my-server": ModelList.known(DemoCore.models)]

        let tasks = ModelMenu(.tasks, config: config, lists: lists)
        XCTAssertEqual(tasks.recommended.map(\.name), ["Claude Sonnet 5.6", "GPT-6.1 Terra"])
        XCTAssertEqual(tasks.groups.map(\.title), ["Claude", "GPT", "Gemini"])
        XCTAssertEqual(tasks.groups.first?.choices.map(\.model), ["claude-sonnet-5-6", "claude-opus-5-6"])
        XCTAssertEqual(tasks.chosen?.name, "Claude Sonnet 5.6")
        XCTAssertEqual(ModelMenu(.listening, config: config, lists: lists).recommended.map(\.model), ["gemini-3-flash"])
        XCTAssertEqual(ModelMenu(.voice, config: config, lists: lists).chosen?.name, "not-in-the-list")
        XCTAssertNil(ModelMenu(.listening, config: config, lists: lists).chosen)

        // Before a list has come, and with several providers.
        config.providers.append(claude)
        let waiting = ModelMenu(.tasks, config: config, lists: ["my-server": .loading, "anthropic": .failed("No.")])
        XCTAssertTrue(waiting.isLoading && waiting.groups.isEmpty)
        XCTAssertEqual(waiting.chosen?.name, "claude-sonnet-5-6")
        let both = ModelMenu(.tasks, config: config, lists: lists.merging(["anthropic": .known([DemoCore.models[0]])]) { $1 })
        XCTAssertEqual(both.chosen?.name, "Claude Sonnet 5.6 (my-server)")
        XCTAssertEqual(both.recommended.last?.name, "Claude Sonnet 5.6 (Claude)")
        XCTAssertEqual(Set(both.groups.map(\.id)).count, both.groups.count)
    }

    func testWhoeverCanOnlyTypeIsToldHowToSpeak() {
        var config = Config()
        config.providers = [plan]
        let tasks = ModelInfo(id: "a", name: "A", family: "GPT", purposes: [.tasks], recommended: [.tasks])
        let ear = ModelInfo(id: "e", name: "E", family: "GPT", purposes: [.listening], recommended: [])
        func detail(_ models: [ModelInfo]) -> String {
            ModelMenu(.listening, config: config, lists: ["chatgpt": .known(models)]).detail(.listening)
        }
        XCTAssertEqual(detail([tasks]), Strings.Models.nobodyListens(isOffered: false))
        XCTAssertEqual(detail([tasks, ear]), Strings.Models.nobodyListens(isOffered: true))
        config.transcriber = ModelRef(provider: "chatgpt", model: "e")
        XCTAssertEqual(detail([tasks, ear]), Strings.Models.detail(.listening))
        (config.live, config.transcriber) = (config.transcriber, nil)
        XCTAssertEqual(detail([tasks, ear]), Strings.Models.detail(.listening), "a voice model listens as well")
    }

    func testConnectingOpensTheBrowserAndCanBeGivenUp() {
        let core = Core()
        let vm = AppViewModel(core: core)
        var pages: [URL] = []
        vm.onOpenPage = { pages.append($0) }
        vm.connect(.service("chatgpt", key: nil))
        XCTAssertTrue(vm.isConnecting)
        vm.apply(.connecting(step: .browser(url: "https://auth.example/x")))
        XCTAssertEqual(pages.map(\.absoluteString), ["https://auth.example/x"])
        vm.endConnecting()
        XCTAssertEqual(core.commands, [.connect(to: .service("chatgpt", key: nil)), .cancelConnect])
        XCTAssertNil(vm.connectStep)

        // The browser showed an error, which nobody tells FreeSky. Trying again opens a new page.
        vm.connect(.service("chatgpt", key: nil))
        vm.apply(.connecting(step: .browser(url: "https://auth.example/y")))
        vm.connect(.service("chatgpt", key: nil))
        XCTAssertTrue(vm.isConnecting)
        vm.apply(.connecting(step: .browser(url: "https://auth.example/z")))
        XCTAssertEqual(pages.map(\.lastPathComponent), ["x", "y", "z"])
        XCTAssertEqual(core.commands.count, 4)
        vm.endConnecting()

        // Whoever has read what went wrong has nothing to cancel.
        vm.connect(.server(address: "nowhere", key: nil))
        vm.apply(.connecting(step: .failed(message: "Nothing answers.", hint: nil)))
        XCTAssertFalse(vm.isConnecting)
        vm.endConnecting()
        XCTAssertEqual(core.commands.count, 6)
    }

    /// Only the owner's click opens another page.
    func testTheSheetBeginsOnceAndAgainOnlyWhenAsked() throws {
        func sheet(_ step: ConnectStep?) -> (Core, AppViewModel, NSWindow) {
            let core = Core()
            let vm = AppViewModel(core: core)
            if let step { vm.apply(.connecting(step: step)) }
            return (core, vm, show(ConnectSheet(viewModel: vm, request: ConnectRequest(.chatGPT))))
        }
        let connect = Command.connect(to: .service("chatgpt", key: nil))
        let browser = ConnectStep.browser(url: "https://auth.example")

        let (core, vm, window) = sheet(nil)
        defer { window.orderOut(nil) }
        XCTAssertEqual(core.commands, [connect])
        // Right of the middle, at the bottom. Before there is a page, Cancel is alone in the middle.
        let tryAgain = NSPoint(x: 240, y: 36)
        try click(window, at: tryAgain)
        XCTAssertEqual(core.commands, [connect], "There is nothing to try again yet")
        vm.apply(.connecting(step: browser))
        settle()
        window.setContentSize(try XCTUnwrap(window.contentView).fittingSize)
        settle()
        XCTAssertEqual(core.commands, [connect], "The page alone begins nothing")
        try click(window, at: tryAgain)
        XCTAssertEqual(core.commands, [connect, connect])

        for step in [browser, .done(provider: "chatgpt")] {
            let (core, _, window) = sheet(step)
            defer { window.orderOut(nil) }
            XCTAssertEqual(core.commands, [], "\(step)")
        }
    }

    func testEachProviderIsAskedOnceForItsModels() {
        let core = Core()
        let vm = AppViewModel(core: core)
        var config = Config()
        config.providers = [proxy, claude]
        vm.apply(.configChanged(config: config))
        vm.loadModels()
        vm.loadModels()
        XCTAssertEqual(core.commands, [.listModels(provider: "my-server"), .listModels(provider: "anthropic")])
        vm.apply(.models(provider: "my-server", models: DemoCore.models, error: nil))
        vm.apply(.models(provider: "anthropic", models: [], error: "No key."))
        vm.loadModels()
        XCTAssertEqual(core.commands.count, 2)
        vm.loadModels(again: true)
        XCTAssertEqual(core.commands.last, .listModels(provider: "anthropic"))
        XCTAssertEqual(core.commands.count, 3)

        // The same name at another address is something else.
        config.providers[0].baseUrl = "https://other.example.org/v1"
        vm.apply(.configChanged(config: config))
        XCTAssertNil(vm.modelLists["my-server"])
        XCTAssertNotNil(vm.modelLists["anthropic"])
    }

    func testOnlyWhatIsUsedIsTested() {
        let core = Core()
        let vm = AppViewModel(core: core)
        var config = Config()
        config.providers = [proxy]
        config.agent = ModelRef(provider: "my-server", model: "a")
        config.transcriber = ModelRef(provider: "my-server", model: "b")
        config.live = ModelRef(provider: "my-server", model: "c")
        vm.apply(.configChanged(config: config))
        vm.testChosenModels()
        XCTAssertEqual(core.commands, ["a", "b"].map { .testProvider(provider: "my-server", model: $0) })
    }

    func testAShortcutIsWhatIsPressed() {
        func pressed(_ code: UInt16, _ flags: NSEvent.ModifierFlags, _ characters: String?) -> String? {
            ShortcutSpec.pressed(keyCode: code, modifiers: ShortcutModifiers(flags), characters: characters)?.configString
        }
        XCTAssertEqual(pressed(49, .option, "\u{a0}"), "alt+space")
        XCTAssertEqual(pressed(40, [.command, .shift], "K"), "shift+mod+k")
        XCTAssertEqual(pressed(122, .control, "\u{f704}"), "ctrl+f1")
        XCTAssertNil(pressed(0, [], "a"), "That is typing")
        XCTAssertNil(pressed(0, .shift, "A"))
        XCTAssertNil(pressed(24, .command, "+"))
        XCTAssertNil(pressed(0, .command, ""))
        for spec in ["alt+space", "shift+mod+k", "ctrl+f1"] {
            XCTAssertEqual(ShortcutSpec.parse(spec)?.configString, spec)
        }
    }
}
