import AppKit
import SwiftUI
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

/// What can be written, chosen and pressed in the settings and in the setup.
@MainActor
final class InputTests: XCTestCase {
    private func connected(_ core: any FreeSkyCore = TelemetryViewTests.RecordingCore()) -> AppViewModel {
        let vm = AppViewModel(core: core)
        var config = vm.config
        config.providers = [Provider(id: "chatgpt", style: .openai, baseUrl: "https://api.openai.com/v1", account: .chatgpt)]
        config.agent = ModelRef(provider: "chatgpt", model: DemoCore.models[1].id)
        vm.apply(.configChanged(config: config))
        return vm
    }

    private func allow(_ permissions: [Permission], in vm: AppViewModel) {
        for permission in permissions { vm.apply(.permission(permission: permission, status: .granted)) }
    }

    private func press(_ button: String, in window: NSWindow) throws {
        let found = elements(.button, in: window.contentView).first { $0.value(forKey: "accessibilityLabel") as? String == button }
        _ = try XCTUnwrap(found, button).perform(NSSelectorFromString("accessibilityPerformPress"))
        settle()
    }

    private func pressReturn(in window: NSWindow) throws {
        window.sendEvent(try XCTUnwrap(NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
            windowNumber: window.windowNumber, context: nil, characters: "\r", charactersIgnoringModifiers: "\r",
            isARepeat: false, keyCode: 36
        )))
        settle()
    }

    private func isEnabled(_ button: String, in window: NSWindow) -> Bool? {
        elements(.button, in: window.contentView).first { $0.value(forKey: "accessibilityLabel") as? String == button }
            .flatMap { ($0.value(forKey: "accessibilityEnabled") as? NSNumber)?.boolValue }
    }

    // MARK: The setup

    func testTheSetupEndsWithOneButtonThatOpensFreeSky() throws {
        let vm = connected()
        allow([.screenCapture, .accessibility], in: vm)
        var finished = 0
        try withVoiceOver {
            let window = show(FirstRunView(viewModel: vm, initialStep: .done) { finished += 1 })
            defer { window.orderOut(nil) }
            let texts = told(.staticText, "accessibilityValue", in: window)
            XCTAssertTrue(texts.contains("Everything is set up"))
            for example in Strings.FirstRun.examples {
                XCTAssertTrue(texts.contains("\u{201C}\(example)\u{201D}"), "They are only to read: \(texts)")
            }
            XCTAssertEqual(told(.button, "accessibilityLabel", in: window).filter { !$0.isEmpty }, ["Back", "Start"])
            XCTAssertNil(all(NSTextField.self, in: window.contentView).first(where: \.isEditable))
            try press("Start", in: window)
        }
        XCTAssertEqual(finished, 1)
        XCTAssertTrue(vm.config.general.onboarded)
    }

    func testTheSetupSaysWhatIsMissingAndLeadsThere() throws {
        let vm = AppViewModel(core: TelemetryViewTests.RecordingCore())
        allow([.screenCapture], in: vm)
        try withVoiceOver {
            let window = show(FirstRunView(viewModel: vm, initialStep: .done))
            defer { window.orderOut(nil) }
            let texts = { self.told(.staticText, "accessibilityValue", in: window) }
            XCTAssertTrue(texts().contains("Almost set up"), "\(texts())")
            XCTAssertEqual(isEnabled("Start", in: window), true, "Nobody is held here")
            XCTAssertEqual(isEnabled("Connect: No AI is connected", in: window), true)
            XCTAssertEqual(isEnabled("Allow: Accessibility is not allowed yet", in: window), true)
            XCTAssertNil(isEnabled("Allow: Screen Recording is not allowed yet", in: window))
            // It may be seen to while somebody reads this.
            allow([.accessibility], in: vm)
            settle()
            XCTAssertNil(isEnabled("Allow: Accessibility is not allowed yet", in: window))
            try press("Connect: No AI is connected", in: window)
            XCTAssertTrue(texts().contains("Connect an AI"), "\(texts())")
            vm.apply(.configChanged(config: connected().config))
            settle()
            XCTAssertTrue(texts().contains("Your AI is connected"), "\(texts())")
            try press("Continue", in: window)
            try press("Continue", in: window)
            XCTAssertTrue(texts().contains("Everything is set up"), "\(texts())")
        }
    }

    /// Return is quickly pressed, and must not pass over what is missing.
    func testReturnLeadsToWhatIsMissingAndOnlyThenEndsTheSetup() throws {
        let vm = AppViewModel(core: TelemetryViewTests.RecordingCore())
        allow([.screenCapture], in: vm)
        var finished = 0
        try withVoiceOver {
            let window = show(FirstRunView(viewModel: vm, initialStep: .done) { finished += 1 })
            defer { window.orderOut(nil) }
            let texts = { self.told(.staticText, "accessibilityValue", in: window) }
            XCTAssertTrue(texts().contains("Almost set up"), "\(texts())")
            try pressReturn(in: window)
            XCTAssertTrue(texts().contains("Connect an AI"), "The first that is missing: \(texts())")
            XCTAssertEqual(finished, 0)
            XCTAssertFalse(vm.config.general.onboarded)

            // Now only the other one is missing.
            vm.apply(.configChanged(config: connected().config))
            settle()
            try pressReturn(in: window)
            XCTAssertTrue(texts().contains(Strings.FirstRun.permissionsHeading), "\(texts())")
            try press("Skip for Now", in: window)
            XCTAssertTrue(texts().contains("Almost set up"), "\(texts())")
            try pressReturn(in: window)
            XCTAssertTrue(texts().contains(Strings.FirstRun.permissionsHeading), "\(texts())")
            XCTAssertEqual(finished, 0)

            allow([.accessibility], in: vm)
            settle()
            try pressReturn(in: window)
            XCTAssertTrue(texts().contains("Everything is set up"), "\(texts())")
            XCTAssertEqual(finished, 0)
            try pressReturn(in: window)
        }
        XCTAssertEqual(finished, 1)
        XCTAssertTrue(vm.config.general.onboarded)
    }

    /// Usage data waits for the end of the setup, because it can only be chosen there.
    func testOnlyASetupThatWasSeenToItsEndIsOverWhenItIsClosed() throws {
        for goesOn in [false, true] {
            let vm = connected()
            allow([.screenCapture, .accessibility], in: vm)
            let controller = FirstRunWindowController(viewModel: vm, tracker: OwnWindowTracker { _ in })
            let window = OutsideWindow()
            controller.newWindow = { window }
            controller.bringForward = { window in
                window.alphaValue = 0
                window.setFrameOrigin(NSPoint(x: -6000, y: -6000))
                window.orderFrontRegardless()
            }
            controller.show()
            settle()
            XCTAssertTrue(vm.isSetupOpen)
            if goesOn { try withVoiceOver { try press("Continue", in: window) } }
            window.close()
            settle()
            XCTAssertFalse(vm.isSetupOpen)
            XCTAssertEqual(vm.config.general.onboarded, goesOn)
        }
    }

    func testWhatFreeSkyNeedsIsNotPassedByWithoutNoticing() {
        let vm = connected()
        withVoiceOver {
            let window = show(FirstRunView(viewModel: vm, initialStep: .permissions))
            defer { window.orderOut(nil) }
            XCTAssertEqual(isEnabled("Continue", in: window), false)
            XCTAssertEqual(isEnabled("Skip for Now", in: window), true)
            allow([.screenCapture, .accessibility], in: vm)
            settle()
            XCTAssertEqual(isEnabled("Continue", in: window), true, "The microphone is up to the owner")
            XCTAssertNil(isEnabled("Skip for Now", in: window))
        }
    }

    // MARK: Fields

    func testANumberCanBeWrittenAndStaysWithinItsBounds() throws {
        let vm = connected()
        let window = show(TaskSettingsView(viewModel: vm).formStyle(.grouped).frame(width: 600, height: 700))
        defer { window.orderOut(nil) }
        let field = try XCTUnwrap(all(NSTextField.self, in: window.contentView).first(where: \.isEditable))
        for (written, kept) in [("250", 250), ("9000", 500), ("9000", 500), ("1", 5)] as [(String, UInt32)] {
            XCTAssertTrue(window.makeFirstResponder(field))
            settle()
            let editor = try XCTUnwrap(field.currentEditor() as? NSTextView)
            editor.selectAll(nil)
            // One key after the other: the first digit alone may be out of bounds.
            for key in written {
                editor.insertText(String(key), replacementRange: editor.selectedRange())
                settle()
            }
            window.makeFirstResponder(nil)
            settle()
            XCTAssertEqual(vm.config.control.maxTurns, kept)
            XCTAssertEqual(field.stringValue, "\(kept)", "It shows what counts")
        }
    }

    /// Nobody presses Return before they close a window.
    func testANumberCountsWhenTheWindowIsClosed() throws {
        let vm = connected()
        vm.selectedSettingsSection = .tasks
        let (controller, window) = try open(vm)
        defer { window().orderOut(nil) }
        for (written, kept) in [("250", 250), ("9000", 500), ("abc", 500), ("1", 5)] as [(String, UInt32)] {
            let old = "\(vm.config.control.maxTurns)"
            let field = try XCTUnwrap(all(NSTextField.self, in: window().contentView).first {
                $0.isEditable && $0.stringValue == old
            }, "No field with \(old)")
            XCTAssertTrue(window().makeFirstResponder(field))
            settle()
            let editor = try XCTUnwrap(field.currentEditor() as? NSTextView)
            editor.selectAll(nil)
            // One key after the other: the first digit alone may be out of bounds.
            for key in written {
                editor.insertText(String(key), replacementRange: editor.selectedRange())
                settle()
            }
            XCTAssertEqual("\(vm.config.control.maxTurns)", old, "It is still being written")
            window().close()
            settle()
            XCTAssertFalse(vm.areSettingsOpen)
            XCTAssertEqual(vm.config.control.maxTurns, kept, written)
            controller.show()
            settle()
            XCTAssertEqual(field.stringValue, "\(kept)", "It shows what counts")
        }
    }

    func testATaskThatBeginsEndsTheWritingOfANumber() throws {
        let vm = connected()
        vm.selectedSettingsSection = .tasks
        let (_, window) = try open(vm)
        defer { window().orderOut(nil) }
        let field = try XCTUnwrap(all(NSTextField.self, in: window().contentView).first { $0.isEditable && $0.stringValue == "100" })
        XCTAssertTrue(window().makeFirstResponder(field))
        settle()
        let editor = try XCTUnwrap(field.currentEditor() as? NSTextView)
        editor.selectAll(nil)
        editor.insertText("250", replacementRange: editor.selectedRange())
        settle()
        vm.apply(.state(state: .executing))
        settle()
        XCTAssertFalse(field.isEnabled)
        XCTAssertEqual(vm.config.control.maxTurns, 100, "Nothing is changed during a task")
        XCTAssertEqual(field.stringValue, "100", "It shows what counts")
    }

    func testAFieldInTheSheetKeepsItsNameAndGetsTheKeyboardBack() throws {
        let vm = AppViewModel(core: TelemetryViewTests.RecordingCore())
        let window = show(ConnectSheet(viewModel: vm, request: ConnectRequest(.server)))
        defer { window.orderOut(nil) }
        let address = try field(Strings.Connect.addressPrompt, in: window)
        try write("nowhere:8080", into: address, of: window)
        let texts = { self.all(NSTextField.self, in: window.contentView).map(\.stringValue) }
        withVoiceOver {
            // To see. VoiceOver has the names from the fields themselves.
            let named = elements(.textField, in: window.contentView).compactMap { $0.value(forKey: "accessibilityLabel") as? String }
            XCTAssertTrue(named.contains(Strings.Connect.address), "\(named)")
        }
        XCTAssertTrue(texts().contains("nowhere:8080"))

        vm.apply(.connecting(step: .checking))
        settle()
        XCTAssertFalse(address.isEnabled)
        window.makeFirstResponder(nil)
        vm.apply(.connecting(step: .failed(message: "Nothing answers at this address.", hint: nil)))
        settle()
        settle()
        XCTAssertTrue(address.isEnabled)
        XCTAssertNotNil(address.currentEditor(), "What has to be corrected has the keyboard")
    }

    func testWhatWasWrittenIsKeptWhenTheSettingsAreClosed() throws {
        let core = TelemetryViewTests.RecordingCore()
        let vm = connected(core)
        vm.apply(.memory(entries: [MemoryEntry(id: 7, text: "Uses Firefox")]))
        vm.selectedSettingsSection = .instructions
        let (_, window) = try open(vm)
        defer { window().orderOut(nil) }
        let editor = try XCTUnwrap(all(NSTextView.self, in: window().contentView).first(where: \.isEditable))
        XCTAssertTrue(window().makeFirstResponder(editor))
        editor.insertText("Use ISO dates", replacementRange: editor.selectedRange())
        // At once, before it would have been saved by itself.
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        vm.areSettingsOpen = false
        settle()
        XCTAssertEqual(vm.config.general.customInstructions, "Use ISO dates")

        vm.areSettingsOpen = true
        vm.selectedSettingsSection = .memory
        settle()
        let entry = try XCTUnwrap(all(NSTextField.self, in: window().contentView).first { $0.stringValue == "Uses Firefox" })
        // Coming to it chooses all of it.
        try write("Uses Firefox for work", into: entry, of: window())
        vm.areSettingsOpen = false
        settle()
        XCTAssertTrue(core.commands.contains(.saveMemory(id: 7, text: "Uses Firefox for work")), "\(core.commands)")
    }

    func testAnEmptiedEntryComesBackAndARemovedOneCanBeBroughtBack() throws {
        let core = TelemetryViewTests.RecordingCore()
        let vm = connected(core)
        vm.apply(.memory(entries: [MemoryEntry(id: 7, text: "Uses Firefox", learned: true)]))
        vm.selectedSettingsSection = .memory
        let (_, window) = try open(vm)
        defer { window().orderOut(nil) }
        let entry = try XCTUnwrap(all(NSTextField.self, in: window().contentView).first { $0.stringValue == "Uses Firefox" })
        XCTAssertTrue(window().makeFirstResponder(entry))
        settle()
        let editor = try XCTUnwrap(entry.currentEditor() as? NSTextView)
        editor.selectAll(nil)
        editor.delete(nil)
        window().makeFirstResponder(nil)
        settle()
        XCTAssertFalse(core.commands.contains(.removeMemory(id: 7)), "The button is for that")
        XCTAssertEqual(entry.stringValue, "Uses Firefox")

        try withVoiceOver { try press("Remove: Uses Firefox", in: window()) }
        XCTAssertEqual(core.commands.last, .removeMemory(id: 7))
        window().undoManager?.undo()
        XCTAssertEqual(core.commands.last, .saveMemory(id: nil, text: "Uses Firefox", learned: true), "As it was")

        let before = vm.config.privacy.excludedApps
        vm.selectedSettingsSection = .privacy
        settle()
        let first = try XCTUnwrap(before.first)
        try withVoiceOver { try press("Remove \(AppCatalog.entry(for: first).displayName)", in: window()) }
        XCTAssertFalse(vm.config.privacy.excludedApps.contains(first))
        window().undoManager?.undo()
        settle()
        XCTAssertEqual(vm.config.privacy.excludedApps, before, "Where it was")

        // Neither after everything was forgotten, nor the next time.
        try withVoiceOver { try press("Remove \(AppCatalog.entry(for: first).displayName)", in: window()) }
        XCTAssertEqual(window().undoManager?.canUndo, true)
        vm.areSettingsOpen = false
        settle()
        XCTAssertEqual(window().undoManager?.canUndo, false)
    }

    func testAKeyCanBeLookedAt() throws {
        let vm = AppViewModel(core: TelemetryViewTests.RecordingCore())
        let window = show(ConnectSheet(viewModel: vm, request: ConnectRequest(.claude)))
        defer { window.orderOut(nil) }
        try write("sk-1", into: field(Strings.Connect.keyPrompt, in: window), of: window)
        XCTAssertTrue(try field(Strings.Connect.keyPrompt, in: window) is NSSecureTextField)
        try withVoiceOver {
            try press("Show the key", in: window)
            XCTAssertFalse(try field(Strings.Connect.keyPrompt, in: window) is NSSecureTextField)
            XCTAssertEqual(try field(Strings.Connect.keyPrompt, in: window).stringValue, "sk-1")
            try press("Hide the key", in: window)
            XCTAssertTrue(try field(Strings.Connect.keyPrompt, in: window) is NSSecureTextField)
        }
    }

    func testWhatIsLockedCanBeUnlockedThere() throws {
        let core = TelemetryViewTests.RecordingCore()
        let vm = connected(core)
        vm.apply(.state(state: .executing))
        try withVoiceOver {
            let window = show(SafetySettingsView(viewModel: vm).formStyle(.grouped).frame(width: 600, height: 700))
            defer { window.orderOut(nil) }
            XCTAssertEqual(isEnabled("Stop", in: window), true)
            let others = elements(.popUpButton, in: window.contentView) + elements(.checkBox, in: window.contentView)
            XCTAssertEqual(others.count, 8)
            for other in others {
                XCTAssertEqual((other.value(forKey: "accessibilityEnabled") as? NSNumber)?.boolValue, false, "Only Stop")
            }
            try press("Stop", in: window)
            XCTAssertEqual(core.commands.filter { $0 == .stop }.count, 1, "\(core.commands)")

            // And with the pointer.
            let stop = try XCTUnwrap(elements(.button, in: window.contentView).first {
                $0.value(forKey: "accessibilityLabel") as? String == "Stop"
            })
            let place = try XCTUnwrap(stop.value(forKey: "accessibilityFrame") as? NSValue).rectValue
            try click(window, at: window.convertPoint(fromScreen: NSPoint(x: place.midX, y: place.midY)))
            XCTAssertEqual(core.commands.filter { $0 == .stop }.count, 2, "\(core.commands)")
        }
    }

    func testNobodyIsAskedToTalkToAMicrophoneThatIsOff() {
        let vm = AppViewModel(core: TelemetryViewTests.RecordingCore())
        // What is typed during a question does not answer it: it starts anew with a correction.
        for state in [SessionState.executing, .awaitingConfirmation] {
            vm.apply(.state(state: state))
            for (isOn, hint) in [(false, "Type a correction"), (true, Strings.Bar.talk)] {
                vm.apply(.capturing(screen: true, microphone: isOn))
                XCTAssertEqual(vm.bar.hint, hint)
            }
        }
    }

    // MARK: Buttons

    /// The light under the pointer was once as low as the line of text, and so was what took a click.
    func testARowThatIsAButtonIsOneAllOver() throws {
        var pressed: [Int] = []
        let window = show(List {
            ForEach(0..<3) { row in RowButton { pressed.append(row) } label: { Text(verbatim: "Row") } }
        }.listStyle(.inset).frame(width: 300, height: 160))
        defer { window.orderOut(nil) }
        let content = try XCTUnwrap(window.contentView)
        let lights = all(PointerArea.Area.self, in: content).map { $0.convert($0.bounds, to: nil) }.sorted { $0.minY > $1.minY }
        XCTAssertEqual(lights.count, 3)
        for (row, light) in lights.enumerated() {
            XCTAssertGreaterThanOrEqual(light.height, 26)
            XCTAssertGreaterThan(light.width, 240)
            for y in [light.minY + 1, light.midY, light.maxY - 1] {
                for x in [light.minX + 2, light.maxX - 2] {
                    pressed = []
                    ButtonAreaTests.click(at: CGPoint(x: x, y: y), in: window)
                    XCTAssertEqual(pressed, [row], "\(x), \(y)")
                }
            }
        }
        XCTAssertLessThan(lights[0].minY - lights[1].maxY, 3, "No gap where a click falls through")
    }
}
