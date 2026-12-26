import FreeSkyKit
import SwiftUI

struct ModelsSettingsView: View {
    @Bindable var viewModel: AppViewModel

    @State private var preset: ProviderPreset = .openAI
    @State private var newProviderId: String = ProviderPreset.openAI.defaultProviderId
    @State private var newApiStyle: ApiStyle = ProviderPreset.openAI.defaultApiStyle
    @State private var newBaseUrl: String = ProviderPreset.openAI.defaultBaseUrl
    @State private var newKeyless: Bool = ProviderPreset.openAI.defaultKeyless
    @State private var newApiKey: String = ""
    @State private var keyDrafts: [String: String] = [:]

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)
        let locked = viewModel.areProtectedSettingsLocked
        let _ = viewModel.configRevision

        VStack(alignment: .leading, spacing: 16) {
            if locked {
                SettingsLockedNotice()
            }

            SettingsCard(title: Strings.Settings.Models.rolesHeading) {
                roleEditor(
                    title: Strings.Settings.Models.agentRole,
                    hint: Strings.Settings.Models.agentRoleHint,
                    allowNone: false,
                    roleKind: .agent,
                    ref: Binding(
                        get: { viewModel.config.agent },
                        set: { next in
                            viewModel.updateConfig { $0.agent = next }
                        }
                    ),
                    showCoordinates: true,
                    palette: palette
                )

                Divider().overlay(palette.separator)

                roleEditor(
                    title: Strings.Settings.Models.voiceRole,
                    hint: Strings.Settings.Models.voiceRoleHint,
                    allowNone: true,
                    roleKind: .live,
                    ref: Binding(
                        get: { viewModel.config.live ?? ModelRef() },
                        set: { next in
                            viewModel.updateConfig {
                                $0.live = next.provider.isEmpty ? nil : next
                            }
                        }
                    ),
                    showCoordinates: false,
                    palette: palette
                )

                Divider().overlay(palette.separator)

                roleEditor(
                    title: Strings.Settings.Models.transcriptionRole,
                    hint: Strings.Settings.Models.transcriptionRoleHint,
                    allowNone: true,
                    roleKind: .transcription,
                    ref: Binding(
                        get: { viewModel.config.transcriber ?? ModelRef() },
                        set: { next in
                            viewModel.updateConfig {
                                $0.transcriber = next.provider.isEmpty ? nil : next
                            }
                        }
                    ),
                    showCoordinates: false,
                    palette: palette
                )
            }
            .disabled(locked)

            SettingsCard(title: Strings.Settings.Models.providersHeading) {
                if viewModel.config.providers.isEmpty {
                    Text(Strings.Settings.Models.noProvidersYet)
                        .font(.system(size: 12.5))
                        .foregroundStyle(palette.secondaryText)
                } else {
                    VStack(spacing: 10) {
                        ForEach(viewModel.config.providers) { provider in
                            providerRow(provider, palette: palette)
                        }
                    }
                }
            }
            .disabled(locked)

            SettingsCard(title: Strings.Settings.Models.addProviderHeading) {
                VStack(alignment: .leading, spacing: 10) {
                    formRow(Strings.Settings.Models.presetLabel, palette: palette) {
                        Picker(Strings.Settings.Models.presetLabel, selection: $preset) {
                            ForEach(ProviderPreset.allCases) { item in
                                Text(item.displayName).tag(item)
                            }
                        }
                        .labelsHidden()
                        .onChange(of: preset) { _, next in
                            newProviderId = next.defaultProviderId
                            newApiStyle = next.defaultApiStyle
                            newBaseUrl = next.defaultBaseUrl
                            newKeyless = next.defaultKeyless
                        }
                    }

                    formRow(Strings.Settings.Models.idLabel, palette: palette) {
                        AdaptiveTextField(placeholder: Strings.Settings.Models.idPlaceholder, text: $newProviderId)
                    }

                    formRow(Strings.Settings.Models.apiStyleLabel, palette: palette) {
                        Picker(Strings.Settings.Models.apiStyleLabel, selection: $newApiStyle) {
                            ForEach(ApiStyle.allCases, id: \.self) { style in
                                Text(Strings.Settings.Models.apiStyleName(style)).tag(style)
                            }
                        }
                        .labelsHidden()
                    }

                    formRow(Strings.Settings.Models.baseUrlLabel, palette: palette) {
                        AdaptiveTextField(placeholder: Strings.Settings.Models.baseUrlPlaceholder, text: $newBaseUrl, monospaced: true)
                    }

                    Toggle(Strings.Settings.Models.noKeyNeededToggle, isOn: $newKeyless)
                        .font(.system(size: 12.5))

                    if !newKeyless {
                        formRow(Strings.Settings.Models.apiKeyLabel, palette: palette) {
                            AdaptiveSecureField(placeholder: Strings.Settings.Models.apiKeyPlaceholder, text: $newApiKey)
                        }
                    }

                    HStack {
                        Spacer()
                        Button(Strings.Settings.Models.addButton) {
                            addProvider()
                        }
                        .buttonStyle(.borderedProminent)
                        .disabled(
                            newProviderId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                                || newBaseUrl.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                        )
                    }
                }
            }
            .disabled(locked)
        }
    }

    private enum RoleKind {
        case agent
        case live
        case transcription
    }

    private func suggestions(for providerId: String, role: RoleKind) -> [String] {
        guard let preset = ProviderPreset.matching(providerId: providerId) else { return [] }
        switch role {
        case .agent: return preset.suggestedModels
        case .live: return preset.liveModels
        case .transcription: return preset.transcriptionModels
        }
    }

    @ViewBuilder
    private func roleEditor(
        title: String,
        hint: String,
        allowNone: Bool,
        roleKind: RoleKind,
        ref: Binding<ModelRef>,
        showCoordinates: Bool,
        palette: SurfacePalette
    ) -> some View {
        let providerIds = viewModel.config.providers.map(\.id)
        let selectedProvider = ref.wrappedValue.provider
        let testState = viewModel.testResult(provider: selectedProvider, model: ref.wrappedValue.model)
        let modelSuggestions = suggestions(for: selectedProvider, role: roleKind)

        VStack(alignment: .leading, spacing: 8) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(palette.primaryText)
                    Text(hint)
                        .font(.system(size: 11.5))
                        .foregroundStyle(palette.secondaryText)
                }
                Spacer()
                if !selectedProvider.isEmpty {
                    Button(Strings.Settings.Models.testButton) {
                        viewModel.testProvider(provider: selectedProvider, model: ref.wrappedValue.model)
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .disabled(ref.wrappedValue.model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityLabel("\(Strings.Settings.Models.testButton) \(title)")
                }
            }

            HStack(spacing: 10) {
                Picker(Strings.Settings.Models.providerLabel, selection: Binding(
                    get: { selectedProvider },
                    set: { next in
                        var updated = ref.wrappedValue
                        updated.provider = next
                        if next.isEmpty {
                            updated.model = ""
                        } else if let firstSuggestion = suggestions(for: next, role: roleKind).first {
                            updated.model = firstSuggestion
                        }
                        ref.wrappedValue = updated
                    }
                )) {
                    if allowNone {
                        Text(Strings.Settings.Models.noneOption).tag("")
                    } else if selectedProvider.isEmpty {
                        Text(Strings.Settings.Models.noneOption).tag("")
                    }
                    ForEach(providerIds, id: \.self) { id in
                        Text(ProviderPreset.displayName(for: id)).tag(id)
                    }
                }
                .labelsHidden()
                .frame(width: 150)

                AdaptiveTextField(
                    placeholder: Strings.Settings.Models.modelPlaceholder,
                    text: Binding(
                        get: { ref.wrappedValue.model },
                        set: { next in
                            var updated = ref.wrappedValue
                            updated.model = next
                            ref.wrappedValue = updated
                        }
                    ),
                    isDisabled: selectedProvider.isEmpty
                )

                if showCoordinates {
                    Picker(Strings.Settings.Models.coordinatesLabel, selection: Binding(
                        get: { ref.wrappedValue.coordinates },
                        set: { next in
                            var updated = ref.wrappedValue
                            updated.coordinates = next
                            ref.wrappedValue = updated
                        }
                    )) {
                        Text(Strings.Settings.Models.coordinatesAuto).tag(Optional<FreeSkyKit.CoordinateSpace>.none)
                        Text(Strings.Settings.Models.coordinatesPixels).tag(Optional<FreeSkyKit.CoordinateSpace>.some(.pixels))
                        Text(Strings.Settings.Models.coordinatesNormalized).tag(Optional<FreeSkyKit.CoordinateSpace>.some(.normalized1000))
                    }
                    .labelsHidden()
                    .frame(width: 112)
                }
            }

            if !modelSuggestions.isEmpty {
                HStack(spacing: 6) {
                    ForEach(modelSuggestions, id: \.self) { suggestion in
                        let selected = ref.wrappedValue.model == suggestion
                        Button {
                            var updated = ref.wrappedValue
                            updated.model = suggestion
                            ref.wrappedValue = updated
                        } label: {
                            Text(suggestion)
                                .font(.system(size: 11, weight: selected ? .semibold : .regular))
                                .foregroundStyle(selected ? Color.white : palette.secondaryText)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3)
                                .background(
                                    Capsule()
                                        .fill(selected ? Color.accentColor : palette.subtleFill)
                                )
                        }
                        .buttonStyle(.area)
                    }
                    Spacer(minLength: 0)
                }
            }

            if let testState {
                if testState.isTesting {
                    HStack(spacing: 6) {
                        ProgressView().controlSize(.small)
                        Text(Strings.Settings.Models.testing)
                            .font(.system(size: 11.5))
                            .foregroundStyle(palette.secondaryText)
                    }
                } else if let error = testState.error {
                    Text(error)
                        .font(.system(size: 11.5))
                        .foregroundStyle(palette.danger)
                } else if let latency = testState.latencyMs {
                    Text(Strings.Settings.Models.testSucceeded(latencyMs: latency))
                        .font(.system(size: 11.5, weight: .medium))
                        .monospacedDigit()
                        .foregroundStyle(palette.success)
                }
            }
        }
    }

    @ViewBuilder
    private func providerRow(_ provider: Provider, palette: SurfacePalette) -> some View {
        let hasKey = viewModel.keyPresence[provider.id] ?? false
        let keyBinding = Binding<String>(
            get: { keyDrafts[provider.id] ?? "" },
            set: { keyDrafts[provider.id] = $0 }
        )

        let displayName = ProviderPreset.displayName(for: provider.id)

        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Text(displayName)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(palette.primaryText)

                Text(Strings.Settings.Models.apiStyleName(provider.style))
                    .font(.system(size: 11))
                    .foregroundStyle(palette.secondaryText)
                    .padding(.horizontal, 7)
                    .padding(.vertical, 2)
                    .background(Capsule().fill(palette.subtleFill))

                Spacer()

                if provider.keyless {
                    Text(Strings.Settings.Models.keylessBadge)
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(palette.secondaryText)
                } else {
                    Text(hasKey ? Strings.Settings.Models.keySaved : Strings.Settings.Models.keyMissing)
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(hasKey ? palette.success : palette.warning)
                }

                Button(Strings.Settings.Models.removeProvider) {
                    removeProvider(provider.id)
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .accessibilityLabel("\(Strings.Settings.Models.removeProvider) \(displayName)")
            }

            Text(provider.baseUrl)
                .font(.system(size: 11.5, design: .monospaced))
                .foregroundStyle(palette.secondaryText)
                .lineLimit(1)
                .truncationMode(.middle)

            if !provider.keyless {
                HStack(spacing: 8) {
                    AdaptiveSecureField(placeholder: Strings.Settings.Models.apiKeyPlaceholder, text: keyBinding)

                    Button(Strings.Settings.Models.saveKey) {
                        let value = keyBinding.wrappedValue.trimmingCharacters(in: .whitespacesAndNewlines)
                        guard !value.isEmpty else { return }
                        viewModel.setKey(provider: provider.id, key: value)
                        keyDrafts[provider.id] = ""
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .disabled(keyBinding.wrappedValue.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                    if hasKey {
                        Button(Strings.Settings.Models.clearKey) {
                            viewModel.setKey(provider: provider.id, key: nil)
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                    }
                }
            }
        }
        .padding(10)
        .background(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(palette.subtleFill)
        )
    }

    @ViewBuilder
    private func formRow<Content: View>(
        _ label: String,
        palette: SurfacePalette,
        @ViewBuilder content: () -> Content
    ) -> some View {
        HStack(spacing: 12) {
            Text(label)
                .font(.system(size: 12.5, weight: .medium))
                .foregroundStyle(palette.primaryText)
                .frame(width: 96, alignment: .leading)
            content()
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func addProvider() {
        let id = newProviderId.trimmingCharacters(in: .whitespacesAndNewlines)
        let url = newBaseUrl.trimmingCharacters(in: .whitespacesAndNewlines)
            .trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        guard !id.isEmpty, !url.isEmpty else { return }

        let entry = Provider(id: id, style: newApiStyle, baseUrl: url, keyEnv: nil, keyless: newKeyless)
        viewModel.updateConfig { config in
            if let existing = config.providers.firstIndex(where: { $0.id == id }) {
                config.providers[existing] = entry
            } else {
                config.providers.append(entry)
            }
            if config.agent.provider.isEmpty {
                config.agent.provider = id
                config.agent.model = preset.suggestedModel
            }
        }

        let trimmedKey = newApiKey.trimmingCharacters(in: .whitespacesAndNewlines)
        if !newKeyless && !trimmedKey.isEmpty {
            viewModel.setKey(provider: id, key: trimmedKey)
        }
        newApiKey = ""
    }

    private func removeProvider(_ id: String) {
        viewModel.updateConfig { config in
            config.providers.removeAll { $0.id == id }
            if config.agent.provider == id {
                config.agent = ModelRef()
            }
            if config.live?.provider == id {
                config.live = nil
            }
            if config.transcriber?.provider == id {
                config.transcriber = nil
            }
        }
        viewModel.setKey(provider: id, key: nil)
    }
}
