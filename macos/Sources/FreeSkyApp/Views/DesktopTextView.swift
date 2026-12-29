import AppKit
import SwiftUI

/// An answer on the screen itself: the whole of it is what is written on, without a window or a box around
/// the text. If something is pointed out on the screen as well, that stays bright, and only what is right
/// behind the letters darkens.
struct DesktopTextView: View {
    /// The room around the text, for the dark to fade away if it does not take the whole screen.
    nonisolated static let haze: CGFloat = 90
    /// Dark enough for what is behind it not to be read along with the answer.
    nonisolated static let darkness = 0.9

    enum Place: Equatable {
        /// `isAtTheRight`: beside the bar at the left.
        case wholeScreen(margin: CGFloat, isAtTheRight: Bool)
        case besideDrawings
    }

    let writing: DesktopWriting
    let place: Place
    /// A click on nothing but the dark.
    let onBeside: () -> Void

    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    var body: some View {
        switch place {
        case .wholeScreen(let margin, let isAtTheRight):
            ZStack(alignment: isAtTheRight ? .trailing : .leading) {
                // Blurred, nothing can be read behind it, and more of the screen may shine through. Only the
                // window server can do that, so a picture has to be darker.
                if !isStaticPreviewRender { BlurredScreen().accessibilityHidden(true) }
                Haze.color.opacity(isStaticPreviewRender ? Self.darkness : 0.78)
                    .contentShape(Rectangle())
                    .onTapGesture(perform: onBeside)
                    .accessibilityHidden(true)
                writing.padding(.horizontal, margin - DesktopWriting.reach)
            }
        case .besideDrawings:
            writing
                .padding(Self.haze - DesktopWriting.reach)
                .background(Haze(fade: Self.haze))
        }
    }
}

/// The text with the button to close it.
struct DesktopWriting: View {
    /// So much around the text still belongs to it for the pointer: the button is there.
    nonisolated static let reach: CGFloat = 30
    /// From a few words to a page. The largest that fits is taken. The first two are only for a fact.
    nonisolated static let sizes: [CGFloat] = [92, 74, 58, 49, 41, 35, 29, 24]
    /// Where a scrolling text fades out instead of being cut through a line.
    private static let scrollFade: CGFloat = 26

    let content: DesktopText
    let size: CGFloat
    /// Set if the text is longer than the screen even in the smallest letters. Then it scrolls.
    var scrollHeight: CGFloat?
    var onHover: (Bool) -> Void = { _ in }
    var onClose: () -> Void = {}
    /// As measured, or it would take all the room there is.
    private var width: CGFloat?

    init(
        content: DesktopText, size: CGFloat, scrollHeight: CGFloat? = nil,
        onHover: @escaping (Bool) -> Void = { _ in }, onClose: @escaping () -> Void = {}
    ) {
        (self.content, self.size, self.scrollHeight) = (content, size, scrollHeight)
        (self.onHover, self.onClose) = (onHover, onClose)
    }

    func wide(_ width: CGFloat) -> Self {
        var view = self
        view.width = width
        return view
    }

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender
    @State private var isWritten = false
    @State private var isHovered = false

