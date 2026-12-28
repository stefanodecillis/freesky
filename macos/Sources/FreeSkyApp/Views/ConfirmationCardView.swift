import FreeSkyKit
import SwiftUI

/// Splits the core's multi-line confirmation message into the first-line headline (what would
/// happen) and the remaining detail lines (why it matters and the agent's reason).
public struct ConfirmationMessageParts: Equatable, Sendable {
    public let headline: String
    public let details: [String]

    public static func parse(_ message: String) -> ConfirmationMessageParts {
        let lines = message
            .split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
        guard let first = lines.first else {
            return ConfirmationMessageParts(headline: message, details: [])
        }
        return ConfirmationMessageParts(headline: first, details: Array(lines.dropFirst()))
    }
}

public struct ConfirmationCardView: View {
    /// In line with the pill it hangs from.
    public static let width: CGFloat = FloatingPanelView.pillWidth

    let confirmation: PendingConfirmation
    let isInteractive: Bool
    /// It hears a yes or no as well.
    let isListening: Bool
    /// The window the agent works in as it last saw it, if the question is about a step inside an
    /// application: something of the user's may lie over it.
    let place: NSImage?
    let onDontAllow: () -> Void
    let onAllowOnce: () -> Void

    public init(
        confirmation: PendingConfirmation,
        isInteractive: Bool,
        isListening: Bool,
        place: NSImage? = nil,
        onDontAllow: @escaping () -> Void,
        onAllowOnce: @escaping () -> Void
    ) {
        self.confirmation = confirmation
        self.isInteractive = isInteractive
        self.isListening = isListening
        self.place = place
        self.onDontAllow = onDontAllow
        self.onAllowOnce = onAllowOnce
    }

    public var body: some View {
        let shape = RoundedRectangle(cornerRadius: 18, style: .continuous)
        let accent = Self.accent(confirmation.risk)
        let parts = ConfirmationMessageParts.parse(confirmation.message)

        VStack(alignment: .leading, spacing: 9) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Image(systemName: riskIcon(confirmation.risk))
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(accent)
                    .accessibilityHidden(true)
                Text(parts.headline)
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Color.white)
                    .fixedSize(horizontal: false, vertical: true)
            }
            VStack(alignment: .leading, spacing: 3) {
                ForEach(Array(parts.details.enumerated()), id: \.offset) { _, line in
                    Text(line).fixedSize(horizontal: false, vertical: true)
                }
                Text(Strings.Confirmation.explanationLine(confirmation.risk))
                    .fixedSize(horizontal: false, vertical: true)
                    .opacity(0.75)
                if isListening {
                    Text(Strings.Confirmation.byVoice)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.top, 3)
                }
            }
            .font(.system(size: 12))
            .foregroundStyle(Color.white.opacity(0.78))
            if let place {
                let frame = RoundedRectangle(cornerRadius: 8, style: .continuous)
                Image(nsImage: place)
                    .resizable()
                    .aspectRatio(contentMode: .fit)
                    .frame(maxWidth: .infinity)
                    .clipShape(frame)
                    .overlay(frame.strokeBorder(Color.white.opacity(0.18), lineWidth: 1))
                    .padding(.top, 2)
                    .accessibilityLabel(Strings.Lab.picture)
            }
            HStack(spacing: 8) {
                Spacer()
                button(Strings.Confirmation.allowOnce, isDefault: false, action: onAllowOnce)
                button(Strings.Confirmation.dontAllow, isDefault: true, action: onDontAllow)
            }
            .padding(.top, 3)
            .opacity(isInteractive ? 1 : 0.55)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 13)
        .frame(width: Self.width, alignment: .leading)
        .background(shape.fill(BarStyle.surface))
        .overlay(shape.strokeBorder(accent, lineWidth: 1.5))
        .environment(\.colorScheme, .dark)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Strings.Confirmation.title)
    }

    private func button(_ title: String, isDefault: Bool, action: @escaping () -> Void) -> some View {
        Button {
            guard isInteractive else { return }
            action()
        } label: {
            Text(title)
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(isDefault ? BarStyle.ink : Color.white)
                .padding(.horizontal, 14)
                .padding(.vertical, 6)
                .background(Capsule().fill(Color.white.opacity(isDefault ? 1 : 0.14)))
                .overlay(Capsule().strokeBorder(Color.white.opacity(0.25), lineWidth: isDefault ? 0 : 1))
                .contentShape(Capsule())
        }
        .buttonStyle(.area)
        .disabled(!isInteractive)
        .accessibilityLabel(title)
        .accessibilityAddTraits(isDefault ? .isSelected : [])
    }

    private static func accent(_ risk: Risk) -> Color {
        switch risk {
        case .observe, .navigate, .edit, .communicate, .agree, .purchase: BarStyle.amber
        case .delete, .credential, .security, .privileged: BarStyle.red
        }
    }

    private func riskIcon(_ risk: Risk) -> String {
        switch risk {
        case .observe, .navigate, .edit:
            return "info.circle.fill"
        case .communicate:
            return "paperplane.fill"
        case .agree:
            return "signature"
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
