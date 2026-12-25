import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

@MainActor
final class AppViewModelTests: XCTestCase {
    private final class RecordingCore: FreeSkyCore, @unchecked Sendable {
        let events: AsyncStream<Event>
        private let continuation: AsyncStream<Event>.Continuation
        private let lock = NSLock()
        private var recorded: [Command] = []

        init() {
            var cont: AsyncStream<Event>.Continuation!
            self.events = AsyncStream { cont = $0 }
            self.continuation = cont
        }

        var commands: [Command] {
            lock.withLock { recorded }
        }

        func send(_ command: Command) -> Bool {
            lock.withLock { recorded.append(command) }
            return true
        }

        func emergencyStop() {}
        func pushFrame(_ frame: CapturedFrame) {}
        func pushAudio(_ samples: [Int16]) {}
        func reportHumanActivity(_ activity: HumanActivity) {}
        func shutdown() { continuation.finish() }
    }

    func testViewStateUpdatedByEventsAndStatusLines() {
        let core = RecordingCore()
        let vm = AppViewModel(core: core)

        vm.apply(.state(state: .listening))
        XCTAssertEqual(vm.statusLine, "Listening")
        XCTAssertFalse(vm.isTaskRunning)

        vm.apply(.state(state: .executing))
        vm.apply(.actionStarted(id: 1, action: .openApp(name: "Finder"), summary: "opening Finder"))
        XCTAssertEqual(vm.statusLine, "Working: opening Finder")
        XCTAssertNil(vm.heldActionLine)
        XCTAssertTrue(vm.isTaskRunning)

        // When user takes over, status line never says "Working" and heldActionLine names what is on hold.
        vm.apply(.state(state: .humanControl))
        XCTAssertEqual(vm.statusLine.replacingOccurrences(of: "\u{00A0}", with: " "), "You have control, resuming in 3 s")
        XCTAssertFalse(vm.statusLine.contains("Working"))
        XCTAssertEqual(vm.heldActionLine, "On hold: opening Finder")
        XCTAssertTrue(vm.isTaskRunning)

        // When confirmation is open, status line never says "Working".
        vm.apply(.state(state: .awaitingConfirmation))
        XCTAssertEqual(vm.statusLine, "Waiting for your answer")
        XCTAssertFalse(vm.statusLine.contains("Working"))
        XCTAssertEqual(vm.heldActionLine, "On hold: opening Finder")
        XCTAssertTrue(vm.isTaskRunning)

        // Latest request, latest reply, and older messages behind Earlier.
        vm.apply(.message(id: 1, speaker: .user, text: "First request", done: true))
        vm.apply(.message(id: 2, speaker: .agent, text: "First reply", done: true))
        vm.apply(.message(id: 3, speaker: .user, text: "Second request", done: true))
        vm.apply(.message(id: 4, speaker: .agent, text: "Second reply", done: false))
        vm.apply(.message(id: 4, speaker: .agent, text: "Second reply updated", done: true))

        XCTAssertEqual(vm.latestUserRequest?.text, "Second request")
        XCTAssertEqual(vm.latestAgentReply?.text, "Second reply updated")
        XCTAssertEqual(vm.earlierMessages.map(\.text), ["First request", "First reply"])

        // Agent cursor clears when returning to idle.
        vm.apply(.agentCursor(at: Point(x: 200, y: 150)))
        XCTAssertNotNil(vm.agentCursor)
        vm.apply(.state(state: .idle))
        XCTAssertNil(vm.agentCursor)
    }

    func testDraftSurvivesMinimiseAndStopAndFocusHonoursKeepFocus() {
        let core = RecordingCore()
        let vm = AppViewModel(core: core)

        vm.showPanel()
        vm.draftText = "Move the invoice to"
        vm.minimisePanel()
        XCTAssertEqual(vm.draftText, "Move the invoice to")

        vm.showPanel()
        vm.apply(.state(state: .executing))
        vm.stopTask()
        XCTAssertEqual(vm.draftText, "Move the invoice to")

        // Focus policy honours control.keep_focus.
        vm.apply(.state(state: .executing))
        vm.config.control.keepFocus = true
        XCTAssertTrue(vm.canPanelKeepFocus)
        vm.config.control.keepFocus = false
        XCTAssertFalse(vm.canPanelKeepFocus)
        vm.apply(.state(state: .listening))
        XCTAssertTrue(vm.canPanelKeepFocus)

        // Submitting clears draft and sends Instruct.
        vm.submitDraft()
        XCTAssertEqual(vm.draftText, "")
        XCTAssertTrue(core.commands.contains(.instruct(text: "Move the invoice to")))
    }

