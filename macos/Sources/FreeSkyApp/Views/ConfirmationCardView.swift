import FreeSkyKit
import SwiftUI

public struct ConfirmationCardView: View {
    public static let width: CGFloat = 410

    let confirmation: PendingConfirmation
    let isInteractive: Bool
    let onDontAllow: () -> Void
    let onAllowOnce: () -> Void

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast

    public init(
        confirmation: PendingConfirmation,
        isInteractive: Bool,
        onDontAllow: @escaping () -> Void,
        onAllowOnce: @escaping () -> Void
    ) {
        self.confirmation = confirmation
        self.isInteractive = isInteractive
        self.onDontAllow = onDontAllow
        self.onAllowOnce = onAllowOnce
    }

    public var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)
        let accent = riskColor(confirmation.risk, palette: palette)

        VStack(alignment: .leading, spacing: 0) {
            Rectangle()
                .fill(accent)
                .frame(height: 4)

            VStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 8) {
                    Image(systemName: riskIcon(confirmation.risk))
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(accent)
                        .accessibilityHidden(true)

                    Text(Strings.Confirmation.title)
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(palette.primaryText)

                    Spacer()
                }

                Text(confirmation.message)
                    .font(.system(size: 13.5, weight: .medium))
                    .foregroundStyle(palette.primaryText)
                    .fixedSize(horizontal: false, vertical: true)

                Text(Strings.Confirmation.explanationLine(confirmation.risk))
                    .font(.system(size: 12))
                    .foregroundStyle(palette.secondaryText)
                    .fixedSize(horizontal: false, vertical: true)

                Divider()
                    .overlay(palette.separator)

                HStack(spacing: 10) {
                    if !isInteractive {
                        Text(Strings.Confirmation.waitingBriefMoment)
                            .font(.system(size: 11.5))
                            .foregroundStyle(palette.secondaryText)
                    }

                    Spacer()

                    Button {
                        guard isInteractive else { return }
                        onAllowOnce()
                    } label: {
                        Text(Strings.Confirmation.allowOnce)
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(palette.primaryText)
                            .padding(.horizontal, 14)
                            .padding(.vertical, 7)
                            .background(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .fill(palette.subtleFill)
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .strokeBorder(palette.border, lineWidth: palette.borderWidth)
                            )
                    }
                    .buttonStyle(.plain)
                    .disabled(!isInteractive)
                    .accessibilityLabel(Strings.Confirmation.allowOnce)

                    Button {
                        guard isInteractive else { return }
                        onDontAllow()
                    } label: {
                        Text(Strings.Confirmation.dontAllow)
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(Color.white)
                            .padding(.horizontal, 14)
                            .padding(.vertical, 7)
                            .background(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .fill(Color.accentColor)
                            )
                    }
                    .buttonStyle(.plain)
                    .disabled(!isInteractive)
                    .accessibilityLabel(Strings.Confirmation.dontAllow)
                    .accessibilityAddTraits(.isSelected)
                }
                .opacity(isInteractive ? 1.0 : 0.65)
            }
            .padding(16)
        }
        .frame(width: Self.width)
        .background(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .fill(palette.panelSurface)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(accent.opacity(contrast == .increased ? 0.9 : 0.45), lineWidth: contrast == .increased ? 2.0 : 1.25)
        )
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .shadow(color: Color.black.opacity(colorScheme == .dark ? 0.55 : 0.22), radius: 20, y: 8)
    }

    private func riskColor(_ risk: Risk, palette: SurfacePalette) -> Color {
        switch risk {
        case .observe, .navigate, .edit:
            return Color.accentColor
        case .communicate, .purchase:
            return palette.warning
        case .delete, .credential, .security, .privileged:
            return palette.danger
        }
    }

    private func riskIcon(_ risk: Risk) -> String {
        switch risk {
        case .observe, .navigate, .edit:
            return "info.circle.fill"
        case .communicate:
            return "paperplane.fill"
        case .purchase:
            return "creditcard.fill"
        case .delete:
            return "trash.fill"
        case .credential:
            return "key.fill"
        case .security:
            return "lock.shield.fill"
        case .privileged:
            return "exclamationmark.shield.fill"
        }
    }
}
