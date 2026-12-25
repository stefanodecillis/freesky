import SwiftUI

public struct SettingsView: View {
    public static let size = CGSize(width: 820, height: 580)

    @Bindable var viewModel: AppViewModel

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    public init(viewModel: AppViewModel) {
        self.viewModel = viewModel
    }

    public var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)

        HStack(spacing: 0) {
            sidebar(palette: palette)
            Divider().overlay(palette.separator)
            detailPane(palette: palette)
        }
        .frame(width: Self.size.width)
        .frame(minHeight: Self.size.height, maxHeight: isStaticPreviewRender ? nil : Self.size.height)
        .background(palette.windowBackground)
    }

    @ViewBuilder
    private func sidebar(palette: SurfacePalette) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(Strings.appName)
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(palette.secondaryText)
                .padding(.horizontal, 12)
                .padding(.top, 14)
                .padding(.bottom, 6)

            ForEach(SettingsSection.allCases) { section in
                let isSelected = viewModel.selectedSettingsSection == section
                Button {
                    viewModel.selectedSettingsSection = section
                } label: {
                    HStack(spacing: 9) {
                        Image(systemName: section.systemImage)
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(isSelected ? Color.white : Color.accentColor)
                            .frame(width: 18)
                        Text(section.title)
                            .font(.system(size: 13, weight: isSelected ? .semibold : .regular))
                            .foregroundStyle(isSelected ? Color.white : palette.primaryText)
                            .lineLimit(1)
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 7)
                    .background(
                        RoundedRectangle(cornerRadius: 7, style: .continuous)
                            .fill(isSelected ? Color.accentColor : Color.clear)
                    )
                }
                .buttonStyle(.plain)
                .accessibilityLabel(section.title)
                .accessibilityAddTraits(isSelected ? .isSelected : [])
            }

            Spacer()

            Text(Strings.Settings.savesImmediately)
                .font(.system(size: 11))
                .foregroundStyle(palette.secondaryText)
                .padding(.horizontal, 12)
                .padding(.bottom, 12)
        }
        .padding(.horizontal, 8)
        .frame(width: 214, alignment: .topLeading)
        .frame(maxHeight: .infinity)
        .background(palette.sidebarBackground)
    }

    @ViewBuilder
    private func detailPane(palette: SurfacePalette) -> some View {
        let _ = viewModel.configRevision
        AdaptiveScrollView {
            VStack(alignment: .leading, spacing: 18) {
                Text(viewModel.selectedSettingsSection.title)
                    .font(.system(size: 18, weight: .semibold))
                    .foregroundStyle(palette.primaryText)

                switch viewModel.selectedSettingsSection {
                case .models:
                    ModelsSettingsView(viewModel: viewModel)
                case .control:
                    ControlSettingsView(viewModel: viewModel)
                case .voice:
                    VoiceSettingsView(viewModel: viewModel)
                case .privacy:
                    PrivacySettingsView(viewModel: viewModel)
                case .safety:
                    SafetySettingsView(viewModel: viewModel)
                case .shortcuts:
                    ShortcutsSettingsView(viewModel: viewModel)
                case .instructions:
                    CustomInstructionsSettingsView(viewModel: viewModel)
                }
            }
            .padding(22)
            .frame(maxWidth: .infinity, alignment: .topLeading)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(palette.windowBackground)
    }
}

struct SettingsCard<Content: View>: View {
    let title: String?
    let subtitle: String?
    @ViewBuilder let content: () -> Content

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast

    init(title: String? = nil, subtitle: String? = nil, @ViewBuilder content: @escaping () -> Content) {
        self.title = title
        self.subtitle = subtitle
        self.content = content
    }

    var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)

        VStack(alignment: .leading, spacing: 12) {
            if title != nil || subtitle != nil {
                VStack(alignment: .leading, spacing: 3) {
                    if let title {
                        Text(title)
                            .font(.system(size: 13.5, weight: .semibold))
                            .foregroundStyle(palette.primaryText)
                    }
                    if let subtitle {
                        Text(subtitle)
                            .font(.system(size: 12))
                            .foregroundStyle(palette.secondaryText)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
            content()
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(palette.cardSurface)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(palette.border, lineWidth: palette.borderWidth)
        )
    }
}

struct SettingsLockedNotice: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast

    var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)

        HStack(spacing: 8) {
            Image(systemName: "lock.fill")
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundStyle(palette.secondaryText)
                .accessibilityHidden(true)

            Text(Strings.Settings.lockedWhileWorking)
                .font(.system(size: 12))
                .foregroundStyle(palette.secondaryText)
                .fixedSize(horizontal: false, vertical: true)

            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .background(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(palette.subtleFill)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(palette.border, lineWidth: palette.borderWidth)
        )
        .accessibilityElement(children: .combine)
    }
}
