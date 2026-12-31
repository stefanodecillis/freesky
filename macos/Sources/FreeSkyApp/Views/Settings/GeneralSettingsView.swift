import FreeSkyKit
import SwiftUI

struct GeneralSettingsView: View {
    @Bindable var viewModel: AppViewModel

    var body: some View {
        Form {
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
                LabeledContent(Strings.General.toggleShortcut) {
                    ShortcutRecorder(viewModel: viewModel, shortcut: viewModel.binding(\.general.shortcut))
                }
                LabeledContent(Strings.General.stopShortcut) {
                    ShortcutRecorder(viewModel: viewModel, shortcut: viewModel.binding(\.general.stopShortcut))
                }
                LabeledContent {
                    ShortcutRecorder(viewModel: viewModel, shortcut: viewModel.binding(\.general.muteShortcut))
                } label: {
                    RowLabel(Strings.General.muteShortcut, Strings.General.muteShortcutDetail)
                }
                .labeledContentStyle(.halfway)
                if let warning = viewModel.hotKeyWarning {
                    Label(warning, systemImage: "exclamationmark.triangle.fill").foregroundStyle(.orange)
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
                .buttonStyle(.area)
                .accessibilityLabel(Strings.General.name(animation))
                .accessibilityAddTraits(isChosen ? .isSelected : [])
            }
        }
    }
}

/// Shows a shortcut, and takes the next keys pressed after a click for a new one.
struct ShortcutRecorder: View {
    let viewModel: AppViewModel
    @Binding var shortcut: String
    @State private var monitor: Any?

    var body: some View {
        let shown = ShortcutSpec.parse(shortcut)
        Button {
            monitor == nil ? start() : stop()
        } label: {
            Text(monitor == nil ? shown?.displaySymbols ?? shortcut : Strings.General.pressKeys)
                .monospacedDigit()
                .frame(minWidth: 110)
        }
        .help(Strings.General.recordHelp)
        .accessibilityValue(shown?.accessibleName ?? shortcut)
        .onDisappear(perform: stop)
    }

    private func start() {
        viewModel.onRecordShortcut?(true)
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            // Escape alone gives it up.
            if event.keyCode == 53, event.modifierFlags.intersection([.command, .control, .option]).isEmpty {
                stop()
            } else if let pressed = ShortcutSpec.pressed(
                keyCode: event.keyCode, modifiers: ShortcutModifiers(event.modifierFlags),
                characters: event.charactersIgnoringModifiers
            ) {
                shortcut = pressed.configString
                stop()
            } else {
                NSSound.beep()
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
