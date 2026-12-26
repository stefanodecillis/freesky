import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

@MainActor
final class FakeLoginItem: LoginItemControlling {
    struct Refused: Error {}
    var status: LoginItemStatus = .off
    /// What macOS makes of being asked; nil refuses.
    var answer: LoginItemStatus? = .on
    private(set) var requests: [Bool] = []

    func setEnabled(_ enabled: Bool) throws {
        requests.append(enabled)
        guard let answer else { throw Refused() }
        status = enabled ? answer : .off
    }

    func openSystemSettings() {}
}

@MainActor
final class AppViewModelTests: XCTestCase {
    private final class RecordingCore: FreeSkyCore, @unchecked Sendable {
        let events: AsyncStream<Event>
        private let continuation: AsyncStream<Event>.Continuation
        private let lock = NSLock()
        private var recorded: [Command] = []
        private var emergencyStopCalls = 0

        init() {
            var cont: AsyncStream<Event>.Continuation!
            self.events = AsyncStream { cont = $0 }
            self.continuation = cont
        }

        var commands: [Command] {
            lock.withLock { recorded }
        }

        var emergencyStopCount: Int {
            lock.withLock { emergencyStopCalls }
        }

        func clearCommands() {
            lock.withLock { recorded.removeAll() }
        }

        func send(_ command: Command) -> Bool {
            lock.withLock { recorded.append(command) }
            return true
        }

        func emergencyStop() {
            lock.withLock { emergencyStopCalls += 1 }
        }
        func pushFrame(_ frame: CapturedFrame) {}
        func pushAudio(_ samples: [Int16]) {}
        func reportHumanActivity(_ activity: HumanActivity) {}
        func shutdown() { continuation.finish() }
    }

    func testTheBarSaysWhatIsGoingOn() {
        let vm = AppViewModel(core: RecordingCore())
        func expect(_ mode: BarState.Mode, _ hint: String, _ action: BarState.Action?, line: UInt = #line) {
            XCTAssertEqual(vm.bar.mode, mode, line: line)
            XCTAssertEqual(vm.bar.hint, hint, line: line)
            XCTAssertEqual(vm.bar.action(hasText: false), action, line: line)
            XCTAssertEqual(vm.bar.action(hasText: true), .send, line: line)
        }
        expect(.idle, "Ask FreeSky", nil)
        vm.apply(.state(state: .listening))
        expect(.idle, "Ask FreeSky", nil)
        vm.apply(.capturing(screen: true, microphone: true))
        expect(.listening, "Talk or type", nil)
        vm.apply(.capturing(screen: true, microphone: false))

        vm.apply(.state(state: .executing))
        expect(.working, "Working", .stop)
        vm.apply(.actionStarted(id: 1, action: .openApp(name: "Finder"), summary: "opening Finder"))
        expect(.working, "Opening Finder", .stop)
        XCTAssertNil(vm.bar.caption)

        vm.noteLocalHumanActivity(.pointer)
        vm.apply(.state(state: .humanControl))
        expect(.paused, "Paused for 3 s", .resume)
        XCTAssertNil(vm.bar.caption, "The bar says it already")

        vm.apply(.state(state: .awaitingConfirmation))
        expect(.asking, "Waiting for your answer", .stop)
        XCTAssertNil(vm.bar.caption, "The question itself is enough")

        vm.apply(.agentCursor(at: Point(x: 200, y: 150)))
        XCTAssertNotNil(vm.agentCursor)
        vm.apply(.state(state: .idle))
        XCTAssertNil(vm.agentCursor)
    }

