import AppKit
import SwiftUI

/// Dark in both themes, because the bar lies on whatever the owner is looking at. Nothing of that
/// shines through.
enum BarStyle {
    static let surface = Color(red: 0.11, green: 0.11, blue: 0.125)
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

/// Reacts over its whole outline. `.plain` reacts only where something is drawn, so that a click
/// beside the text of a button does nothing.
struct AreaButtonStyle<Area: Shape>: ButtonStyle {
    let area: Area

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .contentShape(area)
            .opacity(configuration.isPressed ? 0.65 : 1)
    }
}

extension ButtonStyle where Self == AreaButtonStyle<Rectangle> {
    static var area: Self { AreaButtonStyle(area: Rectangle()) }
}

/// The small cross at the corner of what FreeSky shows, for whoever reaches for it.
struct CornerButton: View {
    let label: String
    let isShown: Bool
    let action: () -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Button(action: action) {
            Image(systemName: "xmark")
                .font(.system(size: 8.5, weight: .bold))
                .foregroundStyle(Color.white)
                .frame(width: 19, height: 19)
                .background(Circle().fill(Color(white: 0.27)))
                .overlay(Circle().strokeBorder(Color.white.opacity(0.22), lineWidth: 1))
                .contentShape(Circle())
        }
        .buttonStyle(.area)
        .help(label)
        .accessibilityLabel(label)
        // Out of sight, but still there for VoiceOver, which skips what is quite invisible.
        .opacity(isShown ? 1 : 0.002)
        .allowsHitTesting(isShown)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: isShown)
    }
}

extension View {
    /// Whether the pointer is over it. SwiftUI's `onHover` depends on the application being active,
    /// and FreeSky's windows lie over another application most of the time.
    func onPointer(_ report: @escaping (Bool) -> Void) -> some View {
        modifier(OnPointer(report: report))
    }
}

private struct OnPointer: ViewModifier {
    let report: (Bool) -> Void
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    func body(content: Content) -> some View {
        content.background { if !isStaticPreviewRender { PointerArea(report: report) } }
    }
}

struct PointerArea: NSViewRepresentable {
    let report: (Bool) -> Void

    func makeNSView(context: Context) -> Area {
        Area()
    }

    func updateNSView(_ view: Area, context: Context) {
        view.report = report
    }

    final class Area: NSView {
        var report: (Bool) -> Void = { _ in }

        override func updateTrackingAreas() {
            super.updateTrackingAreas()
            trackingAreas.forEach(removeTrackingArea)
            let options: NSTrackingArea.Options = [.activeAlways, .mouseEnteredAndExited, .inVisibleRect]
            addTrackingArea(NSTrackingArea(rect: .zero, options: options, owner: self))
            // The window may have come to a pointer that rests.
            guard let window, window.isVisible else { return }
            let isInside = bounds.contains(convert(window.mouseLocationOutsideOfEventStream, from: nil))
            // Not in the middle of the layout that has brought us here.
            DispatchQueue.main.async { [weak self] in self?.report(isInside) }
        }

        override func mouseEntered(with event: NSEvent) {
            report(true)
        }

        override func mouseExited(with event: NSEvent) {
            report(false)
        }

        /// Clicks are for what lies above.
        override func hitTest(_ point: NSPoint) -> NSView? {
            nil
        }
    }
}

extension AnyTransition {
    /// The old is gone before the new comes, so that the two are never read through each other.
    static func swap(from offset: CGFloat = 0, isAnimated: Bool) -> AnyTransition {
        guard isAnimated else { return .identity }
        return .asymmetric(
            insertion: .opacity.combined(with: .offset(y: offset)).animation(.easeOut(duration: 0.18).delay(0.08)),
            removal: .opacity.animation(.easeOut(duration: 0.08))
        )
    }
}

/// Four dots: they rise with the voice, and a wave runs through them while the agent works.
struct BarDots: View {
    let viewModel: AppViewModel
    let mode: BarState.Mode

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    var body: some View {
        Group {
            if isStaticPreviewRender {
                HStack(spacing: DotsView.width) {
                    ForEach(0..<DotsView.count, id: \.self) { index in
                        Capsule().fill(BarStyle.lightViolet).frame(
                            width: DotsView.width,
                            height: DotsView.height(index, level: mode == .listening ? viewModel.microphoneLevel : 0)
                        )
                    }
                }
            } else {
                LiveDots(viewModel: viewModel, mode: mode, reduceMotion: reduceMotion)
            }
        }
        .frame(width: CGFloat(2 * DotsView.count) * DotsView.width, height: DotsView.height)
        .accessibilityHidden(true)
    }
}

private struct LiveDots: NSViewRepresentable {
    let viewModel: AppViewModel
    let mode: BarState.Mode
    let reduceMotion: Bool

    func makeNSView(context: Context) -> DotsView {
        DotsView(viewModel: viewModel)
    }

    func updateNSView(_ view: DotsView, context: Context) {
        view.motion = switch mode {
        case .listening: .voice
        case .working where !reduceMotion: .wave
        default: .none
        }
    }
}

