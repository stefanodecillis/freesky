import FreeSkyKit
import SwiftUI

public enum FirstRunStep: Int, CaseIterable, Sendable {
    case model = 0
    case permissions = 1
    case firstTask = 2
}

public struct FirstRunView: View {
    public static let size = CGSize(width: 580, height: 500)

    @Bindable var viewModel: AppViewModel
    @State private var step: FirstRunStep
    @State private var selectedPreset: ProviderPreset = .anthropic
    @State private var customBaseUrl: String = ""
    @State private var customApiStyle: ApiStyle = .openaiChat
    @State private var modelName: String = ProviderPreset.anthropic.suggestedModel
    @State private var apiKeyInput: String = ""
    @State private var taskDraft: String = ""

    let onFinish: (String?) -> Void

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    public init(
        viewModel: AppViewModel,
        initialStep: FirstRunStep = .model,
        onFinish: @escaping (String?) -> Void = { _ in }
    ) {
        self.viewModel = viewModel
        self._step = State(initialValue: initialStep)
        self.onFinish = onFinish
    }

    public var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)

        VStack(alignment: .leading, spacing: 0) {
            stepHeader(palette: palette)
            Divider().overlay(palette.separator)

            AdaptiveScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    switch step {
                    case .model:
                        modelStep(palette: palette)
                    case .permissions:
                        permissionsStep(palette: palette)
                    case .firstTask:
                        firstTaskStep(palette: palette)
                    }
                }
                .padding(22)
            }

            Divider().overlay(palette.separator)
            footerBar(palette: palette)
        }
        .frame(width: Self.size.width, height: Self.size.height)
        .background(palette.windowBackground)
        .onAppear {
            if !viewModel.config.agent.model.isEmpty {
                modelName = viewModel.config.agent.model
            }
        }
        .task(id: step) {
            guard !isStaticPreviewRender, step == .permissions else { return }
            while !Task.isCancelled {
                await viewModel.onPollPermissions?()
                try? await Task.sleep(nanoseconds: 1_000_000_000)
            }
        }
    }

    @ViewBuilder
    private func stepHeader(palette: SurfacePalette) -> some View {
        HStack(spacing: 10) {
            stepPill(.model, title: Strings.FirstRun.stepModel, palette: palette)
            stepPill(.permissions, title: Strings.FirstRun.stepPermissions, palette: palette)
            stepPill(.firstTask, title: Strings.FirstRun.stepFirstTask, palette: palette)
            Spacer()
        }
        .padding(.horizontal, 22)
        .padding(.vertical, 14)
        .background(palette.sidebarBackground)
    }

    @ViewBuilder
    private func stepPill(_ item: FirstRunStep, title: String, palette: SurfacePalette) -> some View {
        let active = step == item
        Button {
            step = item
        } label: {
            Text(title)
                .font(.system(size: 12, weight: active ? .semibold : .medium))
                .foregroundStyle(active ? Color.white : palette.secondaryText)
                .padding(.horizontal, 11)
                .padding(.vertical, 5)
                .background(
                    Capsule()
                        .fill(active ? Color.accentColor : palette.subtleFill)
                )
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(active ? .isSelected : [])
    }

    // MARK: - Step 1: Model & Key

    @ViewBuilder
    private func modelStep(palette: SurfacePalette) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(Strings.FirstRun.modelHeading)
                .font(.system(size: 17, weight: .semibold))
                .foregroundStyle(palette.primaryText)
            Text(Strings.FirstRun.modelSubtitle)
                .font(.system(size: 13))
                .foregroundStyle(palette.secondaryText)
        }

        VStack(alignment: .leading, spacing: 12) {
            labeledRow(Strings.Settings.Models.presetLabel, palette: palette) {
                Picker(Strings.Settings.Models.presetLabel, selection: $selectedPreset) {
                    ForEach(ProviderPreset.allCases) { preset in
                        Text(preset.displayName).tag(preset)
                    }
                }
                .labelsHidden()
                .onChange(of: selectedPreset) { _, next in
                    modelName = next.suggestedModel
                    customBaseUrl = next.defaultBaseUrl
                    customApiStyle = next.defaultApiStyle
                }
            }

            if selectedPreset == .custom {
                labeledRow(Strings.Settings.Models.apiStyleLabel, palette: palette) {
                    Picker(Strings.Settings.Models.apiStyleLabel, selection: $customApiStyle) {
                        ForEach(ApiStyle.allCases, id: \.self) { style in
                            Text(Strings.Settings.Models.apiStyleName(style)).tag(style)
                        }
                    }
                    .labelsHidden()
                }
                labeledRow(Strings.Settings.Models.baseUrlLabel, palette: palette) {
                    AdaptiveTextField(placeholder: Strings.Settings.Models.baseUrlPlaceholder, text: $customBaseUrl, monospaced: true)
                }
            }

            labeledRow(Strings.Settings.Models.modelLabel, palette: palette) {
                VStack(alignment: .leading, spacing: 6) {
                    AdaptiveTextField(placeholder: Strings.Settings.Models.modelPlaceholder, text: $modelName)

                    if !selectedPreset.suggestedModels.isEmpty {
                        HStack(spacing: 6) {
                            ForEach(selectedPreset.suggestedModels, id: \.self) { suggestion in
                                let selected = modelName == suggestion
                                Button(suggestion) {
                                    modelName = suggestion
                                }
                                .buttonStyle(.plain)
                                .font(.system(size: 11, weight: selected ? .semibold : .regular))
                                .foregroundStyle(selected ? Color.white : palette.secondaryText)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3)
                                .background(
                                    Capsule()
                                        .fill(selected ? Color.accentColor : palette.subtleFill)
                                )
                            }
                        }
                    }
                }
            }

            if !selectedPreset.defaultKeyless {
                labeledRow(Strings.Settings.Models.apiKeyLabel, palette: palette) {
                    AdaptiveSecureField(placeholder: Strings.Settings.Models.apiKeyPlaceholder, text: $apiKeyInput)
                }
            } else {
                Text(Strings.Settings.Models.keylessBadge)
                    .font(.system(size: 12))
                    .foregroundStyle(palette.secondaryText)
            }

            HStack(spacing: 10) {
                Button(Strings.Settings.Models.testButton) {
                    saveModelSelection()
                    viewModel.testProvider(provider: selectedPreset.defaultProviderId, model: modelName)
                }
                .buttonStyle(.bordered)
                .disabled(modelName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                if let test = viewModel.testResult(provider: selectedPreset.defaultProviderId, model: modelName) {
                    testStatusView(test, palette: palette)
                }
                Spacer()
            }
            .padding(.top, 2)
        }
        .padding(16)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(palette.cardSurface)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(palette.border, lineWidth: palette.borderWidth)
        )
    }

    // MARK: - Step 2: Permissions

    @ViewBuilder
    private func permissionsStep(palette: SurfacePalette) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(Strings.FirstRun.permissionsHeading)
                .font(.system(size: 17, weight: .semibold))
                .foregroundStyle(palette.primaryText)
            Text(Strings.FirstRun.permissionsSubtitle)
                .font(.system(size: 13))
                .foregroundStyle(palette.secondaryText)
        }

        VStack(spacing: 10) {
            permissionCard(
                permission: .screenCapture,
                title: Strings.Permissions.screenRecording,
                detail: Strings.Permissions.screenRecordingDetail,
                required: true,
                palette: palette
            )
            permissionCard(
                permission: .accessibility,
                title: Strings.Permissions.accessibility,
                detail: Strings.Permissions.accessibilityDetail,
                required: true,
                palette: palette
            )
            permissionCard(
                permission: .microphone,
                title: Strings.Permissions.microphone,
                detail: Strings.Permissions.microphoneDetail,
                required: false,
                palette: palette
            )
        }
    }

    @ViewBuilder
    private func permissionCard(
        permission: Permission,
        title: String,
        detail: String,
        required: Bool,
        palette: SurfacePalette
    ) -> some View {
        let status = viewModel.permissions[permission] ?? .notDetermined
        HStack(alignment: .center, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    Text(title)
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(palette.primaryText)
                    Text(required ? Strings.Permissions.requiredBadge : Strings.Permissions.optionalBadge)
                        .font(.system(size: 10.5, weight: .medium))
                        .foregroundStyle(palette.secondaryText)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(Capsule().fill(palette.subtleFill))
                }
                Text(detail)
                    .font(.system(size: 12))
                    .foregroundStyle(palette.secondaryText)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            VStack(alignment: .trailing, spacing: 6) {
                statusBadge(status, palette: palette)
                if status == .denied {
                    Button(Strings.Permissions.openSettings) {
                        viewModel.openPermissionSettings(permission)
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                } else if status != .granted {
                    Button(Strings.Permissions.grant) {
                        viewModel.requestPermission(permission)
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
                }
            }
        }
        .padding(14)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(palette.cardSurface)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(palette.border, lineWidth: palette.borderWidth)
        )
    }

    @ViewBuilder
    private func statusBadge(_ status: PermissionStatus, palette: SurfacePalette) -> some View {
        let color: Color = {
            switch status {
            case .granted: return palette.success
            case .denied: return palette.danger
            case .notDetermined, .unavailable: return palette.secondaryText
            }
        }()
        HStack(spacing: 4) {
            Circle().fill(color).frame(width: 7, height: 7)
            Text(Strings.Permissions.statusLabel(status))
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundStyle(color)
        }
    }

    // MARK: - Step 3: First Task

    @ViewBuilder
    private func firstTaskStep(palette: SurfacePalette) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(Strings.FirstRun.firstTaskHeading)
                .font(.system(size: 17, weight: .semibold))
                .foregroundStyle(palette.primaryText)
            Text(Strings.FirstRun.firstTaskSubtitle)
                .font(.system(size: 13))
                .foregroundStyle(palette.secondaryText)
        }

        VStack(alignment: .leading, spacing: 12) {
            AdaptiveTextField(placeholder: Strings.FirstRun.taskPlaceholder, text: $taskDraft)

            VStack(alignment: .leading, spacing: 6) {
                ForEach([
                    Strings.FirstRun.exampleOne,
                    Strings.FirstRun.exampleTwo,
                    Strings.FirstRun.exampleThree,
                ], id: \.self) { example in
                    Button {
                        taskDraft = example
                    } label: {
                        HStack(spacing: 8) {
                            Image(systemName: "arrow.turn.down.right")
                                .font(.system(size: 11))
                                .foregroundStyle(Color.accentColor)
                            Text(example)
                                .font(.system(size: 12.5))
                                .foregroundStyle(palette.primaryText)
                            Spacer()
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 7)
                        .background(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .fill(palette.subtleFill)
                        )
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .padding(16)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(palette.cardSurface)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(palette.border, lineWidth: palette.borderWidth)
        )
    }

    // MARK: - Footer

    @ViewBuilder
    private func footerBar(palette: SurfacePalette) -> some View {
        HStack {
            if step != .model {
                Button(Strings.FirstRun.back) {
                    if let prev = FirstRunStep(rawValue: step.rawValue - 1) {
                        step = prev
                    }
                }
                .buttonStyle(.bordered)
            }

            Spacer()

            switch step {
            case .model:
                Button(Strings.FirstRun.next) {
                    saveModelSelection()
                    step = .permissions
                }
                .buttonStyle(.borderedProminent)

            case .permissions:
                Button(Strings.FirstRun.next) {
                    step = .firstTask
                }
                .buttonStyle(.borderedProminent)

            case .firstTask:
                Button(Strings.FirstRun.finish) {
                    completeOnboarding(task: nil)
                }
                .buttonStyle(.bordered)

                let trimmed = taskDraft.trimmingCharacters(in: .whitespacesAndNewlines)
                Button(Strings.FirstRun.runTask) {
                    completeOnboarding(task: trimmed.isEmpty ? nil : trimmed)
                }
                .buttonStyle(.borderedProminent)
                .disabled(trimmed.isEmpty)
            }
        }
        .padding(.horizontal, 22)
        .padding(.vertical, 12)
        .background(palette.sidebarBackground)
    }

    @ViewBuilder
    private func labeledRow<Content: View>(
        _ title: String,
        palette: SurfacePalette,
        @ViewBuilder content: () -> Content
    ) -> some View {
        HStack(alignment: .top, spacing: 12) {
            Text(title)
                .font(.system(size: 12.5, weight: .medium))
                .foregroundStyle(palette.primaryText)
                .frame(width: 96, alignment: .leading)
                .padding(.top, 4)
            content()
                .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    @ViewBuilder
    private func testStatusView(_ state: ProviderTestState, palette: SurfacePalette) -> some View {
        if state.isTesting {
            HStack(spacing: 6) {
                ProgressView().controlSize(.small)
                Text(Strings.Settings.Models.testing)
                    .font(.system(size: 12))
                    .foregroundStyle(palette.secondaryText)
            }
        } else if let error = state.error {
            Text(error)
                .font(.system(size: 12))
                .foregroundStyle(palette.danger)
                .lineLimit(2)
        } else if let latency = state.latencyMs {
            Text(Strings.Settings.Models.testSucceeded(latencyMs: latency))
                .font(.system(size: 12, weight: .medium))
                .monospacedDigit()
                .foregroundStyle(palette.success)
        }
    }

    private func saveModelSelection() {
        let providerId = selectedPreset.defaultProviderId
        let baseUrl = selectedPreset == .custom ? customBaseUrl.trimmingCharacters(in: .whitespacesAndNewlines) : selectedPreset.defaultBaseUrl
        let style = selectedPreset == .custom ? customApiStyle : selectedPreset.defaultApiStyle
        let provider = Provider(
            id: providerId,
            style: style,
            baseUrl: baseUrl,
            keyEnv: nil,
            keyless: selectedPreset.defaultKeyless
        )

        viewModel.updateConfig { config in
            if let index = config.providers.firstIndex(where: { $0.id == providerId }) {
                config.providers[index] = provider
            } else {
                config.providers.append(provider)
            }
            config.agent.provider = providerId
            config.agent.model = modelName.trimmingCharacters(in: .whitespacesAndNewlines)
        }

        let trimmedKey = apiKeyInput.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedKey.isEmpty {
            viewModel.setKey(provider: providerId, key: trimmedKey)
        }
    }

    private func completeOnboarding(task: String?) {
        saveModelSelection()
        viewModel.updateConfig { config in
            config.general.onboarded = true
        }
        onFinish(task)
    }
}
