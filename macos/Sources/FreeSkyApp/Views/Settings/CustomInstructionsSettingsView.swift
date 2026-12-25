import SwiftUI

struct CustomInstructionsSettingsView: View {
    @Bindable var viewModel: AppViewModel

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)
        let textBinding = Binding<String>(
            get: { viewModel.config.general.customInstructions },
            set: { next in viewModel.updateConfig { $0.general.customInstructions = next } }
        )

        SettingsCard(
            subtitle: Strings.Settings.Instructions.hint
        ) {
            VStack(alignment: .leading, spacing: 10) {
                Group {
                    if isStaticPreviewRender {
                        Text(textBinding.wrappedValue.isEmpty ? Strings.Settings.Instructions.hint : textBinding.wrappedValue)
                            .font(.system(size: 13))
                            .foregroundStyle(textBinding.wrappedValue.isEmpty ? palette.secondaryText : palette.primaryText)
                            .frame(maxWidth: .infinity, minHeight: 220, alignment: .topLeading)
                            .padding(10)
                    } else {
                        TextEditor(text: textBinding)
                            .font(.system(size: 13))
                            .scrollContentBackground(.hidden)
                            .padding(6)
                            .frame(minHeight: 220)
                    }
                }
                .background(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .fill(palette.inputSurface)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(palette.border, lineWidth: palette.borderWidth)
                )
                .accessibilityLabel(Strings.Settings.Instructions.heading)

                HStack {
                    Text(Strings.Settings.Instructions.characterCount(textBinding.wrappedValue.count))
                        .font(.system(size: 11.5))
                        .monospacedDigit()
                        .foregroundStyle(palette.secondaryText)

                    Spacer()

                    Button(Strings.Settings.Instructions.clear) {
                        textBinding.wrappedValue = ""
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .disabled(textBinding.wrappedValue.isEmpty)
                }
            }
        }
    }
}
