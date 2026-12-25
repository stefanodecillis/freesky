import FreeSkyKit
import SwiftUI

struct ShortcutsSettingsView: View {
    @Bindable var viewModel: AppViewModel
    @State private var toggleDraft: String = ""
    @State private var stopDraft: String = ""
    @State private var validationMessage: String?

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)

        VStack(alignment: .leading, spacing: 16) {
            SettingsCard(title: Strings.Settings.Shortcuts.globalHeading) {
                VStack(alignment: .leading, spacing: 12) {
                    shortcutRow(
                        label: Strings.Settings.Shortcuts.togglePanelLabel,
                        current: viewModel.config.general.shortcut,
                        draft: $toggleDraft,
                        palette: palette
                    ) {
                        applyShortcut(raw: toggleDraft) { config, normalized in
                            config.general.shortcut = normalized
                        }
                    }

                    Divider().overlay(palette.separator)

                    shortcutRow(
                        label: Strings.Settings.Shortcuts.stopLabel,
                        current: viewModel.config.general.stopShortcut,
                        draft: $stopDraft,
                        palette: palette
                    ) {
                        applyShortcut(raw: stopDraft) { config, normalized in
                            config.general.stopShortcut = normalized
                        }
                    }

                    if let warning = validationMessage ?? viewModel.hotKeyWarning {
                        HStack(alignment: .top, spacing: 8) {
                            Image(systemName: "exclamationmark.triangle.fill")
                                .foregroundStyle(palette.warning)
                                .font(.system(size: 12))
                            Text(warning)
                                .font(.system(size: 12))
                                .foregroundStyle(palette.primaryText)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .fill(palette.warning.opacity(colorScheme == .dark ? 0.16 : 0.12))
                        )
                    }

                    Text(Strings.Settings.Shortcuts.doubleEscapeNote)
                        .font(.system(size: 12))
                        .foregroundStyle(palette.secondaryText)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }

            SettingsCard(title: Strings.Settings.Shortcuts.panelHeading) {
                VStack(spacing: 8) {
                    referenceRow(
                        keys: Strings.Settings.Shortcuts.enterSend,
                        description: Strings.Settings.Shortcuts.enterSendDesc,
                        palette: palette
                    )
                    Divider().overlay(palette.separator)
                    referenceRow(
                        keys: Strings.Settings.Shortcuts.shiftEnterNewline,
                        description: Strings.Settings.Shortcuts.shiftEnterNewlineDesc,
                        palette: palette
                    )
                    Divider().overlay(palette.separator)
                    referenceRow(
                        keys: Strings.Settings.Shortcuts.escMinimise,
                        description: Strings.Settings.Shortcuts.escMinimiseDesc,
                        palette: palette
                    )
                    Divider().overlay(palette.separator)
                    referenceRow(
                        keys: Strings.Settings.Shortcuts.cmdDToggle,
                        description: Strings.Settings.Shortcuts.cmdDToggleDesc,
                        palette: palette
                    )
                }
            }
        }
        .onAppear {
            toggleDraft = viewModel.config.general.shortcut
            stopDraft = viewModel.config.general.stopShortcut
        }
        .onChange(of: viewModel.configRevision) { _, _ in
            toggleDraft = viewModel.config.general.shortcut
            stopDraft = viewModel.config.general.stopShortcut
        }
    }

    @ViewBuilder
    private func shortcutRow(
        label: String,
        current: String,
        draft: Binding<String>,
        palette: SurfacePalette,
        onApply: @escaping () -> Void
    ) -> some View {
        let activeDisplay = ShortcutSpec.parse(current)?.displaySymbols ?? current
        let shownDraft = draft.wrappedValue.isEmpty ? current : draft.wrappedValue

        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text(label)
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(palette.primaryText)
                Text(activeDisplay)
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(Color.accentColor)
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            AdaptiveTextField(
                placeholder: Strings.Settings.Shortcuts.shortcutPlaceholder,
                text: Binding(
                    get: { shownDraft },
                    set: { draft.wrappedValue = $0 }
                ),
                monospaced: true,
                onSubmit: onApply
            )
            .frame(width: 170)

            Button(Strings.Settings.Shortcuts.apply, action: onApply)
                .buttonStyle(.bordered)
                .controlSize(.small)
        }
    }

    @ViewBuilder
    private func referenceRow(keys: String, description: String, palette: SurfacePalette) -> some View {
        HStack {
            Text(description)
                .font(.system(size: 12.5))
                .foregroundStyle(palette.primaryText)
            Spacer()
            Text(keys)
                .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                .foregroundStyle(palette.secondaryText)
                .padding(.horizontal, 8)
                .padding(.vertical, 3)
                .background(
                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                        .fill(palette.subtleFill)
                )
        }
    }

    private func applyShortcut(raw: String, assign: (inout Config, String) -> Void) {
        guard let parsed = ShortcutSpec.parse(raw) else {
            validationMessage = HotKeyRegistrationError.invalidShortcut(raw).localizedDescription
            return
        }
        validationMessage = nil
        viewModel.updateConfig { config in
            assign(&config, parsed.configString)
        }
    }
}
