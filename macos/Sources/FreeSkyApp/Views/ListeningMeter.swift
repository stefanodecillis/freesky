import AppKit
import FreeSkyKit
import SwiftUI

/// Shows that the microphone hears the owner, and when it has heard them out: bars that follow the voice,
/// and once the owner has finished, a wave that runs through them until their words are understood.
struct ListeningMeter: View {
    let viewModel: AppViewModel

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    var body: some View {
        // Only this view reads the level, so that nothing else is drawn again for it.
        let (hearing, level) = (viewModel.hearing, Self.loudness(viewModel.microphoneLevel))
        Group {
            if isStaticPreviewRender {
                HStack(spacing: MeterView.step - MeterView.thickness) {
                    ForEach(MeterView.voice.indices, id: \.self) { bar in
                        Capsule()
                            .fill(Color(cgColor: MeterView.colour(hearing)))
                            .frame(
                                width: MeterView.thickness,
                                height: MeterView.length(Self.height(bar, hearing, level: level))
                            )
                    }
                }
            } else {
                LiveMeter(hearing: hearing, level: level, moves: !reduceMotion)
            }
        }
        .frame(width: MeterView.size.width, height: MeterView.size.height)
        .accessibilityElement()
        .accessibilityLabel(Strings.Panel.hearing(hearing))
    }

    /// From a quiet room, 0, to a voice near the microphone, 1.
    nonisolated static func loudness(_ level: Float) -> CGFloat {
        let (quiet, loud): (CGFloat, CGFloat) = (0.08, 0.38)
        return min(max((CGFloat(level) - quiet) / (loud - quiet), 0), 1)
    }

    /// From 0, a dot, to 1, as high as there is room. The wave is stopped in the middle.
    nonisolated static func height(_ bar: Int, _ hearing: Hearing, level: CGFloat) -> CGFloat {
        switch hearing {
        // A noise is not a voice yet, but the microphone is seen to be alive.
        case .nothing: 0.5 * MeterView.voice[bar] * level
        case .speech: MeterView.voice[bar] * max(level, 0.12)
        case .understanding: [0.1, 0.4, 0.55, 0.4, 0.1][bar]
        }
    }
}

private struct LiveMeter: NSViewRepresentable {
    let hearing: Hearing
    let level: CGFloat
    let moves: Bool

    func makeNSView(context: Context) -> MeterView {
        MeterView()
    }

    func updateNSView(_ view: MeterView, context: Context) {
        view.show(hearing, level: level, moves: moves)
    }
}

/// Core Animation moves the bars outside of this process, also from one level to the next.
final class MeterView: NSView {
    /// How far each bar goes along with the voice.
    nonisolated static let voice: [CGFloat] = [0.5, 0.85, 1, 0.7, 0.45]
    nonisolated static let thickness: CGFloat = 2.5
    nonisolated static let step: CGFloat = 5
    /// Low enough to stay below the animation above the small bar.
    nonisolated static let size = CGSize(width: step * 4 + thickness, height: 13)
    /// For one wave.
    private static let wave: CFTimeInterval = 1.1

    private(set) var bars: [CALayer] = []
    private var isWaving = false

    init() {
        super.init(frame: CGRect(origin: .zero, size: Self.size))
        wantsLayer = true
        for index in Self.voice.indices {
            let bar = CALayer()
            bar.cornerRadius = Self.thickness / 2
            bar.bounds = CGRect(x: 0, y: 0, width: Self.thickness, height: Self.thickness)
            bar.position = CGPoint(x: Self.thickness / 2 + CGFloat(index) * Self.step, y: Self.size.height / 2)
            bar.backgroundColor = Self.colour(.nothing)
            layer?.addSublayer(bar)
            bars.append(bar)
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not used")
    }

    override var intrinsicContentSize: NSSize { Self.size }

    /// Clicks are for what lies around it.
    override func hitTest(_ point: NSPoint) -> NSView? {
        nil
    }

    nonisolated static func length(_ height: CGFloat) -> CGFloat {
        thickness + (size.height - thickness) * height
    }

    nonisolated static func colour(_ hearing: Hearing) -> CGColor {
        switch hearing {
        case .nothing: CGColor(gray: 1, alpha: 0.5)
        case .speech, .understanding: CGColor(red: 0.77, green: 0.65, blue: 1, alpha: 1)
        }
    }

    func show(_ hearing: Hearing, level: CGFloat, moves: Bool) {
        CATransaction.begin()
        // A little longer than from one level to the next.
        CATransaction.setAnimationDuration(moves ? 0.12 : 0)
        for (index, bar) in bars.enumerated() {
            bar.backgroundColor = Self.colour(hearing)
            bar.bounds.size.height = Self.length(ListeningMeter.height(index, hearing, level: level))
        }
        CATransaction.commit()

        let waves = hearing == .understanding && moves
        guard waves != isWaving else { return }
        isWaving = waves
        for (index, bar) in bars.enumerated() {
            guard waves else {
                bar.removeAnimation(forKey: "wave")
                continue
            }
            let wave = CAKeyframeAnimation(keyPath: "bounds.size.height")
            wave.values = [0, 0.55, 0, 0].map(Self.length)
            wave.keyTimes = [0, 0.25, 0.5, 1]
            wave.timingFunctions = [.init(name: .easeOut), .init(name: .easeIn), .init(name: .linear)]
            wave.duration = Self.wave
            wave.repeatCount = .infinity
            wave.isRemovedOnCompletion = false
            // Each bar comes a little after the one before it.
            wave.timeOffset = Self.wave * (1 - Double(index) / Double(bars.count))
            bar.add(wave, forKey: "wave")
        }
    }
}