/// Core Animation moves them outside of this process. Drawing them here for each picture of the
/// screen took a seventh of a processor core for as long as FreeSky listened.
private final class DotsView: NSView {
    enum Motion {
        case none, voice, wave
    }

    static let count = 4
    static let width: CGFloat = 3
    static let height: CGFloat = 16
    private static let settling: TimeInterval = 0.14

    var motion = Motion.none {
        didSet { if motion != oldValue { change() } }
    }

    private let viewModel: AppViewModel
    private let dots = (0..<DotsView.count).map { _ in CALayer() }
    private var isFollowing = false

    init(viewModel: AppViewModel) {
        self.viewModel = viewModel
        super.init(frame: .zero)
        wantsLayer = true
        for (index, dot) in dots.enumerated() {
            dot.backgroundColor = NSColor(BarStyle.lightViolet).cgColor
            dot.cornerRadius = Self.width / 2
            dot.bounds = CGRect(x: 0, y: 0, width: Self.width, height: Self.width)
            dot.position = CGPoint(x: CGFloat(2 * index + 1) * Self.width, y: Self.height / 2)
            layer?.addSublayer(dot)
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not used")
    }

    static func height(_ index: Int, level: Float) -> CGFloat {
        // Quiet speech is meant to be seen, too.
        let level = CGFloat(min(1, max(0, level).squareRoot()))
        return width + level * [0.7, 1, 0.85, 0.6][index] * (height - width)
    }

    private func change() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for dot in dots {
            // From where they are.
            if let now = dot.presentation()?.bounds { dot.bounds = now }
            dot.removeAnimation(forKey: "wave")
        }
        CATransaction.commit()
        rise(to: motion == .voice ? viewModel.microphoneLevel : 0)
        if motion == .wave { startWave() }
        if motion == .voice { follow() }
    }

    private func rise(to level: Float) {
        CATransaction.begin()
        CATransaction.setDisableActions(false)
        CATransaction.setAnimationDuration(Self.settling)
        for (index, dot) in dots.enumerated() {
            dot.bounds.size.height = Self.height(index, level: level)
        }
        CATransaction.commit()
    }

    private func follow() {
        guard motion == .voice, !isFollowing else { return }
        isFollowing = true
        withObservationTracking {
            _ = viewModel.microphoneLevel
        } onChange: { [weak self] in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.isFollowing = false
                guard self.motion == .voice else { return }
                self.rise(to: self.viewModel.microphoneLevel)
                self.follow()
            }
        }
    }

    private func startWave() {
        let steps = 40
        for (index, dot) in dots.enumerated() {
            let wave = CAKeyframeAnimation(keyPath: "bounds.size.height")
            wave.values = (0...steps).map { step in
                let angle = Double(step) / Double(steps) * 2 * .pi - Double(index) * 0.8
                return Self.width + 0.45 * max(0, CGFloat(sin(angle))) * (Self.height - Self.width)
            }
            wave.duration = 1.25
            wave.repeatCount = .infinity
            wave.beginTime = dot.convertTime(CACurrentMediaTime(), from: nil) + Self.settling
            wave.isRemovedOnCompletion = false
            dot.add(wave, forKey: "wave")
        }
    }
}

/// The glow around the bar while it listens.
struct BarGlow: View {
    let isOn: Bool

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    var body: some View {
        if isOn {
            Group {
                if isStaticPreviewRender {
                    RoundedRectangle(cornerRadius: FloatingPanelView.pillHeight / 2, style: .continuous)
                        .fill(BarStyle.violet).blur(radius: GlowView.radius).opacity(0.7)
                } else {
                    LiveGlow(breathes: !reduceMotion)
                }
            }
            .transition(.opacity)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
        }
    }
}

private struct LiveGlow: NSViewRepresentable {
    let breathes: Bool

    func makeNSView(context: Context) -> GlowView {
        GlowView(breathes: breathes)
    }

    func updateNSView(_ view: GlowView, context: Context) {}
}

/// Only a shadow, without anything that casts it. The bar covers its middle.
private final class GlowView: NSView {
    static let radius: CGFloat = 5

    private let glow = CALayer()

    init(breathes: Bool) {
        super.init(frame: .zero)
        wantsLayer = true
        glow.shadowColor = NSColor(BarStyle.violet).cgColor
        glow.shadowRadius = Self.radius
        glow.shadowOffset = .zero
        glow.shadowOpacity = 1
        glow.opacity = 0.7
        layer?.addSublayer(glow)
        if breathes {
            let breath = CABasicAnimation(keyPath: "opacity")
            breath.fromValue = 0.4
            breath.toValue = 1
            breath.duration = 1.7
            breath.autoreverses = true
            breath.repeatCount = .infinity
            breath.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
            breath.isRemovedOnCompletion = false
            glow.add(breath, forKey: "breath")
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not used")
    }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        glow.frame = bounds
        glow.shadowPath = RoundedRectangle(cornerRadius: FloatingPanelView.pillHeight / 2, style: .continuous)
            .path(in: bounds).cgPath
        CATransaction.commit()
    }
}
