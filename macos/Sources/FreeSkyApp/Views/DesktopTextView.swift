import SwiftUI

/// Large white letters on a dark haze, without a window around them.
public struct DesktopTextView: View {
    /// The room the haze needs around the text to fade away.
    public static let haze: CGFloat = 90
    /// From a few words to a page. The largest that fits is taken.
    public static let sizes: [CGFloat] = [46, 39, 33, 28, 24, 21]

    /// Where a scrolling text fades out instead of being cut through a line.
    private static let scrollFade: CGFloat = 26

    let content: DesktopText
    let size: CGFloat
    /// Set if the text is longer than the screen even in the smallest letters. Then it scrolls.
    let scrollHeight: CGFloat?
    let onCopy: () -> Void
    let onClose: () -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender
    @State private var isWritten = false

    public init(
        content: DesktopText,
        size: CGFloat,
        scrollHeight: CGFloat? = nil,
        onCopy: @escaping () -> Void = {},
        onClose: @escaping () -> Void = {}
    ) {
        self.content = content
        self.size = size
        self.scrollHeight = scrollHeight
        self.onCopy = onCopy
        self.onClose = onClose
    }

    private var isAnswer: Bool { content.kind == .answer }

    public var body: some View {
        VStack(alignment: isAnswer ? .leading : .center, spacing: 14) {
            if let scrollHeight {
                ScrollView {
                    lines
                        .frame(maxWidth: .infinity, alignment: isAnswer ? .leading : .center)
                        .padding(.vertical, Self.scrollFade)
                }
                .frame(height: scrollHeight)
                .mask(scrollMask)
            } else {
                lines
            }
            HStack(spacing: 10) {
                if isAnswer {
                    button(Strings.DesktopText.copy, action: onCopy)
                }
                button(Strings.DesktopText.close, action: onClose)
            }
        }
        .padding(Self.haze)
        .background(Haze(fade: Self.haze))
        .onAppear { isWritten = true }
    }

    private var scrollMask: some View {
        VStack(spacing: 0) {
            LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom).frame(height: Self.scrollFade)
            Color.black
            LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom).frame(height: Self.scrollFade)
        }
    }

    /// All points begin at the same place, also when their numbers have one and two digits.
    private var widestMark: String {
        content.blocks.reduce("") { widest, block in
            if case .point(let mark, _) = block, mark.count > widest.count { mark } else { widest }
        }
    }

    private var lines: some View {
        VStack(alignment: isAnswer ? .leading : .center, spacing: size * 0.5) {
            ForEach(Array(content.blocks.enumerated()), id: \.offset) { index, block in
                line(block)
                    .opacity(isWritten || reduceMotion || isStaticPreviewRender ? 1 : 0)
                    .animation(.easeOut(duration: 0.26).delay(0.05 * Double(min(index, 8))), value: isWritten)
            }
        }
        .foregroundStyle(Color.white)
        .multilineTextAlignment(isAnswer ? .leading : .center)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private func line(_ block: DesktopText.Block) -> some View {
        switch block {
        case .title(let text):
            words(text, size: size * 1.22, weight: .bold)
        case .point(let mark, let text):
            HStack(alignment: .firstTextBaseline, spacing: size * 0.5) {
                ZStack(alignment: .trailingFirstTextBaseline) {
                    Text(widestMark).hidden()
                    Text(mark)
                }
                .font(.system(size: size, weight: .bold).monospacedDigit())
                .foregroundStyle(Color(red: 0.77, green: 0.65, blue: 1.0))
                words(text, size: size, weight: .regular)
            }
        case .text(let text):
            words(text, size: size, weight: .regular)
        case .source(let text):
            words(text, size: size * 0.62, weight: .regular).opacity(0.78)
        }
    }

    private func words(_ text: String, size: CGFloat, weight: Font.Weight) -> some View {
        Text(Self.styled(text))
            .font(.system(size: size, weight: weight))
            .textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true)
    }

    /// Bold as models like to write it.
    static func styled(_ text: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        return (try? AttributedString(markdown: text, options: options)) ?? AttributedString(text)
    }

    private func button(_ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(Color.white)
                .padding(.horizontal, 16)
                .padding(.vertical, 7)
                .background(Capsule().fill(Color.white.opacity(0.12)))
                .overlay(Capsule().strokeBorder(Color.white.opacity(0.4), lineWidth: 1))
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(title)
    }
}

/// Dark enough behind the text for white letters on a white window, and gone at the edge.
private struct Haze: View {
    let fade: CGFloat

    private static let color = Color(red: 0.04, green: 0.047, blue: 0.067)
    private static let gradient = Gradient(stops: (0...16).map { step in
        let t = Double(step) / 16
        return .init(color: color.opacity(0.88 * (1 - t * t * (3 - 2 * t))), location: t)
    })

    var body: some View {
        Canvas { context, whole in
            let (w, h, r) = (whole.width, whole.height, fade)
            context.fill(
                Path(CGRect(x: r, y: r, width: w - 2 * r, height: h - 2 * r)), with: .color(Self.color.opacity(0.88))
            )
            let edges: [(CGRect, CGPoint, CGPoint)] = [
                (CGRect(x: 0, y: r, width: r, height: h - 2 * r), CGPoint(x: r, y: 0), CGPoint(x: 0, y: 0)),
                (CGRect(x: w - r, y: r, width: r, height: h - 2 * r), CGPoint(x: w - r, y: 0), CGPoint(x: w, y: 0)),
                (CGRect(x: r, y: 0, width: w - 2 * r, height: r), CGPoint(x: 0, y: r), CGPoint(x: 0, y: 0)),
                (CGRect(x: r, y: h - r, width: w - 2 * r, height: r), CGPoint(x: 0, y: h - r), CGPoint(x: 0, y: h)),
            ]
            for (area, from, to) in edges {
                context.fill(Path(area), with: .linearGradient(Self.gradient, startPoint: from, endPoint: to))
            }
            for (x, y, left, top) in [(r, r, 0, 0), (w - r, r, w - r, 0), (r, h - r, 0, h - r), (w - r, h - r, w - r, h - r)] {
                context.fill(
                    Path(CGRect(x: left, y: top, width: r, height: r)),
                    with: .radialGradient(Self.gradient, center: CGPoint(x: x, y: y), startRadius: 0, endRadius: r)
                )
            }
        }
        .accessibilityHidden(true)
    }
}
