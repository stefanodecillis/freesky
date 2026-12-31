import AppKit
import SwiftUI
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

/// The keys go the whole way, from the application to the field. Nothing here cuts, copies or pastes: the
/// clipboard belongs to whoever runs the tests.
@MainActor
final class MainMenuTests: XCTestCase {
    private let layout = SystemKeyboardLayoutProvider()

    override func setUp() async throws {
        _ = NSApplication.shared
        layout.refreshOnMainThread()
        AppDelegate().applicationWillFinishLaunching(Notification(name: NSApplication.willFinishLaunchingNotification))
    }

    override func tearDown() async throws {
        NSApp.mainMenu = nil
    }

    /// As if the window had the keyboard. It must not have it: somebody may be typing in another application.
    private func withKeyboard<Result>(_ window: NSWindow, _ run: () throws -> Result) throws -> Result {
        // Here the application looks for who has the keyboard when it hands over a key ...
        let keyWindow = try XCTUnwrap(class_getInstanceVariable(NSApplication.self, "_keyWindow"))
        object_setIvar(NSApp, keyWindow, window)
        defer { object_setIvar(NSApp, keyWindow, nil) }
        // ... and here when an entry of a menu has no target.
        let getter = try XCTUnwrap(class_getInstanceMethod(NSApplication.self, #selector(getter: NSApplication.keyWindow)))
        let answer: @convention(block) (NSApplication) -> NSWindow? = { _ in window }
        let original = method_setImplementation(getter, imp_implementationWithBlock(answer))
        defer { method_setImplementation(getter, original) }
        return try run()
    }

    /// An event as the keyboard of this Mac makes it. One that is put together by hand goes past the menu.
    private func press(_ key: String, _ modifiers: CGEventFlags = .maskCommand, in window: NSWindow) throws {
        let code = try XCTUnwrap(layout.resolve(keyName: key)).keyCode
        let event = try XCTUnwrap(CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: true))
        event.flags = modifiers
        let pressed = try XCTUnwrap(NSEvent(cgEvent: event))
        try withKeyboard(window) { NSApp.sendEvent(pressed) }
        settle()
    }

    /// Selects everything, takes back what was written, and could paste.
    private func check(_ editor: NSTextView, of window: NSWindow, line: UInt = #line) throws {
        let length = (editor.string as NSString).length
        XCTAssertGreaterThan(length, 0, line: line)
        XCTAssertEqual(editor.selectedRange(), NSRange(location: length, length: 0), line: line)
        try press("a", in: window)
        XCTAssertEqual(editor.selectedRange(), NSRange(location: 0, length: length), line: line)
        try press("z", in: window)
        XCTAssertEqual(editor.string, "", line: line)
        try press("z", [.maskCommand, .maskShift], in: window)
        XCTAssertEqual((editor.string as NSString).length, length, line: line)
        XCTAssertTrue(editor.responds(to: #selector(NSText.paste(_:))), line: line)
        XCTAssertTrue(window.firstResponder === editor, line: line)
    }

    func testTheMenuHasTheKeysForWritingAndNoOthers() throws {
        let menu = try XCTUnwrap(NSApp.mainMenu)
        XCTAssertEqual(menu.items.map { $0.submenu?.items.isEmpty }, [true, false])
        let entries = MainMenu.make().items[1].submenu?.items ?? []
        XCTAssertEqual(entries.map(\.title), ["Undo", "Redo", "Cut", "Copy", "Paste", "Select All"])
        XCTAssertEqual(entries.map(\.keyEquivalent), ["z", "z", "x", "c", "v", "a"])
        XCTAssertEqual(entries.map(\.keyEquivalentModifierMask), [
            .command, [.command, .shift], .command, .command, .command, .command,
        ])
        XCTAssertEqual(entries.compactMap { $0.action.map(NSStringFromSelector) }, [
            "undo:", "redo:", "cut:", "copy:", "paste:", "selectAll:",
        ])
        XCTAssertTrue(entries.allSatisfy { $0.target == nil })
    }

    func testTheKeysReachAnAddressInTheSettings() throws {
        let vm = AppViewModel(core: TelemetryViewTests.RecordingCore())
        vm.selectedSettingsSection = .diagnostics
        let (_, window) = try open(vm)
        defer { window().orderOut(nil) }
        window().setContentSize(CGSize(width: SettingsView.size.width, height: 1450))
        settle()
        try check(write("http://a", into: field(.metrics, in: window()), of: window()), of: window())
    }

    func testTheKeysReachTheFieldForAKey() throws {
        let vm = AppViewModel(core: TelemetryViewTests.RecordingCore())
        let service = try XCTUnwrap(AIService.allCases.first { $0.way == .key })
        let window = show(ConnectSheet(viewModel: vm, request: ConnectRequest(service)))
        defer { window.orderOut(nil) }
        try check(write("a key", into: field(Strings.Connect.keyPrompt, in: window), of: window), of: window)
    }

    private final class Told { var sent = 0, escaped = 0, toggled = 0 }

    private func showBar() throws -> (Told, NSWindow, NSTextView) {
        let told = Told()
        var text = ""
        let bar = InstructionTextField(
            text: Binding { text } set: { text = $0 }, hint: "", showsHint: true, isFocusAllowed: true, onPress: {},
            onSend: { told.sent += 1 }, onEscape: { told.escaped += 1 }, onRead: {}, onFiles: { _ in }, onFilesOver: { _ in }, onToggleVoice: { told.toggled += 1 },
            onDragChanged: {}, onDragEnded: {}
        )
        let panel = FreeSkyNSPanel(
            contentRect: .zero, styleMask: [.nonactivatingPanel, .borderless], backing: .buffered, defer: false
        )
        panel.allowsKeyFocus = false
        let window = show(bar.frame(width: 300), in: panel)
        let editor = try XCTUnwrap(all(NSTextView.self, in: window.contentView).first)
        XCTAssertTrue(window.makeFirstResponder(editor))
        return (told, window, editor)
    }

    func testTheKeysReachTheBarAndItsOwnKeysStillWork() throws {
        let (told, window, editor) = try showBar()
        defer { window.orderOut(nil) }
        editor.insertText("open the notes", replacementRange: editor.selectedRange())
        try check(editor, of: window)

        try press("d", in: window)
        XCTAssertEqual(told.toggled, 1)
        try press("enter", [], in: window)
        XCTAssertEqual(told.sent, 1)
        try press("escape", [], in: window)
        XCTAssertEqual(told.escaped, 1)
        XCTAssertEqual(editor.string, "open the notes")
    }

    /// Return takes what it proposes, and Escape takes it away.
    func testAnInputMethodHasTheKeysWhileItProposesSomething() throws {
        let (told, window, editor) = try showBar()
        defer { window.orderOut(nil) }
        for key in ["enter", "escape"] {
            editor.setMarkedText("にほん", selectedRange: NSRange(location: 3, length: 0), replacementRange: editor.selectedRange())
            settle()
            XCTAssertTrue(editor.hasMarkedText(), key)
            try press(key, [], in: window)
            XCTAssertEqual([told.sent, told.escaped], [0, 0], key)
            editor.unmarkText()
        }
        try press("enter", [], in: window)
        XCTAssertEqual([told.sent, told.escaped], [1, 0])
        try press("escape", [], in: window)
        XCTAssertEqual([told.sent, told.escaped], [1, 1])
    }

    /// Whoever wants one of these keys for FreeSky can have it, and the field they wrote in before does not notice.
    func testAShortcutIsRecordedBeforeTheMenuSeesIt() throws {
        final class Written { var shortcut = "mod+k", text = "" }
        let written = Written()
        let recorder = ShortcutRecorder(
            viewModel: AppViewModel(core: TelemetryViewTests.RecordingCore()),
            shortcut: Binding { written.shortcut } set: { written.shortcut = $0 }
        )
        let window = show(VStack(spacing: 0) {
            Color.clear.frame(height: 30)
            recorder.frame(height: 30)
            TextField("", text: Binding { written.text } set: { written.text = $0 }, prompt: Text(verbatim: "a field"))
                .frame(height: 30)
        }.frame(width: 200))
        defer { window.orderOut(nil) }
        XCTAssertTrue(window.makeFirstResponder(nil))
        let middle = NSPoint(x: 100, y: 45)
        // Else the clipboard would be in danger if this did not work.
        for action in [#selector(NSText.copy(_:)), #selector(NSText.paste(_:))] {
            guard try withKeyboard(window, { NSApp.target(forAction: action) }) == nil else { return XCTFail("\(action)") }
        }
        for key in ["c", "v"] {
            try click(window, at: middle)
            try press(key, in: window)
            XCTAssertEqual(written.shortcut, "mod+\(key)")
        }

        let editor = try write("words", into: field("a field", in: window), of: window)
        try click(window, at: middle)
        try press("a", in: window)
        XCTAssertEqual(written.shortcut, "mod+a")
        XCTAssertEqual(editor.selectedRange(), NSRange(location: 5, length: 0))
        try press("a", in: window)
        XCTAssertEqual(editor.selectedRange(), NSRange(location: 0, length: 5), "It takes one, and then no more")
    }

    /// What stands on the buttons, however SwiftUI tells it.
    private func says(_ window: NSWindow) -> [String] {
        told(.button, "accessibilityLabel", in: window)
    }

    /// While it waits, none of FreeSky's shortcuts works, and that includes the one that stops it.
    func testRecordingEndsWhenTheOwnerGoesElsewhereAndTakesNoKeysTwice() throws {
        final class Written { var shortcut = "mod+k"; var recording: [Bool] = [] }
        let written = Written()
        let vm = AppViewModel(core: TelemetryViewTests.RecordingCore())
        vm.onRecordShortcut = { written.recording.append($0) }
        let window = show(ShortcutRecorder(
            viewModel: vm, shortcut: Binding { written.shortcut } set: { written.shortcut = $0 }, taken: ["mod+j", "ctrl+space"]
        ).frame(width: 200, height: 40))
        defer { window.orderOut(nil) }
        let middle = NSPoint(x: 100, y: 20)

        try click(window, at: middle)
        XCTAssertEqual(written.recording, [true])
        NotificationCenter.default.post(name: NSWindow.didResignKeyNotification, object: window)
        settle()
        XCTAssertEqual(written.recording, [true, false], "The owner is in another application")

        try click(window, at: middle)
        try press("j", in: window)
        XCTAssertEqual(written.shortcut, "mod+k", "Another shortcut has these keys")
        XCTAssertEqual(written.recording, [true, false, true], "It waits for others")
        withVoiceOver { XCTAssertTrue(says(window).contains("Used already"), "\(says(window))") }
        try press("x", [], in: window)
        XCTAssertEqual(written.shortcut, "mod+k", "A letter alone would only be typed")
        withVoiceOver { XCTAssertTrue(says(window).contains("Add ⌘, ⌃ or ⌥"), "\(says(window))") }
        try press("l", in: window)
        XCTAssertEqual(written.shortcut, "mod+l")
        XCTAssertEqual(written.recording, [true, false, true, false])
    }

    /// As on the page: what a task locks is disabled around it.
    private struct LockedRecorder: View {
        let viewModel: AppViewModel
        @Binding var shortcut: String

        var body: some View {
            ShortcutRecorder(viewModel: viewModel, shortcut: $shortcut)
                .disabled(viewModel.areProtectedSettingsLocked)
                .frame(width: 200, height: 40)
        }
    }

    /// While it waits, the shortcut that stops the task would not work.
    func testRecordingEndsWhenATaskBegins() throws {
        final class Written { var shortcut = "mod+k"; var recording: [Bool] = [] }
        let written = Written()
        let vm = AppViewModel(core: TelemetryViewTests.RecordingCore())
        vm.onRecordShortcut = { written.recording.append($0) }
        let window = show(LockedRecorder(
            viewModel: vm, shortcut: Binding { written.shortcut } set: { written.shortcut = $0 }
        ))
        defer { window.orderOut(nil) }

        try click(window, at: NSPoint(x: 100, y: 20))
        XCTAssertEqual(written.recording, [true])
        vm.apply(.state(state: .executing))
        settle()
        XCTAssertEqual(written.recording, [true, false], "The shortcuts work again")
        try press("l", in: window)
        XCTAssertEqual(written.shortcut, "mod+k", "Nothing is changed during a task")
        XCTAssertEqual(written.recording, [true, false])
    }

    func testTheKeysBringBackARemovedApp() throws {
        let vm = AppViewModel(core: TelemetryViewTests.RecordingCore())
        vm.selectedSettingsSection = .privacy
        let (_, window) = try open(vm)
        defer { window().orderOut(nil) }
        let before = vm.config.privacy.excludedApps
        let first = try XCTUnwrap(before.first)
        try remove(first, in: window())
        XCTAssertFalse(vm.config.privacy.excludedApps.contains(first))
        try press("z", in: window())
        let target = try withKeyboard(window()) { NSApp.target(forAction: NSSelectorFromString("undo:")) }
        XCTAssertEqual(
            vm.config.privacy.excludedApps, before,
            "\(String(describing: window().firstResponder)) has the keyboard, \(String(describing: target)) takes the key"
        )
    }

    /// Its own writing comes first for a field, also right after something was removed on another page.
    func testInAFieldTheKeysUndoTheWritingAndNotARemoval() throws {
        let vm = AppViewModel(core: TelemetryViewTests.RecordingCore())
        vm.selectedSettingsSection = .privacy
        let (_, window) = try open(vm)
        defer { window().orderOut(nil) }
        let first = try XCTUnwrap(vm.config.privacy.excludedApps.first)
        try remove(first, in: window())
        XCTAssertFalse(vm.config.privacy.excludedApps.contains(first))

        vm.selectedSettingsSection = .instructions
        settle()
        let editor = try XCTUnwrap(all(NSTextView.self, in: window().contentView).first(where: \.isEditable))
        XCTAssertTrue(window().makeFirstResponder(editor))
        editor.insertText("Use ISO dates", replacementRange: editor.selectedRange())
        settle()
        try press("z", in: window())
        XCTAssertEqual(editor.string, "")
        XCTAssertFalse(vm.config.privacy.excludedApps.contains(first), "It stays removed")

        vm.selectedSettingsSection = .memory
        settle()
        let field = try field(Strings.Memory.example, in: window())
        let writing = try write("Uses Firefox", into: field, of: window())
        try press("z", in: window())
        XCTAssertEqual(writing.string, "")
        try press("z", [.maskCommand, .maskShift], in: window())
        XCTAssertEqual(writing.string, "Uses Firefox")
        XCTAssertFalse(vm.config.privacy.excludedApps.contains(first), "It stays removed")
    }

    private func remove(_ app: String, in window: NSWindow) throws {
        let name = "\(Strings.Privacy.remove) \(AppCatalog.entry(for: app).displayName)"
        try withVoiceOver {
            let button = elements(.button, in: window.contentView).first {
                $0.value(forKey: "accessibilityLabel") as? String == name
            }
            _ = try XCTUnwrap(button, name).perform(NSSelectorFromString("accessibilityPerformPress"))
            settle()
        }
    }
}
