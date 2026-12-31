import FreeSkyKit
import SwiftUI

struct GeneralSettingsView: View {
    @Bindable var viewModel: AppViewModel

    var body: some View {
        Form {
            LockedNotice(viewModel: viewModel)
            Section {
                Toggle(isOn: Binding(
                    get: { viewModel.loginItemStatus != .off },
                    set: { viewModel.setOpenAtLogin($0) }
                )) {
                    RowLabel(Strings.General.openAtLogin, loginNote)
                }
                .disabled(!viewModel.canOpenAtLogin)
                if loginNote != nil {
                    Button(Strings.General.openLoginItems) { viewModel.openLoginItemSettings() }
                }
            }
            UpdateSettings(viewModel: viewModel)
            Section {
                AnimationPicker(choice: viewModel.binding(\.general.workingAnimation))
            } header: {
                Text(Strings.General.animation)
            } footer: {
                Text(Strings.General.animationDetail).foregroundStyle(.explanation)
            }
            Section {
                LabeledContent(Strings.General.toggleShortcut) { recorder(\.shortcut) }
                LabeledContent(Strings.General.stopShortcut) { recorder(\.stopShortcut) }
                LabeledContent {
                    recorder(\.muteShortcut)
                } label: {
                    RowLabel(Strings.General.muteShortcut, Strings.General.muteShortcutDetail)
                }
                if let warning = viewModel.hotKeyWarning {
                    Trouble(warning)
                }
            } header: {
                Text(Strings.General.shortcuts)
            } footer: {
                Text(Strings.General.escapeTwice).foregroundStyle(.explanation)
            }
            .disabled(viewModel.areProtectedSettingsLocked)
            Section(Strings.General.inTheBar) {
                ForEach(Strings.General.barKeys, id: \.keys) { row in
                    LabeledContent(row.does) { Text(row.keys).foregroundStyle(.explanation) }
                }
            }
            Section(Strings.About.heading) {
                Link(Strings.About.terms, destination: Strings.About.termsPage)
                Link(Strings.About.privacy, destination: Strings.About.privacyPage)
                Link(Strings.About.source, destination: Strings.About.sourcePage)
            }
        }
        .onAppear { viewModel.refreshLoginItem() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            viewModel.refreshLoginItem()
        }
    }

    private func recorder(_ own: WritableKeyPath<General, String> & Sendable) -> some View {
        let general = viewModel.config.general
        let others = [\General.shortcut, \.stopShortcut, \.muteShortcut].filter { $0 != own }.map { general[keyPath: $0] }
        return ShortcutRecorder(
            viewModel: viewModel, shortcut: viewModel.binding(\.general)[dynamicMember: own], taken: others
        )
    }

    private var loginNote: String? {
        if viewModel.loginItemFailed { return Strings.General.openAtLoginFailed }
        if viewModel.loginItemStatus == .needsApproval { return Strings.General.openAtLoginNeedsApproval }
        return nil
    }
}

/// Every animation moves here as it does above the bar, so that nobody has to try them out.
struct AnimationPicker: View {
    @Binding var choice: WorkingAnimation

    var body: some View {
        HStack(spacing: 6) {
            ForEach(WorkingAnimation.allCases, id: \.self) { animation in
                let isChosen = animation == choice
                Button { choice = animation } label: {
                    VStack(spacing: 4) {
                        WorkingMotion(animation: animation)
                        Text(Strings.General.name(animation)).font(.callout).lineLimit(1)
                    }
                    .padding(.vertical, 8)
                    .frame(maxWidth: .infinity)
                    .background(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .fill(Color.accentColor.opacity(isChosen ? 0.14 : 0))
                    )
                    .overlay(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .strokeBorder(Color.accentColor, lineWidth: isChosen ? 2 : 0)
                    )
                }
                .buttonStyle(.area(radius: 10))
                .accessibilityLabel(Strings.General.name(animation))
                .accessibilityAddTraits(isChosen ? .isSelected : [])
            }
        }
    }
}