    func testConfirmation400msInputGuard() {
        let core = RecordingCore()
        final class FakeClock: @unchecked Sendable {
            private let lock = NSLock()
            private var value: TimeInterval = 100.0
            var now: TimeInterval {
                get { lock.withLock { value } }
                set { lock.withLock { value = newValue } }
            }
        }
        let clock = FakeClock()
        let vm = AppViewModel(core: core, clock: { clock.now })

        vm.apply(.confirmationNeeded(id: 42, message: "Delete Drafts folder", risk: .delete))
        XCTAssertNotNil(vm.pendingConfirmation)

        // Immediate and 399 ms inputs must be ignored.
        XCTAssertFalse(vm.answerConfirmation(approve: true, now: 100.000))
        XCTAssertFalse(vm.answerConfirmation(approve: false, now: 100.399))
        XCTAssertTrue(core.commands.isEmpty)

        // At 400 ms and later, input is accepted.
        XCTAssertTrue(vm.answerConfirmation(approve: false, now: 100.400))
        XCTAssertEqual(core.commands, [.answer(id: 42, approve: false)])

        XCTAssertTrue(vm.answerConfirmation(approve: true, now: 100.500))
        XCTAssertEqual(core.commands.last, .answer(id: 42, approve: true))

        vm.apply(.confirmationClosed(id: 42))
        XCTAssertNil(vm.pendingConfirmation)
    }

    func testPresetsMatchRustPresetsContract() {
        XCTAssertEqual(
            ProviderPreset.allCases.map(\.id),
            ["openai", "anthropic", "gemini", "openrouter", "ollama", "lmstudio", "custom"]
        )
        XCTAssertEqual(ProviderPreset.openAI.suggestedModels, ["gpt-6.1-terra", "gpt-6-luna", "gpt-6.3-astra"])
        XCTAssertEqual(ProviderPreset.openAI.liveModels, ["gpt-realtime-2.1", "gpt-realtime-2.1-mini"])
        XCTAssertEqual(ProviderPreset.openAI.transcriptionModels, ["gpt-4o-mini-transcribe", "whisper-1"])
        XCTAssertEqual(ProviderPreset.anthropic.suggestedModels, ["claude-haiku-5-5", "claude-sonnet-5-6", "claude-opus-5-6"])
        XCTAssertEqual(ProviderPreset.gemini.suggestedModels, ["gemini-3.5-flash-lite", "gemini-3.8-flash", "gemini-4-neon"])
        XCTAssertEqual(ProviderPreset.gemini.liveModels, ["gemini-live-1", "gemini-4-live"])
        XCTAssertEqual(ProviderPreset.ollama.suggestedModels, ["qwen3-vl", "qwen2.5vl"])
        XCTAssertEqual(ProviderPreset.lmStudio.suggestedModels, ["qwen3-vl", "qwen2.5-vl"])
        XCTAssertEqual(ProviderPreset.displayName(for: "anthropic"), "Anthropic")
        XCTAssertEqual(ProviderPreset.displayName(for: "gemini"), "Google Gemini")
        XCTAssertEqual(ProviderPreset.displayName(for: "lmstudio"), "LM Studio")
        XCTAssertEqual(ProviderPreset.displayName(for: "my-proxy"), "my-proxy")

        // macOS default excluded apps match crates/freesky-api/src/config.rs and resolve friendly names.
        XCTAssertEqual(
            Privacy.defaultExcludedApps,
            ["com.1password.1password", "com.apple.Passwords", "com.bitwarden.desktop", "org.keepassxc.keepassxc"]
        )
        XCTAssertEqual(AppCatalog.entry(for: "com.1password.1password", resolveSystemMetadata: false).displayName, "1Password")
        XCTAssertEqual(AppCatalog.entry(for: "com.apple.Passwords", resolveSystemMetadata: false).displayName, "Passwords")
        XCTAssertEqual(AppCatalog.entry(for: "org.keepassxc.keepassxc", resolveSystemMetadata: false).displayName, "KeePassXC")
    }

    func testUITextHasNoExclamationMarksEmojiOrExtraConfirmationClaims() {
        let sampleStrings: [String] = [
            Strings.appName,
            Strings.Status.ready,
            Strings.Status.listening,
            Strings.Status.working,
            Strings.Status.workingOn("opening Finder"),
            Strings.Status.humanControl,
            Strings.Status.humanControlResuming(seconds: 3),
            Strings.Status.waitingForAnswer,
            Strings.Status.onHold("clicking Send"),
            Strings.Panel.inputPlaceholder,
            Strings.Panel.stop,
            Strings.Panel.resume,
            Strings.Panel.minimise,
            Strings.Confirmation.title,
            Strings.Confirmation.dontAllow,
            Strings.Confirmation.allowOnce,
            Strings.Settings.savesImmediately,
            Strings.Settings.Privacy.localOnlyNote,
            Strings.Settings.Shortcuts.doubleEscapeNote,
            Strings.FirstRun.modelSubtitle,
            Strings.FirstRun.permissionsSubtitle,
            Strings.FirstRun.firstTaskSubtitle,
        ] + Risk.allCases.map(Strings.Confirmation.explanationLine)
          + ActionSpeed.allCases.map(Strings.Settings.Control.actionSpeedHint)

        for text in sampleStrings {
            XCTAssertFalse(text.contains("!"), "Unexpected exclamation mark in: \(text)")
            for scalar in text.unicodeScalars {
                XCTAssertFalse(
                    scalar.properties.isEmojiPresentation,
                    "Unexpected emoji in: \(text)"
                )
            }
        }

        // Confirmation explanation lines only name the category and where to configure it.
        for risk in Risk.allCases {
            let line = Strings.Confirmation.explanationLine(risk)
            XCTAssertFalse(line.lowercased().contains("permanently"))
            XCTAssertTrue(line.hasPrefix("Counts as "))
            XCTAssertTrue(line.hasSuffix("You decide this in Settings, Safety."))
        }
    }
}
