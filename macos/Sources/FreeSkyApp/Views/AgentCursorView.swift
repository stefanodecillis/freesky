import SwiftUI

/// Tells the cursor view of a press; the window itself carries the movement.
@MainActor
@Observable
final class AgentCursorModel {
    fileprivate(set) var presses = 0

    func press() { presses += 1 }
}

/// The agent's cursor: a rounded arrow in a colour no system cursor has, with its name beside it.
struct AgentCursorView: View {
    /// Where the tip of the arrow lies in the view. The rest of the room is for the ring of a press.
    static let tip = CGPoint(x: 30, y: 30)
    static let size = CGSize(width: 132, height: 84)

    let model: AgentCursorModel
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private static let light = Color(red: 0.40, green: 0.47, blue: 1.0)
    private static let deep = Color(red: 0.46, green: 0.20, blue: 0.92)
    private static let fill = LinearGradient(colors: [light, deep], startPoint: .topLeading, endPoint: .bottomTrailing)

    var body: some View {
        ZStack(alignment: .topLeading) {
            Circle()
                .strokeBorder(Self.deep, lineWidth: 3)
                .frame(width: 48, height: 48)
                .keyframeAnimator(initialValue: Ring(), trigger: model.presses) { ring, value in
                    ring.scaleEffect(value.scale).opacity(value.opacity)
                } keyframes: { _ in
                    KeyframeTrack(\.scale) {
                        MoveKeyframe(reduceMotion ? 0.7 : 0.15)
                        CubicKeyframe(reduceMotion ? 0.7 : 1.0, duration: 0.38)
                    }
                    KeyframeTrack(\.opacity) {
                        MoveKeyframe(0.95)
                        LinearKeyframe(0.75, duration: 0.18)
                        LinearKeyframe(0, duration: 0.24)
                    }
                }
                .offset(x: Self.tip.x - 24, y: Self.tip.y - 24)

            CursorShape()
                .fill(Self.fill)
                .overlay(CursorShape(isFolded: true).fill(.white.opacity(0.26)))
                .overlay(CursorShape().stroke(.white, style: StrokeStyle(lineWidth: 2, lineJoin: .round)))
                .frame(width: 27, height: 27)
                .keyframeAnimator(initialValue: 1.0, trigger: model.presses) { arrow, scale in
                    arrow.scaleEffect(scale, anchor: .topLeading)
                } keyframes: { _ in
                    CubicKeyframe(0.82, duration: 0.07)
                    CubicKeyframe(1.0, duration: 0.16)
                }
                .offset(x: Self.tip.x, y: Self.tip.y)

            Text(Strings.Overlay.agentCursorBadge)
                .font(.system(size: 11, weight: .semibold, design: .rounded))
                .foregroundStyle(.white)
                .lineLimit(1)
                .fixedSize()
                .padding(.horizontal, 7)
                .padding(.vertical, 2.5)
                .background(Capsule().fill(Self.deep))
                .overlay(Capsule().strokeBorder(.white.opacity(0.9), lineWidth: 1))
                .offset(x: Self.tip.x + 21, y: Self.tip.y + 26)
        }
        .shadow(color: .black.opacity(0.3), radius: 3, y: 1.5)
        .frame(width: Self.size.width, height: Self.size.height, alignment: .topLeading)
        .accessibilityHidden(true)
    }

    private struct Ring {
        var scale = 0.15
        var opacity = 0.0
    }
}

/// The mark of FreeSky, with its tip at the origin: an arrow with soft corners, folded along its middle.
private struct CursorShape: Shape {
    /// Only the half to the left of the fold.
    var isFolded = false

    func path(in rect: CGRect) -> Path {
        let place = { (x: CGFloat, y: CGFloat) in CGPoint(x: rect.minX + rect.width * x, y: rect.minY + rect.height * y) }
        var whole = Path()
        let points = [place(0, 0), place(1, 0.335), place(0.5, 0.5), place(0.335, 1)]
        let radii: [CGFloat] = [1.5, 2.2, 1.6, 2.2]
        whole.move(to: CGPoint(x: (points[3].x + points[0].x) / 2, y: (points[3].y + points[0].y) / 2))
        for i in points.indices {
            whole.addArc(tangent1End: points[i], tangent2End: points[(i + 1) % points.count], radius: radii[i])
        }
        whole.closeSubpath()
        guard isFolded else { return whole }
        var left = Path()
        left.addLines([place(0, 0), place(1, 1), place(0, 1)])
        left.closeSubpath()
        return whole.intersection(left)
    }
}