    var body: some View {
        Group {
            if let scrollHeight {
                ScrollView {
                    lines
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.vertical, Self.scrollFade)
                }
                .frame(height: scrollHeight)
                .mask(scrollMask)
            } else {
                lines
            }
        }
        .padding(Self.reach)
        .frame(width: width, alignment: .leading)
        .contentShape(Rectangle())
        .overlay(alignment: .topLeading) {
            CornerButton(label: Strings.DesktopText.close, isShown: isHovered, action: onClose).offset(x: 2, y: 2)
        }
        .onPointer { isInside in
            isHovered = isInside
            onHover(isInside)
        }
        .onAppear { isWritten = true }
    }

    private var scrollMask: some View {
        VStack(spacing: 0) {
            LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom).frame(height: Self.scrollFade)
            Color.black
            LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom).frame(height: Self.scrollFade)
        }
    }

    private var lines: some View {
        let blocks = content.blocks
        // All points begin at the same place, also when their numbers have one and two digits.
        let widestMark = blocks.reduce("") { widest, block in
            if case .point(let mark, _) = block, mark.count > widest.count { mark } else { widest }
        }
        return VStack(alignment: .leading, spacing: size * 0.5) {
            ForEach(Array(blocks.enumerated()), id: \.offset) { index, block in
                line(block, widestMark: widestMark)
                    .opacity(isWritten || reduceMotion || isStaticPreviewRender ? 1 : 0)
                    .animation(.easeOut(duration: 0.26).delay(0.05 * Double(min(index, 8))), value: isWritten)
            }
        }
        .foregroundStyle(Color.white)
        .multilineTextAlignment(.leading)
        .shadow(color: .black.opacity(0.55), radius: 5, y: 1)
        // Not combined, or nobody could reach the button of a command.
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder
    private func line(_ block: DesktopText.Block, widestMark: String) -> some View {
        switch block {
        case .fact(let text):
            // If a part of it is meant to stand out, the rest must not.
            words(text, size: size, weight: text.contains("**") ? .regular : .bold)
        case .title(let text):
            words(text, size: size * 1.22, weight: .bold)
        case .point(let mark, let text):
            HStack(alignment: .firstTextBaseline, spacing: size * 0.5) {
                ZStack(alignment: .trailingFirstTextBaseline) {
                    Text(widestMark).hidden()
                    Text(mark)
                }
                .font(.system(size: size, weight: .bold).monospacedDigit())
                .foregroundStyle(BarStyle.lightViolet)
                words(text, size: size, weight: .regular)
            }
        case .text(let text):
            words(text, size: size, weight: .regular)
        case .aside(let text):
            words(text, size: size * 0.62, weight: .regular).opacity(0.82)
        case .table(let rows):
            TableLayout(columns: rows.first?.count ?? 0, columnSpacing: size * 1.2, rowSpacing: size * 0.4) {
                ForEach(Array(rows.enumerated()), id: \.offset) { number, row in
                    ForEach(Array(row.enumerated()), id: \.offset) { _, cell in
                        words(cell, size: size, weight: number == 0 ? .bold : .regular)
                            .foregroundStyle(number == 0 ? BarStyle.lightViolet : Color.white)
                    }
                }
            }
        case .code(let code):
            Text(code)
                .font(.system(size: size * 0.72, design: .monospaced))
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .padding(size * 0.55)
                // For the button to copy it.
                .padding(.trailing, 34)
                .background {
                    let shape = RoundedRectangle(cornerRadius: size * 0.4, style: .continuous)
                    shape.fill(Color(red: 0.12, green: 0.133, blue: 0.17)).overlay(shape.strokeBorder(Color.white.opacity(0.12)))
                }
                .modifier(Copyable(code: code))
        }
    }

    private func words(_ text: String, size: CGFloat, weight: Font.Weight) -> some View {
        Text(Self.styled(text))
            .font(.system(size: size, weight: weight))
            .textSelection(.enabled)
            .fixedSize(horizontal: false, vertical: true)
    }

    /// Bold and code as models like to write them.
    static func styled(_ text: String) -> AttributedString {
        let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        return (try? AttributedString(markdown: text, options: options)) ?? AttributedString(text)
    }
}

/// Whatever is behind the window, out of focus.
private struct BlurredScreen: NSViewRepresentable {
    func makeNSView(context: Context) -> NSVisualEffectView {
        let view = NSVisualEffectView()
        view.material = .fullScreenUI
        view.blendingMode = .behindWindow
        view.state = .active
        view.appearance = NSAppearance(named: .darkAqua)
        return view
    }

    func updateNSView(_ view: NSVisualEffectView, context: Context) {}
}

/// A button to copy it, for whoever reaches for it, like the one to close.
private struct Copyable: ViewModifier {
    let code: String
    @State private var isHovered = false
    @State private var hasCopied = false
    @FocusState private var isFocused: Bool

