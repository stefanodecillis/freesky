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
        case .idle, .working: isKey ? violet.opacity(0.75) : line
        case .listening: violet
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

/// A soft shade that passes over the one word of the small bar. Core Animation moves it outside of
/// this process. Drawing something here for each picture of the screen once took a seventh of a
/// processor core.
struct PassingShade: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    var body: some View {
        if !reduceMotion && !isStaticPreviewRender {
            LiveShade().allowsHitTesting(false).accessibilityHidden(true)
        }
    }
}

private struct LiveShade: NSViewRepresentable {
    func makeNSView(context: Context) -> ShadeView {
        ShadeView()
    }

    func updateNSView(_ view: ShadeView, context: Context) {}
}

private final class ShadeView: NSView {
    private let shade = CAGradientLayer()

    init() {
        super.init(frame: .zero)
        wantsLayer = true
        layer?.masksToBounds = true
        let surface = NSColor(BarStyle.surface)
        shade.colors = [0, 0.6, 0].map { surface.withAlphaComponent($0).cgColor }
        shade.startPoint = CGPoint(x: 0, y: 0.5)
        shade.endPoint = CGPoint(x: 1, y: 0.5)
        layer?.addSublayer(shade)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not used")
    }

    override func hitTest(_ point: NSPoint) -> NSView? {
        nil
    }

    override func layout() {
        super.layout()
        guard bounds.width > 0, shade.bounds.size != bounds.size else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        shade.frame = bounds.offsetBy(dx: -bounds.width, dy: 0)
        CATransaction.commit()
        let pass = CABasicAnimation(keyPath: "position.x")
        pass.fromValue = -bounds.width / 2
        pass.toValue = bounds.width * 1.5
        pass.duration = 2.4
        pass.repeatCount = .infinity
        pass.isRemovedOnCompletion = false
        shade.add(pass, forKey: "pass")
    }
}
