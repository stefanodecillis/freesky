import FreeSkyKit
import SwiftUI

/// Layout helper shared between `OverlayView` and `OverlayWindowController` so the
/// click-target close button window aligns exactly with each rendered note card.
public enum OverlayNoteGeometry {
    public static let maxCardWidth: CGFloat = 240
    public static let minCardWidth: CGFloat = 140
    public static let closeButtonSize: CGFloat = 22
    public static let cardPadding: CGFloat = 10
    public static let edgeMargin: CGFloat = 12

    public static func cardOrigin(for anchor: CGPoint, displaySize: CGSize) -> CGPoint {
        let x = min(max(edgeMargin, anchor.x), max(edgeMargin, displaySize.width - maxCardWidth - edgeMargin))
        let y = min(max(edgeMargin, anchor.y), max(edgeMargin, displaySize.height - 96 - edgeMargin))
        return CGPoint(x: x, y: y)
    }

    public static func closeButtonFrame(for anchor: CGPoint, displaySize: CGSize) -> CGRect {
        let origin = cardOrigin(for: anchor, displaySize: displaySize)
        return CGRect(
            x: origin.x + maxCardWidth - closeButtonSize - 6,
            y: origin.y + 6,
            width: closeButtonSize,
            height: closeButtonSize
        )
    }
}

public struct OverlayView: View {
    let displayBounds: Rect
    let items: [OverlayItem]
    let agentCursor: Point?
    let onDismissNote: (UInt64) -> Void

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    public init(
        displayBounds: Rect,
        items: [OverlayItem],
        agentCursor: Point?,
        onDismissNote: @escaping (UInt64) -> Void = { _ in }
    ) {
        self.displayBounds = displayBounds
        self.items = items
        self.agentCursor = agentCursor
        self.onDismissNote = onDismissNote
    }

    public var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)
        let displaySize = CGSize(width: displayBounds.w, height: displayBounds.h)

        ZStack(alignment: .topLeading) {
            Color.clear

            ForEach(items) { item in
                switch item.shape {
                case .highlight(let bounds, let label):
                    highlightView(bounds: bounds, label: label, displaySize: displaySize, palette: palette)
                case .arrow(let from, let to, let label):
                    arrowView(from: from, to: to, label: label, palette: palette)
                case .note(let at, let text):
                    noteView(id: item.id, at: at, text: text, displaySize: displaySize, palette: palette)
                }
            }

            if let cursor = agentCursor, displayBounds.contains(cursor) {
                let local = CoordinateSpaceConverter.globalToDisplayLocal(point: cursor, displayBounds: displayBounds)
                AgentPointerView(palette: palette)
                    .offset(x: local.x - 1, y: local.y - 1)
                    .animation(reduceMotion ? nil : .easeInOut(duration: 0.18), value: cursor)
                    .accessibilityHidden(true)
            }
        }
        .frame(width: displaySize.width, height: displaySize.height, alignment: .topLeading)
        .clipped()
    }

    @ViewBuilder
    private func highlightView(bounds: Rect, label: String?, displaySize: CGSize, palette: SurfacePalette) -> some View {
        let local = CoordinateSpaceConverter.globalToDisplayLocal(rect: bounds, displayBounds: displayBounds)
        let intersects = local.maxX > 0 && local.maxY > 0 && local.minX < displaySize.width && local.minY < displaySize.height
        if intersects {
            ZStack(alignment: .topLeading) {
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .fill(Color.accentColor.opacity(colorScheme == .dark ? 0.18 : 0.12))
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(Color.accentColor, lineWidth: contrast == .increased ? 3.0 : 2.2)
                    )
                    .frame(width: max(8, local.width), height: max(8, local.height))
                    .offset(x: local.origin.x, y: local.origin.y)

                if let label, !label.isEmpty {
                    let placeAbove = local.origin.y >= 30
                    let badgeY = placeAbove ? local.origin.y - 26 : local.origin.y + 6
                    let badgeX = max(8, min(local.origin.x, displaySize.width - 140))
                    Text(label)
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(Color.white)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(
                            Capsule()
                                .fill(Color.accentColor)
                        )
                        .shadow(color: Color.black.opacity(0.25), radius: 4, y: 2)
                        .offset(x: badgeX, y: badgeY)
                }
            }
        }
    }

    @ViewBuilder
    private func arrowView(from: Point, to: Point, label: String?, palette: SurfacePalette) -> some View {
        let localFrom = CoordinateSpaceConverter.globalToDisplayLocal(point: from, displayBounds: displayBounds)
        let localTo = CoordinateSpaceConverter.globalToDisplayLocal(point: to, displayBounds: displayBounds)
        let strokeWidth: CGFloat = contrast == .increased ? 3.5 : 2.5

        ZStack(alignment: .topLeading) {
            Path { path in
                path.move(to: localFrom)
                path.addLine(to: localTo)
            }
            .stroke(Color.accentColor, style: StrokeStyle(lineWidth: strokeWidth, lineCap: .round, lineJoin: .round))

            ArrowHeadShape(from: localFrom, to: localTo, length: 12, width: 9)
                .fill(Color.accentColor)

            if let label, !label.isEmpty {
                let midX = (localFrom.x + localTo.x) / 2
                let midY = (localFrom.y + localTo.y) / 2
                Text(label)
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(palette.primaryText)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(
                        Capsule()
                            .fill(palette.panelSurface)
                            .overlay(Capsule().strokeBorder(Color.accentColor, lineWidth: 1.25))
                    )
                    .shadow(color: Color.black.opacity(0.22), radius: 4, y: 2)
                    .position(x: midX, y: midY - 14)
            }
        }
    }

    @ViewBuilder
    private func noteView(
        id: UInt64,
        at: Point,
        text: String,
        displaySize: CGSize,
        palette: SurfacePalette
    ) -> some View {
        if displayBounds.contains(at) {
            let local = CoordinateSpaceConverter.globalToDisplayLocal(point: at, displayBounds: displayBounds)
            let origin = OverlayNoteGeometry.cardOrigin(for: local, displaySize: displaySize)

            HStack(alignment: .top, spacing: 8) {
                Text(text)
                    .font(.system(size: 12.5))
                    .foregroundStyle(palette.primaryText)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)

                Button {
                    onDismissNote(id)
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 10, weight: .bold))
                        .foregroundStyle(palette.secondaryText)
                        .frame(
                            width: OverlayNoteGeometry.closeButtonSize,
                            height: OverlayNoteGeometry.closeButtonSize
                        )
                        .background(Circle().fill(palette.subtleFill))
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Strings.Overlay.dismissNote)
            }
            .padding(.leading, 12)
            .padding(.trailing, 6)
            .padding(.top, 6)
            .padding(.bottom, 10)
            .frame(width: OverlayNoteGeometry.maxCardWidth, alignment: .topLeading)
            .background(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .fill(palette.panelSurface)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .strokeBorder(palette.border, lineWidth: palette.borderWidth)
            )
            .shadow(color: Color.black.opacity(colorScheme == .dark ? 0.45 : 0.18), radius: 10, y: 4)
            .offset(x: origin.x, y: origin.y)
        }
    }
}

