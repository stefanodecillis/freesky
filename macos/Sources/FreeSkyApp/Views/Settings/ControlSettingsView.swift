import FreeSkyKit
import SwiftUI

struct ControlSettingsView: View {
    @Bindable var viewModel: AppViewModel

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast

    private static let resumeOptions: [UInt32?] = [nil, 2, 3, 5, 10]

    var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)
        let locked = viewModel.areProtectedSettingsLocked
        let _ = viewModel.configRevision

        VStack(alignment: .leading, spacing: 16) {
            SettingsCard(title: Strings.Settings.Control.actionSpeed) {
                VStack(alignment: .leading, spacing: 8) {
                    AdaptiveSegmentedControl(
                        options: [
                            (ActionSpeed.deliberate, Strings.Settings.Control.deliberate),
                            (ActionSpeed.balanced, Strings.Settings.Control.balanced),
                            (ActionSpeed.fast, Strings.Settings.Control.fast),
                        ],
                        selection: Binding(
                            get: { viewModel.config.control.actionSpeed },
                            set: { next in viewModel.updateConfig { $0.control.actionSpeed = next } }
                        ),
                        accessibilityLabel: Strings.Settings.Control.actionSpeed
                    )
                    .frame(maxWidth: 320)

                    Text(Strings.Settings.Control.actionSpeedHint(viewModel.config.control.actionSpeed))
                        .font(.system(size: 12))
                        .foregroundStyle(palette.secondaryText)
                }
            }

            SettingsCard(title: Strings.Settings.Control.modelSpeed) {
                VStack(alignment: .leading, spacing: 8) {
                    AdaptiveSegmentedControl(
                        options: [
                            (ModelSpeed.default, Strings.Settings.Control.modelDefault),
                            (ModelSpeed.fastest, Strings.Settings.Control.modelFastest),
                        ],
                        selection: Binding(
                            get: { viewModel.config.control.modelSpeed },
                            set: { next in viewModel.updateConfig { $0.control.modelSpeed = next } }
                        ),
                        accessibilityLabel: Strings.Settings.Control.modelSpeed
                    )
                    .frame(maxWidth: 220)

                    Text(Strings.Settings.Control.modelSpeedHint)
                        .font(.system(size: 12))
                        .foregroundStyle(palette.secondaryText)
                }
            }

            SettingsCard {
                VStack(alignment: .leading, spacing: 14) {
                    VStack(alignment: .leading, spacing: 4) {
                        Toggle(Strings.Settings.Control.keepFocus, isOn: Binding(
                            get: { viewModel.config.control.keepFocus },
                            set: { next in viewModel.updateConfig { $0.control.keepFocus = next } }
                        ))
                        .font(.system(size: 13, weight: .medium))

                        Text(Strings.Settings.Control.keepFocusHint)
                            .font(.system(size: 12))
                            .foregroundStyle(palette.secondaryText)
                    }

                    Divider().overlay(palette.separator)

                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Text(Strings.Settings.Control.resumeAfter)
                                .font(.system(size: 13, weight: .medium))
                                .foregroundStyle(palette.primaryText)
                            Spacer()
                            Picker(Strings.Settings.Control.resumeAfter, selection: Binding(
                                get: { viewModel.config.control.resumeAfterSecs },
                                set: { next in viewModel.updateConfig { $0.control.resumeAfterSecs = next } }
                            )) {
                                ForEach(Self.resumeOptions, id: \.self) { option in
                                    if let secs = option {
                                        Text(Strings.Settings.Control.resumeSeconds(secs)).tag(Optional<UInt32>.some(secs))
                                    } else {
                                        Text(Strings.Settings.Control.resumeManual).tag(Optional<UInt32>.none)
                                    }
                                }
                            }
                            .labelsHidden()
                            .frame(width: 170)
                        }

                        Text(Strings.Settings.Control.resumeHint)
                            .font(.system(size: 12))
                            .foregroundStyle(palette.secondaryText)
                    }

                    Divider().overlay(palette.separator)

                    VStack(alignment: .leading, spacing: 4) {
                        Toggle(Strings.Settings.Control.longTasks, isOn: Binding(
                            get: { viewModel.config.control.longTasks },
                            set: { next in viewModel.updateConfig { $0.control.longTasks = next } }
                        ))
                        .font(.system(size: 13, weight: .medium))
                        .disabled(locked)

                        Text(Strings.Settings.Control.longTasksHint)
                            .font(.system(size: 12))
                            .foregroundStyle(palette.secondaryText)
                            .fixedSize(horizontal: false, vertical: true)
                    }

                    Divider().overlay(palette.separator)

                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Text(Strings.Settings.Control.maxTurns)
                                .font(.system(size: 13, weight: .medium))
                                .foregroundStyle(
                                    locked || viewModel.config.control.longTasks ? palette.secondaryText : palette.primaryText
                                )
                            Spacer()
                            AdaptiveStepper(
                                value: Binding(
                                    get: { Int(viewModel.config.control.maxTurns) },
                                    set: { next in viewModel.updateConfig { $0.control.maxTurns = UInt32(max(1, next)) } }
                                ),
                                range: 5...500,
                                step: 5,
                                accessibilityLabel: Strings.Settings.Control.maxTurns
                            )
                            .disabled(locked || viewModel.config.control.longTasks)
                        }

                        if locked {
                            HStack(spacing: 6) {
                                Image(systemName: "lock.fill")
                                    .font(.system(size: 10.5, weight: .semibold))
                                    .foregroundStyle(palette.secondaryText)
                                    .accessibilityHidden(true)
                                Text(Strings.Settings.lockedWhileWorking)
                                    .font(.system(size: 11.5))
                                    .foregroundStyle(palette.secondaryText)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                    }

                    Divider().overlay(palette.separator)

                    launchAtLogin(palette: palette)
                }
            }
        }
    }

    @ViewBuilder
    private func launchAtLogin(palette: SurfacePalette) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Toggle(Strings.Settings.Control.launchAtLogin, isOn: Binding(
                get: { viewModel.loginItemStatus != .off },
                set: { next in viewModel.setOpenAtLogin(next) }
            ))
            .font(.system(size: 13, weight: .medium))
            .disabled(!viewModel.canOpenAtLogin)

            if let note = launchAtLoginNote {
                Text(note)
                    .font(.system(size: 11.5))
                    .foregroundStyle(palette.secondaryText)
                    .fixedSize(horizontal: false, vertical: true)
                Button(Strings.Settings.Control.openLoginItems) { viewModel.openLoginItemSettings() }
                    .controlSize(.small)
            }
        }
        .onAppear { viewModel.refreshLoginItem() }
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            viewModel.refreshLoginItem()
        }
    }

    private var launchAtLoginNote: String? {
        if viewModel.loginItemFailed { return Strings.Settings.Control.launchAtLoginFailed }
        if viewModel.loginItemStatus == .needsApproval { return Strings.Settings.Control.launchAtLoginNeedsApproval }
        return nil
    }
}
