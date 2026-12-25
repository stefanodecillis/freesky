import AppKit
import SwiftUI

struct PrivacySettingsView: View {
    @Bindable var viewModel: AppViewModel
    @State private var newBundleId: String = ""
    @State private var showingAppPicker: Bool = false
    @State private var showingManualEntry: Bool = false
    @State private var availableApps: [AppCatalogEntry] = []
    @State private var appSearchQuery: String = ""
    @State private var awaitingResetConfirmation: Bool = false

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)
        let locked = viewModel.areProtectedSettingsLocked
        let _ = viewModel.configRevision

        VStack(alignment: .leading, spacing: 16) {
            if locked {
                SettingsLockedNotice()
            }

            SettingsCard(
                title: Strings.Settings.Privacy.excludedAppsHeading,
                subtitle: Strings.Settings.Privacy.excludedAppsHint
            ) {
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 8) {
                        Button(Strings.Settings.Privacy.chooseApplication) {
                            availableApps = AppCatalog.discoverApplications(
                                excluding: Set(viewModel.config.privacy.excludedApps)
                            )
                            appSearchQuery = ""
                            showingAppPicker = true
                        }
                        .buttonStyle(.borderedProminent)
                        .popover(isPresented: $showingAppPicker, arrowEdge: .bottom) {
                            appPickerPopover(palette: palette)
                        }

                        Button(Strings.Settings.Privacy.addByIdentifier) {
                            showingManualEntry.toggle()
                        }
                        .buttonStyle(.bordered)

                        Spacer()
                    }

                    if showingManualEntry {
                        HStack(spacing: 8) {
                            AdaptiveTextField(
                                placeholder: Strings.Settings.Privacy.bundleIdPlaceholder,
                                text: $newBundleId,
                                monospaced: true,
                                onSubmit: { addExcludedApp(newBundleId) }
                            )

                            Button(Strings.Settings.Privacy.addApp) {
                                addExcludedApp(newBundleId)
                            }
                            .buttonStyle(.bordered)
                            .disabled(newBundleId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        }
                    }

                    VStack(spacing: 6) {
                        ForEach(viewModel.config.privacy.excludedApps, id: \.self) { appId in
                            let info = AppCatalog.entry(
                                for: appId,
                                resolveSystemMetadata: !isStaticPreviewRender
                            )
                            excludedAppRow(info: info, palette: palette)
                        }
                    }
                }
            }
            .disabled(locked)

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
            .disabled(locked)

            Text(Strings.Settings.Privacy.localOnlyNote)
                .font(.system(size: 12))
                .foregroundStyle(palette.secondaryText)
                .fixedSize(horizontal: false, vertical: true)
        }
        .onChange(of: viewModel.areProtectedSettingsLocked) { _, isLocked in
            if isLocked {
                showingAppPicker = false
                showingManualEntry = false
                awaitingResetConfirmation = false
            }
        }
    }

    @ViewBuilder
    private func excludedAppRow(info: AppCatalogEntry, palette: SurfacePalette) -> some View {
        HStack(spacing: 10) {
            appIconView(entry: info, palette: palette)

            VStack(alignment: .leading, spacing: 1) {
                Text(info.displayName)
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(palette.primaryText)
                    .lineLimit(1)
                Text(info.bundleID)
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(palette.secondaryText)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }

            Spacer(minLength: 8)

            Button {
                removeExcludedApp(info.bundleID)
            } label: {
                Image(systemName: "minus.circle")
                    .font(.system(size: 14))
                    .foregroundStyle(palette.secondaryText)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("\(Strings.Settings.Privacy.removeApp) \(info.displayName)")
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 7)
        .background(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(palette.subtleFill)
        )
    }

    @ViewBuilder
    private func appIconView(entry: AppCatalogEntry, palette: SurfacePalette) -> some View {
        if !isStaticPreviewRender, let nsImage = AppCatalog.icon(for: entry) {
            Image(nsImage: nsImage)
                .resizable()
                .interpolation(.high)
                .frame(width: 26, height: 26)
                .accessibilityHidden(true)
        } else {
            Image(systemName: entry.fallbackSymbol)
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(Color.accentColor)
                .frame(width: 26, height: 26)
                .background(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .fill(Color.accentColor.opacity(colorScheme == .dark ? 0.20 : 0.12))
                )
                .accessibilityHidden(true)
        }
    }

    @ViewBuilder
    private func appPickerPopover(palette: SurfacePalette) -> some View {
        let filtered = availableApps.filter { app in
            let q = appSearchQuery.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !q.isEmpty else { return true }
            return app.displayName.localizedCaseInsensitiveContains(q)
                || app.bundleID.localizedCaseInsensitiveContains(q)
        }

        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(Strings.Settings.Privacy.chooseApplicationTitle)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(palette.primaryText)
                Spacer()
                Button(Strings.Settings.Privacy.done) {
                    showingAppPicker = false
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
            }

            AdaptiveTextField(
                placeholder: Strings.Settings.Privacy.searchApplications,
                text: $appSearchQuery
            )

            if filtered.isEmpty {
                Text(Strings.Settings.Privacy.noMatchingApps)
                    .font(.system(size: 12))
                    .foregroundStyle(palette.secondaryText)
                    .frame(maxWidth: .infinity, minHeight: 80, alignment: .center)
            } else {
                ScrollView {
                    VStack(spacing: 4) {
                        ForEach(filtered) { app in
                            Button {
                                addExcludedApp(app.bundleID)
                                availableApps.removeAll { $0.bundleID == app.bundleID }
                            } label: {
                                HStack(spacing: 10) {
                                    appIconView(entry: app, palette: palette)
                                    VStack(alignment: .leading, spacing: 1) {
                                        HStack(spacing: 6) {
                                            Text(app.displayName)
                                                .font(.system(size: 12.5, weight: .medium))
                                                .foregroundStyle(palette.primaryText)
                                            if app.isRunning {
                                                Text(Strings.Settings.Privacy.runningBadge)
                                                    .font(.system(size: 10, weight: .medium))
                                                    .foregroundStyle(palette.success)
                                                    .padding(.horizontal, 5)
                                                    .padding(.vertical, 1)
                                                    .background(Capsule().fill(palette.success.opacity(0.14)))
                                            }
                                        }
                                        Text(app.bundleID)
                                            .font(.system(size: 10.5, design: .monospaced))
                                            .foregroundStyle(palette.secondaryText)
                                            .lineLimit(1)
                                            .truncationMode(.middle)
                                    }
                                    Spacer(minLength: 0)
                                }
                                .padding(.horizontal, 8)
                                .padding(.vertical, 6)
                                .background(
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .fill(palette.subtleFill)
                                )
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
                .frame(height: 240)
            }
        }
        .padding(14)
        .frame(width: 340)
        .background(palette.panelSurface)
    }

    private func addExcludedApp(_ raw: String) {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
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