private struct ArrowHeadShape: Shape {
    let from: CGPoint
    let to: CGPoint
    let length: CGFloat
    let width: CGFloat

    func path(in rect: CGRect) -> Path {
        let angle = atan2(to.y - from.y, to.x - from.x)
        let tip = to
        let left = CGPoint(
            x: tip.x - length * cos(angle) + (width / 2) * sin(angle),
            y: tip.y - length * sin(angle) - (width / 2) * cos(angle)
        )
        let right = CGPoint(
            x: tip.x - length * cos(angle) - (width / 2) * sin(angle),
            y: tip.y - length * sin(angle) + (width / 2) * cos(angle)
        )
        var path = Path()
        path.move(to: tip)
        path.addLine(to: left)
        path.addLine(to: right)
        path.closeSubpath()
        return path
    }
}

private struct AgentPointerView: View {
    let palette: SurfacePalette

    var body: some View {
        HStack(alignment: .top, spacing: 2) {
            PointerArrowShape()
                .fill(Color.accentColor)
                .overlay(
                    PointerArrowShape()
                        .stroke(Color.white, lineWidth: 1.8)
                )
                .frame(width: 18, height: 22)
                .shadow(color: Color.black.opacity(0.35), radius: 3, y: 1)

            Text(Strings.Overlay.agentCursorBadge)
                .font(.system(size: 10, weight: .semibold))
                .foregroundStyle(Color.white)
                .lineLimit(1)
                .fixedSize()
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
                .background(Capsule().fill(Color.accentColor))
                .shadow(color: Color.black.opacity(0.28), radius: 3, y: 1)
                .offset(y: 12)
        }
        .fixedSize()
    }
}

private struct PointerArrowShape: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: rect.minX + 1, y: rect.minY + 1))
        path.addLine(to: CGPoint(x: rect.minX + 1, y: rect.maxY - 3))
        path.addLine(to: CGPoint(x: rect.minX + 6, y: rect.maxY - 8))
        path.addLine(to: CGPoint(x: rect.maxX - 2, y: rect.maxY - 9))
        path.closeSubpath()
        return path
    }
}