/// Shows a shortcut, and takes the next keys pressed after a click for a new one. Until then none of FreeSky's
/// shortcuts works, not even the one that stops it, so it never waits longer than somebody is there.
struct ShortcutRecorder: View {
    let viewModel: AppViewModel
    @Binding var shortcut: String
    /// What the others have: the same keys cannot do two things.
    var taken: [String] = []
    @State private var monitor: Any?
    /// Why the last keys cannot be had.
    @State private var refusal: String?
    @State private var isPointerHere = false
    @FocusState private var hasKeyboard: Bool
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        // Something has to stay when the button changes its style, or it would seem to disappear.
        HStack(spacing: 0) {
            if monitor == nil { button } else { button.buttonStyle(.borderedProminent) }
        }
        .onPointer { isPointerHere = $0 }
        // The one that takes its place does not have the keyboard by itself.
        .onChange(of: monitor == nil) { [hasKeyboard] in if hasKeyboard { Task { self.hasKeyboard = true } } }
        .onDisappear(perform: stop)
        // A task has begun. It has to be possible to stop it, and nothing may be changed now.
        .onChange(of: isEnabled) { if !isEnabled { stop() } }
        // The owner is somewhere else now.
        .onReceive(NotificationCenter.default.publisher(for: NSWindow.didResignKeyNotification)) { _ in stop() }
    }

    private var button: some View {
        let shown = ShortcutSpec.parse(shortcut)
        return Button {
            monitor == nil ? start() : stop()
        } label: {
            Text(words(shown))
                .monospacedDigit()
                .frame(minWidth: 110)
        }
        .focused($hasKeyboard)
        .help(Strings.General.recordHelp)
        // While it waits, its own words say all.
        .accessibilityValue(monitor == nil ? shown?.accessibleName ?? shortcut : "")
    }

    private func words(_ shown: ShortcutSpec?) -> String {
        guard monitor != nil else { return shown?.displaySymbols ?? shortcut }
        return refusal ?? Strings.General.pressKeys
    }

    private func start() {
        viewModel.onRecordShortcut?(true)
        refusal = nil
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .leftMouseDown, .rightMouseDown]) { event in
            guard event.type == .keyDown else {
                // A click on the button itself is for the button.
                if !isPointerHere { stop() }
                return event
            }
            // Escape alone gives it up.
            if event.keyCode == 53, event.modifierFlags.intersection([.command, .control, .option]).isEmpty {
                stop()
            } else if let pressed = ShortcutSpec.pressed(
                keyCode: event.keyCode, modifiers: ShortcutModifiers(event.modifierFlags),
                // The sign on the key itself: with Shift a digit would be another.
                characters: event.characters(byApplyingModifiers: [])
            ) {
                if taken.contains(where: { ShortcutSpec.parse($0) == pressed }) {
                    refusal = Strings.General.takenKeys
                    viewModel.onAnnounce?(Strings.General.takenKeys, true)
                } else {
                    shortcut = pressed.configString
                    stop()
                }
            } else {
                let hasModifier = !ShortcutModifiers(event.modifierFlags).subtracting(.shift).isEmpty
                refusal = hasModifier ? Strings.General.otherKey : Strings.General.needsModifier
                viewModel.onAnnounce?(hasModifier ? Strings.General.otherKey : Strings.General.needsModifierSpoken, true)
            }
            return nil
        }
    }

    private func stop() {
        guard let monitor else { return }
        NSEvent.removeMonitor(monitor)
        self.monitor = nil
        viewModel.onRecordShortcut?(false)
    }
}

extension ShortcutModifiers {
    init(_ flags: NSEvent.ModifierFlags) {
        self = []
        if flags.contains(.command) { insert(.command) }
        if flags.contains(.control) { insert(.control) }
        if flags.contains(.option) { insert(.option) }
        if flags.contains(.shift) { insert(.shift) }
    }
}
