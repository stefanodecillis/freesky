import SwiftUI

struct PrivacySettingsView: View {
    @Bindable var viewModel: AppViewModel
    @State private var newBundleId: String = ""
    @State private var awaitingResetConfirmation: Bool = false

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)

        VStack(alignment: .leading, spacing: 16) {
            SettingsCard(
                title: Strings.Settings.Privacy.excludedAppsHeading,
                subtitle: Strings.Settings.Privacy.excludedAppsHint
            ) {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        AdaptiveTextField(
                            placeholder: Strings.Settings.Privacy.bundleIdPlaceholder,
                            text: $newBundleId,
                            monospaced: true,
                            onSubmit: { addExcludedApp() }
                        )

                        Button(Strings.Settings.Privacy.addApp) {
                            addExcludedApp()
                        }
                        .buttonStyle(.borderedProminent)
                        .disabled(newBundleId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }

                    VStack(spacing: 6) {
                        ForEach(viewModel.config.privacy.excludedApps, id: \.self) { appId in
                            HStack {
                                Text(appId)
                                    .font(.system(size: 12, design: .monospaced))
                                    .foregroundStyle(palette.primaryText)
                                Spacer()
                                Button {
                                    removeExcludedApp(appId)
                                } label: {
                                    Image(systemName: "minus.circle")
                                        .foregroundStyle(palette.secondaryText)
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel("\(Strings.Settings.Privacy.removeApp) \(appId)")
                            }
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                            .background(
                                RoundedRectangle(cornerRadius: 6, style: .continuous)
                                    .fill(palette.subtleFill)
                            )
                        }
                    }
                }
            }

            SettingsCard(title: Strings.Settings.Privacy.memoryHeading) {
                VStack(alignment: .leading, spacing: 12) {
                    VStack(alignment: .leading, spacing: 4) {
                        Toggle(Strings.Settings.Privacy.rememberToggle, isOn: Binding(
                            get: { viewModel.config.privacy.remember },
                            set: { next in viewModel.updateConfig { $0.privacy.remember = next } }
                        ))
                        .font(.system(size: 13, weight: .medium))

                        Text(Strings.Settings.Privacy.rememberHint)
                            .font(.system(size: 12))
                            .foregroundStyle(palette.secondaryText)
                    }

                    Divider().overlay(palette.separator)

                    HStack(spacing: 10) {
                        if awaitingResetConfirmation {
                            Button(Strings.Settings.Privacy.confirmReset) {
                                viewModel.resetMemory()
                                awaitingResetConfirmation = false
                            }
                            .buttonStyle(.borderedProminent)
                            .tint(palette.danger)

                            Button(Strings.Settings.Privacy.cancelReset) {
                                awaitingResetConfirmation = false
                            }
                            .buttonStyle(.bordered)
                        } else {
                            Button(Strings.Settings.Privacy.resetMemory) {
                                awaitingResetConfirmation = true
                            }
                            .buttonStyle(.bordered)
                        }

                        if viewModel.memoryResetNoticeVisible {
                            Text(Strings.Settings.Privacy.memoryCleared)
                                .font(.system(size: 12, weight: .medium))
                                .foregroundStyle(palette.success)
                        }

                        Spacer()
                    }
                }
            }

            Text(Strings.Settings.Privacy.localOnlyNote)
                .font(.system(size: 12))
                .foregroundStyle(palette.secondaryText)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func addExcludedApp() {
        let trimmed = newBundleId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        viewModel.updateConfig { config in
            if !config.privacy.excludedApps.contains(trimmed) {
                config.privacy.excludedApps.append(trimmed)
            }
        }
        newBundleId = ""
    }

    private func removeExcludedApp(_ appId: String) {
        viewModel.updateConfig { config in
            config.privacy.excludedApps.removeAll { $0 == appId }
        }
    }
}