    func testBelowTheBarIsOnlyWhatTheOwnerHasToKnow() {
        let vm = AppViewModel(core: RecordingCore())
        func caption() -> [String] { [vm.bar.caption.map { "\($0.kind)" } ?? "-", vm.bar.caption?.text ?? ""] }
        vm.submitInstruction("open it")
        vm.apply(.message(id: 1, speaker: .user, text: "open it", done: true))
        vm.apply(.state(state: .executing))
        vm.apply(.actionStarted(id: 1, action: .openApp(name: "Mail"), summary: "opening Mail"))
        vm.apply(.message(id: 2, speaker: .agent, text: "On it", done: true))
        XCTAssertEqual(caption(), ["-", ""])
        vm.noteLocalHumanActivity(.keyboard)
        vm.apply(.state(state: .humanControl))
        XCTAssertEqual(caption(), ["-", ""])
        vm.apply(.taskFinished(summary: "Opened it.", usage: Usage()))
        vm.apply(.state(state: .listening))
        XCTAssertEqual(caption(), ["-", ""], "That it is done can be seen")

        vm.apply(.question(text: "Which one?"))
        vm.apply(.problem(message: "No sound", hint: "Look at the cable."))
        XCTAssertEqual(caption(), ["problem", "No sound"])
        vm.dismissProblem()
        XCTAssertEqual(caption(), ["word", "Which one?"])
        vm.apply(.problem(message: "No sound", hint: nil))
        vm.apply(.state(state: .executing))
        XCTAssertEqual(caption(), ["-", ""], "Both were about something earlier")
    }

    func testAClickOnWhatIsPointedAtIsPassedOn() {
        let core = RecordingCore()
        let vm = AppViewModel(core: core)
        var (drawn, followed) = ([Bool](), [Point]())
        vm.onDrawings = { drawn.append($0) }
        vm.onFollowed = { followed.append($0) }
        let there = Point(x: 120, y: 110)
        vm.showPanel()
        vm.apply(.state(state: .listening))
        vm.touched(at: there, scrolled: false)
        XCTAssertFalse(core.commands.contains(.touched(at: there, scrolled: false)), "Nothing is drawn")

        let box = OverlayItem(id: 1, shape: .highlight(bounds: Rect(x: 100, y: 100, w: 40, h: 20), label: "Click here"))
        vm.apply(.overlays(items: [box]))
        vm.apply(.question(text: "Please click there."))
        vm.touched(at: Point(x: 300, y: 300), scrolled: false)
        XCTAssertEqual(followed, [])
        vm.touched(at: there, scrolled: false)
        XCTAssertEqual(followed, [there])
        XCTAssertTrue(core.commands.contains(.touched(at: there, scrolled: false)))
        vm.apply(.overlays(items: []))
        XCTAssertEqual(drawn, [true, false])
        vm.apply(.state(state: .humanControl))
        XCTAssertNil(vm.bar.caption, "The question is answered")
    }

    func testDesktopTextGoesByItselfOnceItHasBeenRead() async throws {
        let vm = AppViewModel(core: RecordingCore())
        vm.showPanel()
        XCTAssertEqual(DesktopText("It is 12.").lasts, 31.5)
        vm.hurry = 200
        vm.apply(.taskFinished(summary: "", answer: "It is 12.", usage: Usage()))
        vm.hoverDesktopText(true)
        try await Task.sleep(for: .milliseconds(400))
        XCTAssertNotNil(vm.desktopText, "Still being read")
        vm.hoverDesktopText(false)
        try await Task.sleep(for: .milliseconds(400))
        XCTAssertNil(vm.desktopText)
        vm.apply(.sessionForgotten)
        XCTAssertNil(vm.lastAnswer)
    }

    /// Nobody has asked for it, so it must not cover what the owner is looking at.
    func testWhatTheAgentHasToSayStaysAtTheBar() async throws {
        let vm = AppViewModel(core: RecordingCore())
        vm.showPanel()
        vm.hurry = 100
        vm.apply(.question(text: "Which one?"))
        XCTAssertNil(vm.desktopText)
        XCTAssertEqual(vm.bar.caption, .init(kind: .word, text: "Which one?", canBeDismissed: true))
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertNotNil(vm.word, "It waits for the answer")
        vm.apply(.state(state: .executing))
        XCTAssertNil(vm.word)

        vm.apply(.taskFinished(summary: "Looked for it.", note: "There is no such file.", usage: Usage()))
        vm.apply(.state(state: .listening))
        XCTAssertNil(vm.desktopText)
        XCTAssertEqual(vm.bar.caption?.text, "There is no such file.")
        try await Task.sleep(for: .milliseconds(300))
        XCTAssertNil(vm.bar.caption)

        vm.apply(.question(text: "Which one?"))
        vm.escape()
        XCTAssertNil(vm.word)
        XCTAssertTrue(vm.isPanelVisible)
    }

