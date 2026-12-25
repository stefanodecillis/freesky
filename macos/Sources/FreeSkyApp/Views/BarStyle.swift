import SwiftUI

/// Dark in both themes, because the bar lies on whatever the owner is looking at.
enum BarStyle {
    static let surface = Color(red: 0.11, green: 0.11, blue: 0.125).opacity(0.96)
    static let line = Color.white.opacity(0.2)
    static let violet = Color(red: 0.655, green: 0.545, blue: 0.98)
    static let lightViolet = Color(red: 0.77, green: 0.65, blue: 1.0)
    static let amber = Color(red: 0.94, green: 0.69, blue: 0.25)
    static let red = Color(red: 1.0, green: 0.38, blue: 0.35)
    static let ink = Color(red: 0.11, green: 0.11, blue: 0.125)

    static func border(_ mode: BarState.Mode, isKey: Bool) -> Color {
        switch mode {
        case .idle: isKey ? violet.opacity(0.75) : line
        case .listening: violet
        case .working: violet.opacity(0.55)
        case .paused, .asking: amber
        }
    }
}

/// Four dots: they rise with the voice, and a wave runs through them while the agent works.
struct BarDots: View {
    let viewModel: AppViewModel
    let mode: BarState.Mode

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var motion = Motion()

    private static let width: CGFloat = 3
    private static let height: CGFloat = 16

    /// Follows what it is told a little later, so that nothing jumps.
    private final class Motion {
        var heights: [CGFloat] = [0, 0, 0, 0]
        private var last: Date?

        func step(to now: Date, _ wanted: (Int) -> CGFloat) -> [CGFloat] {
            let passed = min(0.1, max(0, now.timeIntervalSince(last ?? now)))
            last = now
            for index in heights.indices {
                heights[index] += (wanted(index) - heights[index]) * min(1, passed * 16)
            }
            return heights
        }
    }

    var body: some View {
        TimelineView(.animation(minimumInterval: 1 / 60)) { timeline in
            Canvas { context, size in
                let time = timeline.date.timeIntervalSinceReferenceDate
                // Quiet speech is meant to be seen, too.
                let level = CGFloat(min(1, viewModel.microphoneLevel.squareRoot()))
                let heights = motion.step(to: timeline.date) { index in
                    switch mode {
                    case .listening: level * [0.7, 1, 0.85, 0.6][index]
                    case .working where !reduceMotion: 0.45 * max(0, CGFloat(sin(time * 5 - Double(index) * 0.8)))
                    default: 0
                    }
                }
                for (index, rise) in heights.enumerated() {
                    let high = Self.width + rise * (Self.height - Self.width)
                    let dot = CGRect(
                        x: 1.5 + CGFloat(index) * 2 * Self.width, y: (size.height - high) / 2,
                        width: Self.width, height: high
                    )
                    context.fill(Path(roundedRect: dot, cornerRadius: Self.width / 2), with: .color(BarStyle.lightViolet))
                }
            }
        }
        .frame(width: 8 * Self.width, height: Self.height)
        .accessibilityHidden(true)
    }
}

/// The glow around the bar while it listens.
struct BarGlow: View {
    let isOn: Bool

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    var body: some View {
        if isOn {
            let ring = RoundedRectangle(cornerRadius: 20, style: .continuous).stroke(BarStyle.violet, lineWidth: 3).blur(radius: 5)
            Group {
                if reduceMotion || isStaticPreviewRender {
                    ring.opacity(0.7)
                } else {
                    ring.phaseAnimator([0.35, 0.95]) { view, opacity in
                        view.opacity(opacity)
                    } animation: { _ in .easeInOut(duration: 1.7) }
                }
            }
            .transition(.opacity)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }
}
