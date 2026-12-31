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

    static func border(_ mode: BarState.Mode, isKey: Bool, isHighRisk: Bool = false) -> Color {
        switch mode {
        case .idle, .working: isKey ? violet.opacity(0.75) : line
        case .listening: violet
        case .paused: amber
        // The same as the question that hangs from it.
        case .asking: isHighRisk ? red : amber
        }
    }
}

/// Reacts over its whole outline. `.plain` reacts only where something is drawn, so that a click
/// beside the text of a button does nothing.
struct AreaButtonStyle<Look: InsettableShape>: ButtonStyle {
    /// What it looks like.
    let look: Look
    /// What lies over it while the pointer is there.
    let light: Color
    /// So far beside it a click still counts.
    var reach: CGFloat = 0
    /// While it cannot be pressed.
    var faded: Double = 1

    func makeBody(configuration: Configuration) -> some View {
        AreaButton(configuration: configuration, style: self)
    }

    private struct AreaButton: View {
        let configuration: Configuration
        let style: AreaButtonStyle
        @Environment(\.isEnabled) private var isEnabled
        @Environment(\.isFocused) private var isFocused
        @Environment(\.accessibilityReduceMotion) private var reduceMotion
        @State private var isHovered = false

        var body: some View {
            configuration.label
                .overlay {
                    style.look.fill(style.light).opacity(isHovered && isEnabled ? 1 : 0)
                        .allowsHitTesting(false)
                        .animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: isHovered)
                }
                .overlay {
                    if isFocused {
                        // Inside, because a list cuts off what goes beyond its row.
                        style.look.strokeBorder(Color(nsColor: .keyboardFocusIndicatorColor), lineWidth: 3).allowsHitTesting(false)
                    }
                }
                .contentShape(Rectangle().inset(by: -style.reach))
                .opacity(!isEnabled ? style.faded : configuration.isPressed ? 0.65 : 1)
                .onPointer(reach: style.reach) { isHovered = $0 }
        }
    }
}

extension ButtonStyle where Self == AreaButtonStyle<RoundedRectangle> {
    /// For rows and tiles in a window. `radius`: that of the tile, or the light would not fit it.
    static func area(radius: CGFloat) -> Self {
        AreaButtonStyle(
            look: RoundedRectangle(cornerRadius: radius, style: .continuous), light: Color.primary.opacity(0.07), faded: 0.45
        )
    }
    static var area: Self { area(radius: 8) }
}

extension ButtonStyle where Self == AreaButtonStyle<Circle> {
    /// For a sign that is a button by itself.
    static var round: Self { AreaButtonStyle(look: Circle(), light: Color.primary.opacity(0.1), faded: 0.45) }
}

extension ButtonStyle where Self == AreaButtonStyle<Capsule> {
    /// For what lies on the dark of the bar. `isFilled`: it is white itself.
    static func onDark(isFilled: Bool, reach: CGFloat = 0) -> Self {
        let light = isFilled ? BarStyle.violet.opacity(0.24) : Color.white.opacity(0.16)
        return AreaButtonStyle(look: Capsule(), light: light, reach: reach)
    }
}

/// A whole row that is a button. The light goes up to its edges with room around the words, and no gap between two
/// rows lets a click fall through.
struct RowButton<Label: View>: View {
    let action: () -> Void
    @ViewBuilder let label: Label

    var body: some View {
        Button(action: action) {
            label
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal, 8)
                .padding(.vertical, 6)
        }
        .buttonStyle(.area)
        // Else the list keeps its own room around it, where nothing would react.
        .listRowInsets(EdgeInsets())
        .listRowSeparator(.hidden)
    }
}

/// The small cross at the corner of what FreeSky shows, for whoever reaches for it.
struct CornerButton: View {
    let label: String
    let isShown: Bool
    let action: () -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @FocusState private var isFocused: Bool

    var body: some View {
        Button(action: action) {
            Image(systemName: "xmark")
                .font(.system(size: 8.5, weight: .bold))
                .foregroundStyle(Color.white)
                .frame(width: 19, height: 19)
                .background(Circle().fill(Color(white: 0.27)))
                .overlay(Circle().strokeBorder(Color.white.opacity(0.22), lineWidth: 1))
        }
        .buttonStyle(.onDark(isFilled: false, reach: 4))
        .focused($isFocused)
        .help(label)
        .accessibilityLabel(label)
        // Out of sight, but still there for VoiceOver, which skips what is quite invisible.
        .opacity(isShown || isFocused ? 1 : 0.002)
        .allowsHitTesting(isShown || isFocused)
        .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: isShown)
    }
}

extension View {
    /// Whether the pointer is over it. SwiftUI's `onHover` depends on the application being active,
    /// and FreeSky's windows lie over another application most of the time.
    /// `reach`: so far beside it as well.
    func onPointer(reach: CGFloat = 0, _ report: @escaping (Bool) -> Void) -> some View {
        modifier(OnPointer(reach: reach, report: report))
    }
}

private struct OnPointer: ViewModifier {
    let reach: CGFloat
    let report: (Bool) -> Void
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    func body(content: Content) -> some View {
        content.background { if !isStaticPreviewRender { PointerArea(report: report).padding(-reach) } }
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
