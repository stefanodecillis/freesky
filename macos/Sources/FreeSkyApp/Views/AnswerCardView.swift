import SwiftUI

/// What the user wanted to know, on a card of its own that stays until they close it or ask for
/// something else.
public struct AnswerCardView: View {
    public static let width: CGFloat = 460

    let answer: Answer
    /// Longer answers scroll.
    let maxTextHeight: CGFloat
    let onCopy: () -> Void
    let onClose: () -> Void

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast

    public init(
        answer: Answer,
        maxTextHeight: CGFloat = 520,
        onCopy: @escaping () -> Void = {},
        onClose: @escaping () -> Void = {}
    ) {
        self.answer = answer
        self.maxTextHeight = maxTextHeight
        self.onCopy = onCopy
        self.onClose = onClose
    }

    public var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)
        VStack(alignment: .leading, spacing: 10) {
            if !answer.question.isEmpty {
                Text(answer.question)
                    .font(.system(size: 12))
                    .foregroundStyle(palette.secondaryText)
                    .lineLimit(2)
            }
            // As high as the text, up to the limit, and from there on it scrolls.
            ViewThatFits(in: .vertical) {
                text(palette)
                ScrollView { text(palette) }
            }
            .frame(maxHeight: maxTextHeight)
            HStack(spacing: 10) {
                Spacer()
                button(Strings.Answer.copy, prominent: false, palette: palette, action: onCopy)
                button(Strings.Answer.close, prominent: true, palette: palette, action: onClose)
            }
        }
        .padding(16)
        .frame(width: Self.width, alignment: .leading)
        .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(palette.panelSurface))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(palette.border, lineWidth: palette.borderWidth)
        )
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
    }

    private func text(_ palette: SurfacePalette) -> some View {
        Text(Self.styled(answer.text))
            .font(.system(size: 14))
            .lineSpacing(3)
            .foregroundStyle(palette.primaryText)
            .textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// Bold and links as models like to write them. Lines stay as they are.
    static func styled(_ text: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        return (try? AttributedString(markdown: text, options: options)) ?? AttributedString(text)
    }

    private func button(
        _ title: String, prominent: Bool, palette: SurfacePalette, action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: 13, weight: prominent ? .semibold : .medium))
                .foregroundStyle(prominent ? Color.white : palette.primaryText)
                .padding(.horizontal, 14)
                .padding(.vertical, 7)
                .background(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .fill(prominent ? Color.accentColor : palette.subtleFill)
                )
        }
        .buttonStyle(.plain)
        .accessibilityLabel(title)
    }
}
