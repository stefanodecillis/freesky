import FreeSkyKit
import SwiftUI

struct VoiceSettingsView: View {
    @Bindable var viewModel: AppViewModel

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)
        let micStatus = viewModel.permissions[.microphone] ?? .notDetermined

        VStack(alignment: .leading, spacing: 16) {
            SettingsCard {
                VStack(alignment: .leading, spacing: 14) {
                    VStack(alignment: .leading, spacing: 4) {
                        Toggle(Strings.Settings.Voice.listenOnOpen, isOn: Binding(
                            get: { viewModel.config.voice.listenOnOpen },
                            set: { next in viewModel.updateConfig { $0.voice.listenOnOpen = next } }
                        ))
                        .font(.system(size: 13, weight: .medium))

                        Text(Strings.Settings.Voice.listenOnOpenHint)
                            .font(.system(size: 12))
                            .foregroundStyle(palette.secondaryText)
                    }

                    Divider().overlay(palette.separator)

                    VStack(alignment: .leading, spacing: 4) {
                        Toggle(Strings.Settings.Voice.speakReplies, isOn: Binding(
                            get: { viewModel.config.voice.speakReplies },
                            set: { next in viewModel.updateConfig { $0.voice.speakReplies = next } }
                        ))
                        .font(.system(size: 13, weight: .medium))

                        Text(Strings.Settings.Voice.speakRepliesHint)
                            .font(.system(size: 12))
                            .foregroundStyle(palette.secondaryText)
                    }

                    Divider().overlay(palette.separator)

                    HStack(spacing: 12) {
                        Text(Strings.Settings.Voice.voiceName)
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(palette.primaryText)
                            .frame(width: 110, alignment: .leading)

                        AdaptiveTextField(
                            placeholder: Strings.Settings.Voice.voicePlaceholder,
                            text: Binding(
                                get: { viewModel.config.voice.voice ?? "" },
                                set: { next in
                                    let trimmed = next.trimmingCharacters(in: .whitespacesAndNewlines)
                                    viewModel.updateConfig { $0.voice.voice = trimmed.isEmpty ? nil : trimmed }
                                }
                            )
                        )
                    }
                }
            }

            SettingsCard(title: Strings.Settings.Voice.microphonePermission) {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(Strings.Permissions.statusLabel(micStatus))
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(micStatus == .granted ? palette.success : palette.secondaryText)
                        Text(Strings.Permissions.microphoneDetail)
                            .font(.system(size: 12))
                            .foregroundStyle(palette.secondaryText)
                    }
                    Spacer()
                    if micStatus == .denied {
                        Button(Strings.Permissions.openSettings) {
                            viewModel.openPermissionSettings(.microphone)
                        }
                        .buttonStyle(.bordered)
                    } else if micStatus != .granted {
                        Button(Strings.Permissions.grant) {
                            viewModel.requestPermission(.microphone)
                        }
                        .buttonStyle(.borderedProminent)
                    }
                }
            }
        }
    }
}
