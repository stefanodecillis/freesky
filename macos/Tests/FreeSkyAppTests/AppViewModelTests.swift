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

    func testTheBarOnlyAsksForWordsAndShowsWhatCanBeDone() {
        let vm = AppViewModel(core: RecordingCore())
        func expect(_ mode: BarState.Mode, _ hint: String, _ action: BarState.Action?, withText: BarState.Action, line: UInt = #line) {
            XCTAssertEqual(vm.bar.mode, mode, line: line)
            XCTAssertEqual(vm.bar.hint, hint, line: line)
            XCTAssertEqual(vm.bar.action(hasText: false), action, line: line)
            XCTAssertEqual(vm.bar.action(hasText: true), withText, line: line)
        }
        expect(.idle, "Ask FreeSky", nil, withText: .send)
        vm.apply(.state(state: .listening))
        expect(.idle, "Ask FreeSky", nil, withText: .send)
        vm.apply(.capturing(screen: true, microphone: true))
        expect(.listening, "Talk or type", nil, withText: .send)
        XCTAssertTrue(vm.showsMeter)
        vm.apply(.hearing(hearing: .speech))
        expect(.listening, "Listening", nil, withText: .send)
        vm.apply(.hearing(hearing: .understanding))
        expect(.listening, "One moment", nil, withText: .send)
        vm.apply(.capturing(screen: true, microphone: false))
        XCTAssertTrue(vm.showsMeter, "What was said before muting still counts")
        vm.apply(.hearing(hearing: .nothing))
        XCTAssertFalse(vm.showsMeter)

        vm.apply(.state(state: .executing))
        // No step has a label.
        vm.apply(.actionStarted(id: 1, action: .wait(ms: 500), summary: "Wait"))
        // Return sends a correction. The button stops, whatever has been typed.
        expect(.working, "Type a correction", .stop, withText: .stop)
        XCTAssertNil(vm.bar.caption)

        vm.apply(.state(state: .humanControl))
        expect(.paused, "Paused", .resume, withText: .send)
        XCTAssertNil(vm.bar.caption)

        vm.apply(.state(state: .awaitingConfirmation))
        expect(.asking, "Type a correction", .stop, withText: .stop)
        XCTAssertNil(vm.bar.caption, "The question itself is enough")

        vm.apply(.agentCursor(at: Point(x: 200, y: 150)))
        XCTAssertNotNil(vm.agentCursor)
        vm.apply(.state(state: .idle))
        XCTAssertNil(vm.agentCursor)
    }

    func testOnlyASharedPointerNeedsTheSettingForTakingOver() {
        let vm = AppViewModel(core: RecordingCore())
        XCTAssertFalse(vm.pausesForTheOwner)
        for ownKeyboard in [true, false] {
            vm.apply(.capabilities(capabilities: Capabilities(
                desktop: "macOS", detectsTakeover: true, globalEscape: true, hidesOwnWindows: true,
                excludesApps: true, overlays: true, ownKeyboard: ownKeyboard
            )))
            XCTAssertEqual(vm.pausesForTheOwner, !ownKeyboard)
        }
    }

    func testWhoeverClicksIntoTheBarCanTypeWhileTheAgentWorks() {
        let core = RecordingCore()
        let vm = AppViewModel(core: core)
        var wanted = 0
        vm.onKeyboardWanted = { wanted += 1 }
        vm.startTyping()
        XCTAssertFalse(vm.isTyping, "Between tasks the bar has the keyboard anyway")

        vm.apply(.state(state: .executing))
        XCTAssertFalse(vm.canPanelKeepFocus)
        vm.startTyping()
        vm.startTyping()
        XCTAssertTrue(vm.canPanelKeepFocus)
        XCTAssertEqual(wanted, 1)

        vm.draftText = "the other file"
        vm.submitDraft()
        XCTAssertTrue(core.commands.contains(.instruct(text: "the other file")))
        XCTAssertFalse(vm.canPanelKeepFocus, "The keys go back once it is sent")

        vm.showPanel()
        vm.startTyping()
        vm.escape()
        XCTAssertFalse(vm.isTyping)
        XCTAssertTrue(vm.isPanelVisible, "Escape gives up typing first")

        vm.startTyping()
        vm.apply(.state(state: .listening))
        XCTAssertFalse(vm.isTyping)
    }

    func testASpaceNobodySeesDoesNotKeepTheBarLargeDuringATask() {
        let vm = AppViewModel(core: RecordingCore())
        for nothing in ["", " ", "\u{A0}", "\n", " \n "] {
            vm.draftText = nothing
            vm.apply(.state(state: .listening))
            XCTAssertFalse(vm.isOnlyWorking)
            vm.apply(.state(state: .executing))
            XCTAssertFalse(vm.hasDraft)
            XCTAssertTrue(vm.isOnlyWorking, "\(nothing.debugDescription) is no correction")
        }
        vm.draftText = " no"
        XCTAssertFalse(vm.isOnlyWorking, "A correction that was begun stays in sight")
        vm.draftText = ""
        vm.startTyping()
        XCTAssertFalse(vm.isOnlyWorking, "Whoever has clicked into it needs all of it")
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
        vm.readDesktopText(true)
        try await Task.sleep(for: .milliseconds(400))
        XCTAssertNotNil(vm.desktopText, "Still being read")
        vm.readDesktopText(false)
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
        XCTAssertEqual(vm.bar.caption, .init(kind: .word, text: "Which one?"))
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
        vm.isPanelVisible = true
        vm.apply(.capturing(screen: false, microphone: true))
        vm.toggleMicrophone()
        vm.apply(.capturing(screen: false, microphone: false))
        vm.toggleMicrophone()
        XCTAssertEqual(core.commands, [.setMicrophone(on: false), .setMicrophone(on: true)])
        vm.isPanelVisible = false
        vm.toggleMicrophone()
        XCTAssertEqual(core.commands.count, 2, "A closed bar must not begin to listen")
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

    /// Whoever cannot use a pointer has to be able to say yes, but no stray key may.
    func testAQuestionCanBeAnsweredWithTheKeyboardButNotByAccident() {
        final class Time: @unchecked Sendable { var now: TimeInterval = 100 }
        let (core, time) = (RecordingCore(), Time())
        let vm = AppViewModel(core: core, clock: { time.now })
        var wanted = 0
        vm.onKeyboardWantedForConfirmation = { wanted += 1; vm.confirmationHasKeyboard = true }
        vm.showPanel()
        func ask(_ id: UInt64) {
            vm.apply(.confirmationNeeded(id: id, message: "Delete it", risk: .delete))
            core.clearCommands()
        }
        ask(1)
        XCTAssertEqual(vm.confirmationChoice, .dontAllow)
        vm.togglePanel()
        XCTAssertEqual(wanted, 1)
        XCTAssertTrue(vm.isPanelVisible, "The shortcut has brought the keyboard, and closed nothing")

        for key in [ConfirmationKey.other, .choose, .refuse] { vm.press(key) }
        XCTAssertEqual(vm.confirmationChoice, .dontAllow)
        XCTAssertEqual(core.commands, [], "Within 400 ms nothing counts")
        time.now += 1
        vm.press(.choose)
        XCTAssertEqual(core.commands, [.answer(id: 1, approve: false)], "Return alone refuses")

        ask(2)
        time.now += 1
        vm.press(.other)
        XCTAssertEqual(vm.confirmationChoice, .allowOnce)
        ask(3)
        XCTAssertEqual(vm.confirmationChoice, .dontAllow, "Another question begins anew")
        time.now += 1
        vm.press(.other)
        vm.confirmationHasKeyboard = false
        XCTAssertEqual(vm.confirmationChoice, .dontAllow, "It has lost the keyboard")
        vm.press(.other)
        vm.press(.choose)
        XCTAssertEqual(core.commands, [.answer(id: 3, approve: true)])
        vm.press(.refuse)
        XCTAssertEqual(core.commands.last, .answer(id: 3, approve: false))

        let keys: [UInt16] = [48, 36, 53, 0]
        XCTAssertEqual(keys.map { ConfirmationKey(keyCode: $0) }, [.other, .choose, .refuse, nil], "Letters do nothing")
        vm.apply(.confirmationClosed(id: 3))
        vm.togglePanel()
        XCTAssertFalse(vm.isPanelVisible, "Without a question the shortcut closes the bar")
    }

    func testVoiceOverHearsWhatComesUp() {
        let vm = AppViewModel(core: RecordingCore())
        var said: [String] = []
        vm.onAnnounce = { text, isUrgent in said.append((isUrgent ? "! " : "") + text) }
        vm.showPanel()
        vm.apply(.question(text: "Which one?"))
        vm.apply(.problem(message: "No sound.", hint: "Check it."))
        vm.apply(.taskFinished(summary: "", answer: "**Yes**", usage: Usage()))
        vm.apply(.taskFinished(summary: "", note: "Not all of it.", usage: Usage()))
        vm.apply(.taskFinished(summary: "Sent it.", usage: Usage()))
        vm.apply(.state(state: .executing))
        vm.apply(.state(state: .humanControl))
        vm.apply(.confirmationNeeded(id: 1, message: "Delete it?", risk: .delete))
        XCTAssertEqual(said.dropLast(), [
            "! Which one?", "! No sound. Check it.", "Yes", "! Not all of it.", Strings.Bar.finished, Strings.Bar.paused,
        ])
        XCTAssertTrue(said.last?.hasPrefix("! Delete it?") == true)
    }

    func testWhatWasDoneCanBeLookedUpAndIsNotTold() {
        let vm = AppViewModel(core: RecordingCore())
        vm.showPanel()
        func step(_ id: UInt64, _ summary: String, _ outcome: ActionOutcome?) {
            vm.apply(.actionStarted(id: id, action: .type(text: ""), summary: summary))
            if let outcome { vm.apply(.actionFinished(id: id, outcome: outcome)) }
        }
        XCTAssertNil(vm.lastTask)
        vm.apply(.state(state: .executing))
        step(1, "Open Finder", .done)
        step(2, "Delete a", .refused(message: "no"))
        step(3, "Click", .failed(message: "no"))
        vm.apply(.actionStarted(id: 4, action: .wait(ms: 1), summary: "Wait"))
        vm.apply(.state(state: .humanControl))
        vm.apply(.state(state: .executing))
        vm.apply(.taskFinished(summary: "Sorted the downloads.", usage: Usage()))
        XCTAssertNil(vm.lastTask, "It is not over yet")
        vm.apply(.state(state: .listening))
        XCTAssertEqual(vm.lastTask, ["Sorted the downloads.", "Open Finder", "Delete a (not allowed)", "Click (failed)"])
        XCTAssertNil(vm.bar.caption)

        vm.apply(.state(state: .executing))
        vm.apply(.state(state: .listening))
        XCTAssertEqual(vm.lastTask?.first, "Sorted the downloads.", "A task that did nothing takes nothing away")
        vm.apply(.state(state: .executing))
        vm.apply(.taskFinished(summary: "", answer: "42", usage: Usage()))
        vm.apply(.state(state: .listening))
        XCTAssertTrue(vm.canShowLastAnswer)
        vm.apply(.state(state: .executing))
        XCTAssertFalse(vm.canShowLastAnswer)
        vm.showLastAnswer()
        XCTAssertNil(vm.desktopText, "It would lie over what the agent works on")
        step(5, String(repeating: "x", count: 70), nil)
        vm.apply(.state(state: .idle))
        XCTAssertEqual(vm.lastTask, [Strings.MenuBar.endedEarly, String(repeating: "x", count: 60) + "… (interrupted)"])
        vm.apply(.sessionForgotten)
        XCTAssertNil(vm.lastTask, "It goes with everything else that was said and done")
    }

    func testFilesThatAreDroppedAreWrittenAsPaths() {
        let vm = AppViewModel(core: RecordingCore())
        vm.draftText = "Print "
        vm.add(files: [URL(fileURLWithPath: "/Users/ada/My notes.txt"), URL(string: "https://example.org")!])
        XCTAssertEqual(vm.draftText, "Print \"/Users/ada/My notes.txt\" ")
    }

    func testTheSettingsCanBeSearched() {
        let found = { (words: String) in SettingsSection.allCases.filter { $0.has(words) } }
        XCTAssertEqual(found(" "), SettingsSection.allCases)
        XCTAssertEqual(found("shortcut"), [.general])
        XCTAssertEqual(found("password"), [.safety])
        XCTAssertEqual(found("Add App"), [.privacy])
        XCTAssertTrue(found("microphone").contains(.voice))
        XCTAssertEqual(found("zzz"), [])
    }

    func testUITextHasNoExclamationMarksEmojiOrExtraConfirmationClaims() {
        let sampleStrings: [String] = [
            Strings.appName,
            Strings.Bar.idle,
            Strings.Bar.talk,
            Strings.Bar.paused,
            Strings.Bar.returnSends,
            Strings.Bar.finished,
            Strings.Bar.working,
            Strings.General.animationDetail,
            Strings.Panel.inputLabel,
            Strings.Panel.stop,
            Strings.Panel.resume,
            Strings.Panel.minimise,
            Strings.Confirmation.title,
            Strings.Confirmation.dontAllow,
            Strings.Confirmation.allowOnce,
            Strings.Settings.lockedWhileWorking,
            Strings.Tasks.longDetail,
            Strings.Tasks.takeoverDetail,
            Strings.Tasks.keepFocusDetail,
            Strings.General.openAtLoginNeedsApproval,
            Strings.General.openAtLoginFailed,
            Strings.General.escapeTwice,
            Strings.Safety.intro,
            Strings.Privacy.staysHere,
            Strings.Connect.planInUseDetail,
            Strings.Connect.leaveDetail,
            Strings.Models.otherDetail,
            Strings.FirstRun.aiSubtitle,
            Strings.FirstRun.permissionsSubtitle,
            Strings.Permissions.guide,
            Strings.Permissions.guideDetail(.screenCapture),
            Strings.Permissions.guideDetail(.accessibility),
            Strings.Permissions.guideWithoutPointer,
            Strings.FirstRun.doneSubtitle(nil),
            Strings.FirstRun.doneSubtitle("⌥Space"),
            Strings.FirstRun.almostSubtitle,
            Strings.FirstRun.noAI,
            Strings.FirstRun.notAllowed("Accessibility"),
        ] + Risk.allCases.map(Strings.Confirmation.explanationLine)
          + ActionSpeed.allCases.map(Strings.Tasks.detail)
          + AIService.allCases.flatMap { [Strings.Connect.detail($0), Strings.Connect.explanation($0)] }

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

        updated.general.muteShortcut = "ctrl+alt+m"
        vm.apply(.configChanged(config: updated))
        XCTAssertEqual(shortcutUpdates.map(\.muteShortcut), ["alt+shift+space", "ctrl+alt+m"])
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

        // Closed before `activate` finishes: deactivate as soon as `listening` arrives.
        vm.apply(.state(state: .idle))
        vm.showPanel()
        vm.minimisePanel()
        core.clearCommands()
        vm.apply(.state(state: .listening))
        XCTAssertEqual(core.commands, [.deactivate])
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
                onToggleMicrophone: {},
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

        // A pause, waiting for confirmation, or stopping unlocks protected settings.
        vm.apply(.state(state: .humanControl))
        XCTAssertFalse(vm.areProtectedSettingsLocked)
        vm.apply(.state(state: .awaitingConfirmation))
        XCTAssertFalse(vm.areProtectedSettingsLocked)
        vm.apply(.state(state: .listening))
        XCTAssertFalse(vm.areProtectedSettingsLocked)
        vm.apply(.state(state: .idle))
        XCTAssertFalse(vm.areProtectedSettingsLocked)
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

    func testMemoryShowsWhatTheCoreKeeps() {
        let core = RecordingCore()
        let vm = AppViewModel(core: core)
        let learned = MemoryEntry(id: 1, text: "Uses Helium", learned: true)
        vm.apply(.memory(entries: [learned]))

        vm.saveMemory(id: nil, text: "  Name:\n Ada ")
        vm.saveMemory(id: nil, text: " \n")
        vm.saveMemory(id: 1, text: "Uses Firefox")
        vm.removeMemory(id: 1)
        vm.resetMemory()
        XCTAssertEqual(core.commands, [
            .saveMemory(id: nil, text: "Name: Ada"), .saveMemory(id: 1, text: "Uses Firefox"), .removeMemory(id: 1), .resetMemory,
        ])
        XCTAssertEqual(vm.memory, [learned], "nothing has changed before the core says so")

        // A refused change brings the same once more, and the rows have to take back what was written there.
        let before = vm.memoryRevision
        vm.apply(.memory(entries: [learned], refused: "The memory is full."))
        XCTAssertNotEqual(vm.memoryRevision, before)
        XCTAssertEqual(vm.memoryRefusal, "The memory is full.")
        vm.apply(.memory(entries: []))
        XCTAssertTrue(vm.memory.isEmpty)
        XCTAssertNil(vm.memoryRefusal)
    }

    func testAnEntryIsCutWhereTheCoreWouldRefuseIt() {
        // Two scalars each, as macOS writes accents in file names.
        let long = String(repeating: "e\u{301}", count: 200)
        XCTAssertEqual(MemoryEntry.shortened(long).unicodeScalars.count, MemoryEntry.longest)
        XCTAssertEqual(MemoryEntry.shortened("è"), "è")
        XCTAssertEqual(MemoryEntry.trimmed(" Name:\n  Ada "), "Name: Ada")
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
        vm.apply(.state(state: .listening))
        vm.showLastAnswer()
        XCTAssertEqual(vm.visibleDesktopText, answer)
    }

    /// The same as in `answer.rs`.
    func testAnAnswerIsReadForWhatItIs() {
        func blocks(_ text: String) -> [DesktopText.Block] { DesktopText(text).blocks }
        XCTAssertEqual(blocks("Today:\n\n- **One**: a\n\n• Two\n12) Three\n\nThat is all.\n_Source: x_"), [
            .title("Today"), .point(mark: "•", "**One**: a"), .point(mark: "•", "Two"), .point(mark: "12", "Three"),
            .text("That is all."), .aside("Source: x"),
        ])
        XCTAssertEqual(blocks("## News\n1.5 million"), [.title("News"), .text("1.5 million")])

        // What is no list does not become one.
        XCTAssertEqual(blocks("It is **12:40**."), [.fact("It is **12:40**.")])
        XCTAssertEqual(blocks("-5 °C"), [.fact("-5 °C")])
        XCTAssertEqual(blocks("**Yes**"), [.fact("**Yes**")])
        XCTAssertEqual(blocks("#"), [.fact("#")])
        XCTAssertEqual(blocks("It is 12.\nReally."), [.text("It is 12."), .text("Really.")])
        let sentence = "It is late because the train before it has stopped at a red signal."
        XCTAssertEqual(blocks(sentence), [.text(sentence)])
        XCTAssertEqual(blocks(""), [])

        XCTAssertEqual(blocks("The two plans:\n| Plan | Price |\n|:---|---:|\n| Free | 0 € |\n| Team |\n| Pro | - |\nDone."), [
            .title("The two plans"), .table([["Plan", "Price"], ["Free", "0 €"], ["Team", ""], ["Pro", "-"]]), .text("Done."),
        ])
        XCTAssertEqual(blocks("Run this:\n```sh\nif a; then\n  # b\n\n- c\n```"), [
            .text("Run this:"), .code("if a; then\n  # b\n\n- c"),
        ])
        XCTAssertEqual(blocks("```\n```"), [])
        XCTAssertEqual(blocks("|---|---|"), [.fact("|---|---|")], "Not a table without anything in it")
        XCTAssertEqual(DesktopText("```\nls\n```").toCopy, "ls")
        XCTAssertEqual(DesktopText("Run\n```\nls\n```").toCopy, "Run\n```\nls\n```")
        XCTAssertEqual(
            DesktopText("Plans:\n| Plan | Price |\n|---|---|\n| **Free** | 0 € |\n1. Go there.").spoken,
            "Plans.\nPlan, Price. Free, 0 €.\n1. Go there."
        )
    }

    func testAnAnswerDoesNotStretchItsWindow() {
        _ = NSApplication.shared
        let text = DesktopText("There are two files called \"Report\". Do you want the one from today?")
        let screen = NSRect(x: 0, y: 0, width: 1440, height: 800)
        let (writing, size) = DesktopTextController.fitted(text, in: screen.size)
        for (place, frame) in [
            (DesktopTextController.place(in: screen, besides: .topCentre, drawings: false), screen),
            (.besideDrawings, DesktopTextController.frame(size, in: screen, besides: .topCentre)),
        ] {
            let window = NSWindow(contentRect: .zero, styleMask: .borderless, backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            window.contentView = DesktopTextController.host(DesktopTextView(writing: writing, place: place) {})
            window.setFrame(frame, display: true)
            window.layoutIfNeeded()
            RunLoop.main.run(until: Date().addingTimeInterval(0.1))
            XCTAssertEqual(window.frame.size, frame.size)
        }
    }

    func testAnAnswerTakesTheLargestLettersThatFitAndStaysOnItsScreen() {
        let visible = NSRect(x: 1920, y: 30, width: 1440, height: 800)
        let fact = DesktopTextController.fitted(DesktopText("21 °C"), in: visible.size)
        XCTAssertEqual(fact.0.size, DesktopWriting.sizes[0])
        let sentences = DesktopTextController.fitted(DesktopText("It is late.\nA signal has failed."), in: visible.size)
        XCTAssertEqual(sentences.0.size, DesktopWriting.sizes[2], "What is to be read is not as large as a fact")
        // In one line, although two would fit in larger letters.
        let longer = DesktopTextController.fitted(DesktopText("21 °C in Milan, and dry until Sunday"), in: visible.size)
        XCTAssertLessThan(longer.1.height - 2 * DesktopWriting.reach, 2 * longer.0.size)
        let page = DesktopText(Array(repeating: "- " + String(repeating: "word ", count: 30), count: 40).joined(separator: "\n"))
        let long = DesktopTextController.fitted(page, in: visible.size)
        XCTAssertNotNil(long.0.scrollHeight)
        for size in [fact.1, sentences.1, longer.1, long.1] {
            XCTAssertLessThanOrEqual(size.width, visible.width * 0.72 + 2 * DesktopWriting.reach + 1)
            for corner in [TopCorner.topLeft, .topCentre, .topRight] {
                let frame = DesktopTextController.frame(size, in: visible, besides: corner)
                let text = frame.insetBy(dx: DesktopTextView.haze, dy: DesktopTextView.haze)
                XCTAssertTrue(visible.contains(text), "\(text)")
            }
        }
    }

    /// Half of the room would not be enough for the second column, but the first one needs much less.
    func testALongColumnGetsTheRoomThatAShortOneLeaves() {
        let table = DesktopText("| Plan | Projects |\n|---|---|\n| Free | Three projects a month |")
        let (writing, size) = DesktopTextController.fitted(table, in: NSSize(width: 1440, height: 800))
        XCTAssertEqual(writing.size, DesktopWriting.sizes[2])
        XCTAssertLessThan(size.height - 2 * DesktopWriting.reach, 3 * writing.size, "Two rows of one line")
    }

    func testAClickBesideAnAnswerIsForTheAnswer() {
        _ = NSApplication.shared
        var (closed, beside) = (0, 0)
        let size = CGSize(width: 900, height: 500)
        let (writing, _) = DesktopTextController.fitted(DesktopText("21 °C"), in: size, onClose: { closed += 1 })
        let place = DesktopTextView.Place.wholeScreen(margin: 60, isAtTheRight: false)
        let window = ButtonAreaTests.window(
            size: size, showing: DesktopTextView(writing: writing, place: place) { beside += 1 }
        )
        defer { window.orderOut(nil) }
        ButtonAreaTests.click(at: CGPoint(x: 100, y: 250), in: window)
        XCTAssertEqual(beside, 0, "On the text it is for the text")
        ButtonAreaTests.click(at: CGPoint(x: 880, y: 20), in: window)
        XCTAssertEqual(beside, 1)
        XCTAssertEqual(closed, 0)
    }
}