    func body(content: Content) -> some View {
        let isShown = isHovered || isFocused || hasCopied
        content
            .overlay(alignment: .topTrailing) {
                Button {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(code, forType: .string)
                    hasCopied = true
                    Announcement.say(Strings.Edit.copied, isUrgent: false)
                } label: {
                    Image(systemName: hasCopied ? "checkmark" : "doc.on.doc")
                        .font(.system(size: 14, weight: .semibold))
                        .frame(width: 32, height: 32)
                        .background(Circle().fill(Color(white: 0.27)))
                }
                .buttonStyle(.onDark(isFilled: false))
                .focused($isFocused)
                .help(Strings.Edit.copy)
                .accessibilityLabel(hasCopied ? Strings.Edit.copied : Strings.Edit.copy)
                .opacity(isShown ? 1 : 0.002)
                .padding(6)
            }
            .onPointer { isHovered = $0 }
            .task(id: hasCopied) {
                guard hasCopied else { return }
                try? await Task.sleep(for: .seconds(1.4))
                hasCopied = false
            }
    }
}

/// Short columns take what they need, and leave the rest to the long ones. `Grid` offers all of them the
/// same, and breaks the lines of a long one beside empty room.
private struct TableLayout: Layout {
    let columns: Int
    let columnSpacing: CGFloat
    let rowSpacing: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let widths = widths(in: proposal.width, subviews)
        let rows = rows(widths, subviews)
        return CGSize(
            width: widths.reduce(0, +) + columnSpacing * CGFloat(max(0, columns - 1)),
            height: rows.map { $0.above + $0.below }.reduce(0, +) + rowSpacing * CGFloat(max(0, rows.count - 1))
        )
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let widths = widths(in: bounds.width, subviews)
        var y = bounds.minY
        for (number, row) in rows(widths, subviews).enumerated() {
            var x = bounds.minX
            for (column, width) in widths.enumerated() {
                let (cell, room) = (subviews[number * columns + column], ProposedViewSize(width: width, height: nil))
                let line = cell.dimensions(in: room)[VerticalAlignment.firstTextBaseline]
                cell.place(at: CGPoint(x: x, y: y + row.above - line), anchor: .topLeading, proposal: room)
                x += width + columnSpacing
            }
            y += row.above + row.below + rowSpacing
        }
    }

    private func widths(in whole: CGFloat?, _ cells: Subviews) -> [CGFloat] {
        guard columns > 0 else { return [] }
        let wanted = (0..<columns).map { column in
            stride(from: column, to: cells.count, by: columns).map { ceil(cells[$0].sizeThatFits(.unspecified).width) }.max() ?? 0
        }
        guard let whole else { return wanted }
        var rest = max(0, whole - columnSpacing * CGFloat(columns - 1))
        var widths = wanted
        // The shortest first: what it does not need is for those after it.
        for (done, column) in wanted.indices.sorted(by: { wanted[$0] < wanted[$1] }).enumerated() {
            widths[column] = min(wanted[column], rest / CGFloat(columns - done))
            rest -= widths[column]
        }
        return widths
    }

    /// How far each row reaches above and below the line on which its first words stand.
    private func rows(_ widths: [CGFloat], _ cells: Subviews) -> [(above: CGFloat, below: CGFloat)] {
        guard columns > 0 else { return [] }
        return stride(from: 0, to: cells.count, by: columns).map { first in
            let sizes = widths.enumerated().map { column, width in
                cells[first + column].dimensions(in: ProposedViewSize(width: width, height: nil))
            }
            return (
                sizes.map { $0[VerticalAlignment.firstTextBaseline] }.max() ?? 0,
                sizes.map { $0.height - $0[VerticalAlignment.firstTextBaseline] }.max() ?? 0
            )
        }
    }
}

/// Dark enough behind the text for white letters on a white window, and gone at the edge.
private struct Haze: View {
    let fade: CGFloat

    static let color = Color(red: 0.04, green: 0.047, blue: 0.067)
    private static let gradient = Gradient(stops: (0...16).map { step in
        let t = Double(step) / 16
        return .init(color: color.opacity(DesktopTextView.darkness * (1 - t * t * (3 - 2 * t))), location: t)
    })

    var body: some View {
        Canvas { context, whole in
            let (w, h, r) = (whole.width, whole.height, fade)
            context.fill(
                Path(CGRect(x: r, y: r, width: w - 2 * r, height: h - 2 * r)),
                with: .color(Self.color.opacity(DesktopTextView.darkness))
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