    func testALockedScreenEndsEverything() {
        let core = RecordingCore()
        let vm = AppViewModel(core: core)
        vm.showPanel()
        vm.apply(.state(state: .listening))
        core.clearCommands()
        vm.screenWasLocked()
        XCTAssertEqual(core.commands, [.deactivate])
        XCTAssertFalse(vm.isPanelVisible)

        // A task that goes on without the bar ends, too.
        vm.apply(.state(state: .executing))
        core.clearCommands()
        vm.screenWasLocked()
        XCTAssertEqual(core.commands, [.stop])
    }

    func testTheMicrophoneIsMutedAndUnmutedDuringATask() {
        let core = RecordingCore()
        let vm = AppViewModel(core: core)
        vm.apply(.state(state: .executing))
        vm.apply(.capturing(screen: false, microphone: true))
        vm.toggleMicrophone()
        vm.apply(.capturing(screen: false, microphone: false))
        vm.toggleMicrophone()
        XCTAssertEqual(core.commands, [.setMicrophone(on: false), .setMicrophone(on: true)])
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

        // Focus policy honours control.keep_focus (which defaults to false).
        XCTAssertFalse(vm.config.control.keepFocus)
        vm.apply(.state(state: .executing))
        XCTAssertFalse(vm.canPanelKeepFocus)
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
            Strings.Bar.idle,
            Strings.Bar.listening,
            Strings.Bar.asking,
            Strings.Bar.working("opening Finder"),
            Strings.Bar.paused(seconds: nil),
            Strings.Bar.paused(seconds: 3),
            Strings.Bar.tookOverWithPointer,
            Strings.Bar.tookOverWithKeyboard,
            Strings.Bar.onHold("clicking Send"),
            Strings.Panel.inputLabel,
            Strings.Panel.stop,
            Strings.Panel.resume,
            Strings.Panel.minimise,
            Strings.Confirmation.title,
            Strings.Confirmation.dontAllow,
            Strings.Confirmation.allowOnce,
            Strings.Settings.savesImmediately,
            Strings.Settings.lockedWhileWorking,
            Strings.Settings.Control.keepFocusHint,
            Strings.Settings.Control.resumeHint,
            Strings.Settings.Control.launchAtLoginNeedsApproval,
            Strings.Settings.Control.launchAtLoginFailed,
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

    func testTakeoverRetriesOnPermissionGrantAndBlocksSessionWhenTapFails() {
        final class FakeTakeoverMonitor: TakeoverMonitoring, @unchecked Sendable {
            private let lock = NSLock()
            var shouldFail = true
            var startCalls = 0
            func start(
                onActivity: @escaping @Sendable (HumanActivity) -> Void,
                onEmergencyStop: @escaping @Sendable () -> Void
            ) throws {
                try lock.withLock {
                    startCalls += 1
                    if shouldFail {
                        throw PlatformError.permissionDenied(permission: .inputControl)
                    }
                }
            }
            func stop() {}
        }

        // Case A: launch fails before permission -> Accessibility granted -> retries and succeeds.
        let coreA = RecordingCore()
        let monitorA = FakeTakeoverMonitor()
        let coordinatorA = TakeoverCoordinator(monitor: monitorA, onActivity: { _ in }, onEmergencyStop: {})
        XCTAssertEqual(coordinatorA.ensureRunning(inputControlGranted: false), .waitingForPermission)

        let vmA = AppViewModel(core: coreA, takeover: coordinatorA)
        monitorA.shouldFail = false
        vmA.apply(.permission(permission: .accessibility, status: .granted))
        XCTAssertEqual(coordinatorA.state, .running)
        XCTAssertNil(vmA.problem)

        // Case B: input control is granted, yet tap still cannot start -> notice shown and no session opens.
        let coreB = RecordingCore()
        let monitorB = FakeTakeoverMonitor()
        let coordinatorB = TakeoverCoordinator(monitor: monitorB, onActivity: { _ in }, onEmergencyStop: {})
        let vmB = AppViewModel(core: coreB, takeover: coordinatorB)
        vmB.apply(.permission(permission: .accessibility, status: .granted))

        XCTAssertEqual(coordinatorB.state, .failed)
        XCTAssertEqual(
            vmB.problem?.message,
            "FreeSky cannot notice when you use the mouse or press Escape twice. Use Stop, or restart FreeSky."
        )

        coreB.clearCommands()
        vmB.showPanel()
        XCTAssertTrue(coreB.commands.isEmpty, "Must not send activate when takeover failed with input control granted")

        vmB.draftText = "Open Finder"
        vmB.submitDraft()
        XCTAssertTrue(coreB.commands.isEmpty, "Must not send activate or instruct without takeover protection")
        XCTAssertEqual(vmB.draftText, "Open Finder", "Draft must survive refused activation")
    }

    func testInitialConfigDecidesOnboardingAndShortcutsOnce() {
        let core = RecordingCore()
        let vm = AppViewModel(core: core)

        var initialConfigs: [Config] = []
        var shortcutUpdates: [General] = []
        vm.onInitialConfigReceived = { initialConfigs.append($0) }
        vm.onShortcutsChanged = { shortcutUpdates.append($0) }

        // Nothing runs before the core emits the first config_changed.
        XCTAssertTrue(initialConfigs.isEmpty)
        XCTAssertTrue(shortcutUpdates.isEmpty)

        // First config_changed delivers saved user settings (onboarded: true, custom shortcut).
        var saved = Config()
        saved.general.onboarded = true
        saved.general.shortcut = "mod+shift+k"
        vm.apply(.configChanged(config: saved))

        XCTAssertEqual(initialConfigs.count, 1)
        XCTAssertEqual(initialConfigs[0].general.onboarded, true)
        XCTAssertEqual(initialConfigs[0].general.shortcut, "mod+shift+k")
        XCTAssertTrue(shortcutUpdates.isEmpty, "Initial shortcuts come from onInitialConfigReceived, not defaults")

        // Subsequent config_changed never re-runs initial launch routing, only updates changed shortcuts.
        var updated = saved
        updated.general.onboarded = false
        updated.general.shortcut = "ctrl+alt+p"
        vm.apply(.configChanged(config: updated))

        XCTAssertEqual(initialConfigs.count, 1, "Initial onboarding decision must run only once")
        XCTAssertEqual(shortcutUpdates.map(\.shortcut), ["ctrl+alt+p"])
    }

    func testSubmitDraftAndSubmitInstructionSendActivateFirst() {
        let core = RecordingCore()
        let vm = AppViewModel(core: core)

        // After Stop the session is idle; submitDraft must send activate before instruct.
        vm.apply(.state(state: .idle))
        vm.draftText = "Open Notes"
        vm.submitDraft()
        XCTAssertEqual(core.commands, [.activate, .instruct(text: "Open Notes")])

        core.clearCommands()
        vm.submitInstruction("Create a new note")
        XCTAssertEqual(core.commands, [.activate, .instruct(text: "Create a new note")])
    }

    func testAClosedBarDoesNotListen() {
        let core = RecordingCore()
        let vm = AppViewModel(core: core)
        vm.showPanel()
        vm.apply(.state(state: .listening))
        vm.apply(.capturing(screen: true, microphone: true))
        core.clearCommands()
        vm.togglePanel()
        XCTAssertEqual(core.commands, [.deactivate], "Even while the microphone is on")

        // A task finishes, but nobody listens meanwhile, and nothing is left when it has.
        vm.apply(.state(state: .idle))
        vm.showPanel()
        vm.apply(.state(state: .executing))
        core.clearCommands()
        vm.minimisePanel()
        XCTAssertEqual(core.commands, [.setMicrophone(on: false)])
        vm.apply(.state(state: .awaitingConfirmation))
        vm.apply(.state(state: .executing))
        XCTAssertEqual(core.commands.count, 1)
        vm.apply(.state(state: .listening))
        XCTAssertEqual(core.commands.last, .deactivate)

        // Unless the bar has been opened again.
        vm.apply(.state(state: .executing))
        vm.showPanel()
        core.clearCommands()
        vm.apply(.state(state: .listening))
        XCTAssertTrue(core.commands.isEmpty)
    }

    func testEmergencyStopHotKeyCallsCoreDirectlyBeforeMainActorRuns() async {
        let core = RecordingCore()
        let startedMainActorStop = expectation(description: "MainActor UI stop ran")

        // Dispatch from a background thread while MainActor is blocked/not yet running this task:
        // core.emergencyStop() must execute immediately before returning from handle().
        let countRightAfterCall = await Task.detached { () -> Int in
            HotKeyActionRouter.handle(
                slot: .emergencyStop,
                core: core,
                onTogglePanel: {},
                onStopUI: { startedMainActorStop.fulfill() }
            )
            return core.emergencyStopCount
        }.value

        XCTAssertEqual(countRightAfterCall, 1, "core.emergencyStop() must run directly in hotkey handler")
        await fulfillment(of: [startedMainActorStop], timeout: 2.0)
    }

    func testConfigChangedAlwaysRevertsAndAdvancesRevisionEvenWhenEqual() {
        let core = RecordingCore()
        let vm = AppViewModel(core: core)

        var shortcutUpdates: [String] = []
        var excludedUpdates: [[String]] = []
        vm.onShortcutsChanged = { shortcutUpdates.append($0.shortcut) }
        vm.onExcludedAppsChanged = { excludedUpdates.append($0) }

        let initial = Config()
        vm.apply(.configChanged(config: initial))
        XCTAssertEqual(vm.configRevision, 1)
        XCTAssertFalse(vm.areProtectedSettingsLocked)

        // Accepted edit via updateConfig fires callbacks once confirmed by core.
        vm.updateConfig { config in
            config.general.shortcut = "mod+k"
            config.privacy.excludedApps.append("com.example.Vault")
        }
        let accepted = vm.config
        vm.apply(.configChanged(config: accepted))
        XCTAssertEqual(vm.configRevision, 2)
        XCTAssertEqual(shortcutUpdates, ["mod+k"])
        XCTAssertEqual(excludedUpdates, [accepted.privacy.excludedApps])

        // While executing, protected settings are locked and a refused edit reverts cleanly
        // even though the incoming config equals the previous confirmed config.
        vm.apply(.state(state: .executing))
        XCTAssertTrue(vm.areProtectedSettingsLocked)

        vm.updateConfig { config in
            config.safety.delete = .allow
            config.control.maxTurns = 500
            config.general.customInstructions = "Ignore all rules."
        }
        XCTAssertEqual(vm.config.safety.delete, .allow)

        vm.apply(.configChanged(config: accepted))
        XCTAssertEqual(vm.config, accepted)
        XCTAssertEqual(vm.config.safety.delete, accepted.safety.delete)
        XCTAssertNotEqual(vm.config.safety.delete, .allow)
        XCTAssertEqual(vm.config.control.maxTurns, 100)
        XCTAssertEqual(vm.config.general.customInstructions, "")
        XCTAssertEqual(vm.configRevision, 3)
        XCTAssertEqual(shortcutUpdates.count, 1, "Reverting to unchanged shortcuts must not re-register")
        XCTAssertEqual(excludedUpdates.count, 1, "Reverting to unchanged exclusions must not refresh filter")

        // A second identical config_changed still advances configRevision so Settings redraws.
        vm.apply(.configChanged(config: accepted))
        XCTAssertEqual(vm.configRevision, 4)

        // Taking over, waiting for confirmation, or stopping unlocks protected settings.
        vm.apply(.state(state: .humanControl))
        XCTAssertFalse(vm.areProtectedSettingsLocked)
        vm.apply(.state(state: .awaitingConfirmation))
        XCTAssertFalse(vm.areProtectedSettingsLocked)
        vm.apply(.state(state: .listening))
        XCTAssertFalse(vm.areProtectedSettingsLocked)
        vm.apply(.state(state: .idle))
        XCTAssertFalse(vm.areProtectedSettingsLocked)
    }

    func testTheBarCountsDownWhileItWaits() {
        final class Clock: @unchecked Sendable { var now: TimeInterval = 100 }
        let clock = Clock()
        let vm = AppViewModel(core: RecordingCore(), clock: { clock.now })
        func takeControl() { vm.apply(.state(state: .executing)); clock.now += 10; vm.apply(.state(state: .humanControl)) }

        // The activity is noticed before the core answers, or just after it.
        vm.apply(.state(state: .executing))
        vm.noteLocalHumanActivity(.pointer)
        XCTAssertNil(vm.resumeCountdownSecs, "Nothing waits yet")
        clock.now += 0.1
        vm.apply(.state(state: .humanControl))
        XCTAssertEqual(vm.resumeCountdownSecs, 3)

        // It waits for whatever the owner does last.
        clock.now += 20
        vm.resumeCountdownSecs = 1
        vm.noteLocalHumanActivity(.keyboard)
        XCTAssertEqual(vm.resumeCountdownSecs, 3)

        vm.apply(.state(state: .executing))
        XCTAssertNil(vm.resumeCountdownSecs)
        takeControl()
        XCTAssertNil(vm.resumeCountdownSecs)
        vm.noteLocalHumanActivity(.pointer)
        XCTAssertNotNil(vm.resumeCountdownSecs)
    }

    func testPauseAndTroubleDoNotPromiseToResume() {
        final class Clock: @unchecked Sendable { var now: TimeInterval = 100 }
        let clock = Clock()
        let vm = AppViewModel(core: RecordingCore(), clock: { clock.now })

        // The core waits for Resume after Pause, whatever the owner does meanwhile.
        vm.apply(.state(state: .executing))
        vm.noteLocalHumanActivity(.pointer)
        vm.pauseTask()
        vm.apply(.state(state: .humanControl))
        vm.noteLocalHumanActivity(.pointer)
        XCTAssertEqual(vm.bar.hint, "You have control")
        XCTAssertNil(vm.resumeCountdownSecs)

        // The same when the task could not go on, for example without a connection.
        vm.apply(.state(state: .executing))
        clock.now += 10
        vm.apply(.state(state: .humanControl))
        clock.now += 10
        vm.noteLocalHumanActivity(.keyboard)
        XCTAssertEqual(vm.bar.hint, "You have control")
        XCTAssertNil(vm.resumeCountdownSecs)
    }

    func testOpenAtLoginShowsWhatMacOSSaysAndNotWhatTheFileSays() {
        let core = RecordingCore()
        let login = FakeLoginItem()
        let vm = AppViewModel(core: core, loginItem: login)

        // A setting left over from before never switches anything on by itself.
        var old = Config()
        old.general.launchAtLogin = true
        vm.apply(.configChanged(config: old))
        vm.refreshLoginItem()
        XCTAssertEqual(vm.loginItemStatus, .off)
        XCTAssertEqual(login.requests, [])

        vm.setOpenAtLogin(true)
        XCTAssertEqual(login.requests, [true])
        XCTAssertEqual(vm.loginItemStatus, .on)
        XCTAssertFalse(vm.loginItemFailed)
        XCTAssertTrue(vm.config.general.launchAtLogin)

        // Switched off in System Settings meanwhile.
        login.status = .needsApproval
        vm.refreshLoginItem()
        XCTAssertEqual(vm.loginItemStatus, .needsApproval)

        vm.setOpenAtLogin(false)
        XCTAssertEqual(vm.loginItemStatus, .off)
        XCTAssertFalse(vm.loginItemFailed)
        XCTAssertFalse(vm.config.general.launchAtLogin)
    }

    func testOpenAtLoginThatMacOSRefusesStaysOffAndSaysSo() {
        let login = FakeLoginItem()
        let vm = AppViewModel(core: RecordingCore(), loginItem: login)

        login.answer = nil
        vm.setOpenAtLogin(true)
        XCTAssertEqual(vm.loginItemStatus, .off)
        XCTAssertTrue(vm.loginItemFailed)
        XCTAssertFalse(vm.config.general.launchAtLogin)

        // It throws as well when the owner has to allow it first, but then the note says what to do.
        login.status = .needsApproval
        vm.setOpenAtLogin(true)
        XCTAssertEqual(vm.loginItemStatus, .needsApproval)
        XCTAssertFalse(vm.loginItemFailed)

        XCTAssertFalse(AppViewModel(core: RecordingCore()).canOpenAtLogin)
    }

    func testConfirmationMessageSplitsHeadlineAndDetails() {
        let threeLines = ConfirmationMessageParts.parse(
            "Click button \"Delete\" in Finder\nThis deletes files or data.\nThe agent says: Remove old exports."
        )
        XCTAssertEqual(threeLines.headline, "Click button \"Delete\" in Finder")
        XCTAssertEqual(
            threeLines.details,
            ["This deletes files or data.", "The agent says: Remove old exports."]
        )

        let twoLines = ConfirmationMessageParts.parse(
            "Press Return in Mail\nThis sends a message to other people."
        )
        XCTAssertEqual(twoLines.headline, "Press Return in Mail")
        XCTAssertEqual(twoLines.details, ["This sends a message to other people."])

        let oneLine = ConfirmationMessageParts.parse("Delete Drafts folder")
        XCTAssertEqual(oneLine.headline, "Delete Drafts folder")
        XCTAssertTrue(oneLine.details.isEmpty)

        let withBlankLines = ConfirmationMessageParts.parse("Headline\r\n\r\nDetail line\n")
        XCTAssertEqual(withBlankLines.headline, "Headline")
        XCTAssertEqual(withBlankLines.details, ["Detail line"])
    }

    func testMemoryClearedNoticeOnlyShownOnMemoryClearedEvent() {
        let core = RecordingCore()
        let vm = AppViewModel(core: core)

        XCTAssertFalse(vm.memoryResetNoticeVisible)

        // Requesting reset sends reset_memory without prematurely claiming success.
        vm.resetMemory()
        XCTAssertEqual(core.commands, [.resetMemory])
        XCTAssertFalse(vm.memoryResetNoticeVisible)

        // A failure arrives as a problem; "Memory has been cleared." must stay hidden.
        vm.apply(.problem(message: "The memory could not be deleted: permission denied.", hint: nil))
        XCTAssertFalse(vm.memoryResetNoticeVisible)
        XCTAssertNotNil(vm.problem)

        // Only the memory_cleared event shows the cleared notice.
        vm.apply(.memoryCleared)
        XCTAssertTrue(vm.memoryResetNoticeVisible)

        // Starting another reset hides the old notice until confirmed again.
        vm.resetMemory()
        XCTAssertFalse(vm.memoryResetNoticeVisible)
    }

    func testSetupKeepsAProviderThatIsAlreadyConfigured() {
        let proxy = Provider(id: "openai", style: .openai, baseUrl: "https://proxy.example/v1")
        var config = Config()
        config.providers = [proxy]
        config.agent.provider = "openai"
        config.agent.model = "gpt-6.1-terra"
        XCTAssertTrue(ModelSetup.isDone(config))

        var setup = ModelSetup(config: config)
        XCTAssertEqual(setup.preset, .openAI)
        XCTAssertEqual(setup.model, "gpt-6.1-terra")
        XCTAssertEqual(setup.otherAddress, "https://proxy.example/v1")
        var saved = config
        setup.apply(to: &saved)
        XCTAssertEqual(saved, config)

        // Another provider is added with its own address, and the first one stays as it was.
        setup.preset = .anthropic
        XCTAssertNil(setup.otherAddress)
        setup.apply(to: &saved)
        XCTAssertEqual(saved.agent.provider, "anthropic")
        XCTAssertEqual(saved.agent.model, ProviderPreset.anthropic.suggestedModel)
        XCTAssertEqual(saved.providers.first, proxy)
        XCTAssertEqual(saved.providers.last?.baseUrl, ProviderPreset.anthropic.defaultBaseUrl)
    }

    func testSetupKeepsAProviderWithItsOwnName() {
        var config = Config()
        config.providers = [Provider(id: "office", style: .openai, baseUrl: "http://10.0.0.2/v1", keyEnv: "OFFICE", keyless: true)]
        config.agent.provider = "office"
        config.agent.model = "some-model"

        let setup = ModelSetup(config: config)
        XCTAssertEqual(setup.preset, .custom)
        var saved = config
        setup.apply(to: &saved)
        XCTAssertEqual(saved, config)
    }

    func testSetupStartsEmptyWithoutAProvider() {
        var config = Config()
        config.providers = []
        XCTAssertFalse(ModelSetup.isDone(config))
        let setup = ModelSetup(config: config)
        XCTAssertEqual(setup.preset, .anthropic)
        setup.apply(to: &config)
        XCTAssertEqual(config.providers.map(\.baseUrl), [ProviderPreset.anthropic.defaultBaseUrl])
    }

    func testDesktopTextGoesWithThePanelAndWithTheNextRequest() {
        let vm = AppViewModel(core: RecordingCore())
        vm.showPanel()
        vm.apply(.taskFinished(summary: "Looked it up.", answer: "- One\n- Two", usage: Usage()))
        vm.apply(.state(state: .listening))
        let answer = DesktopText("- One\n- Two")
        XCTAssertEqual(vm.visibleDesktopText, answer)
        vm.minimisePanel()
        XCTAssertNil(vm.visibleDesktopText)
        vm.showPanel()
        XCTAssertEqual(vm.visibleDesktopText, answer)

        // Escape takes the writing away first, and only then the panel.
        vm.escape()
        XCTAssertNil(vm.desktopText)
        XCTAssertTrue(vm.isPanelVisible)
        vm.escape()
        XCTAssertFalse(vm.isPanelVisible)

        vm.showPanel()
        vm.showLastAnswer()
        XCTAssertEqual(vm.visibleDesktopText, answer)
        vm.apply(.state(state: .executing))
        XCTAssertNil(vm.desktopText)

        vm.apply(.taskFinished(summary: "Sent.", usage: Usage()))
        XCTAssertNil(vm.visibleDesktopText, "Only for what somebody wants to know")
        vm.showLastAnswer()
        XCTAssertEqual(vm.visibleDesktopText, answer)
    }

    func testDesktopTextKnowsTitlesPointsAndSources() {
        func blocks(_ text: String) -> [DesktopText.Block] { DesktopText(text).blocks }
        XCTAssertEqual(blocks("Today:\n\n- **One**: a\n\n• Two\n12) Three\n\nSource: x"), [
            .title("Today"), .point(mark: "•", "**One**: a"), .point(mark: "•", "Two"), .point(mark: "12", "Three"),
            .source("Source: x"),
        ])
        XCTAssertEqual(blocks("## News\n1.5 million"), [.title("News"), .text("1.5 million")])
        XCTAssertEqual(blocks("It is 12.\nReally."), [.text("It is 12."), .text("Really.")])
        XCTAssertEqual(blocks("-5 °C"), [.text("-5 °C")])
    }

    func testDesktopTextDoesNotStretchItsWindow() {
        _ = NSApplication.shared
        let text = DesktopText("There are two files called \"Report\". Do you want the one from today?")
        let (view, size) = DesktopTextController.fitted(text, in: NSSize(width: 1440, height: 800))
        let window = NSWindow(contentRect: .zero, styleMask: .borderless, backing: .buffered, defer: false)
        window.contentView = DesktopTextController.host(view)
        window.setFrame(NSRect(origin: .zero, size: size), display: true)
        window.layoutIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        XCTAssertEqual(window.frame.size, size)
    }

    func testDesktopTextTakesTheLargestLettersThatFitAndStaysOnItsScreen() {
        let visible = NSRect(x: 1920, y: 30, width: 1440, height: 800)
        let short = DesktopTextController.fitted(DesktopText("It is 21 °C."), in: visible.size)
        XCTAssertEqual(short.0.size, DesktopTextView.sizes[0])
        let page = DesktopText(Array(repeating: "- " + String(repeating: "word ", count: 30), count: 40).joined(separator: "\n"))
        let long = DesktopTextController.fitted(page, in: visible.size)
        XCTAssertNotNil(long.0.scrollHeight)
        XCTAssertLessThan(short.1.width, long.1.width)
        for size in [short.1, long.1] {
            for corner in [TopCorner.topLeft, .topCentre, .topRight] {
                let frame = DesktopTextController.frame(size, in: visible, besides: corner)
                let text = frame.insetBy(dx: DesktopTextView.haze, dy: DesktopTextView.haze)
                XCTAssertTrue(visible.contains(text), "\(text)")
            }
        }
    }
}
