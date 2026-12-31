import AppKit
import FreeSkyKit

/// The animation above the bar. It has a window of its own, through which every click goes: neither the
/// owner nor the agent has to work around it. As a child of the bar's window it moves with that.
@MainActor
final class WorkingWindow {
    /// So far below its usual place the bar hangs during a task, to make room.
    static let room: CGFloat = 40
    /// So far it reaches over the upper edge of the pill, counted with the empty edge of its pictures. With less, the
    /// cloud, which has the most room below it, would hover above the pill.
    static let overlap: CGFloat = 12
    private static let fading: TimeInterval = 0.22

    private let ignoredWindowRegistry: IgnoredWindowRegistry?
    private let view: MotionView
    let window: NSWindow
    private(set) var isShown = false
    private var leaving: Task<Void, Never>?

    init(animation: WorkingAnimation, ignoredWindowRegistry: IgnoredWindowRegistry?) {
        self.ignoredWindowRegistry = ignoredWindowRegistry
        view = MotionView(animation: animation, moves: !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion)
        window = NSWindow(contentRect: view.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        window.isOpaque = false
        window.backgroundColor = .clear
        window.hasShadow = false
        window.ignoresMouseEvents = true
        window.isReleasedWhenClosed = false
        window.animationBehavior = .none
        window.alphaValue = 0
        window.contentView = view
    }

    func use(_ animation: WorkingAnimation) {
        view.show(animation, moves: !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion)
    }

    /// `bar` is the window with the pill, which begins `margin` below its upper edge.
    func show(over bar: NSWindow, margin: CGFloat) {
        guard !isShown else { return }
        isShown = true
        leaving?.cancel()
        place(over: bar, margin: margin)
        window.level = bar.level
        bar.addChildWindow(window, ordered: .above)
        fade(to: 1)
        ignoredWindowRegistry?.set([UInt32(window.windowNumber)], of: .animation)
    }

    /// It moves with the bar, but not exactly if the bar changes its height on the way.
    func place(over bar: NSWindow, margin: CGFloat) {
        guard isShown else { return }
        window.setFrameOrigin(CGPoint(
            x: (bar.frame.midX - WorkingMotion.side / 2).rounded(), y: bar.frame.maxY - margin - Self.overlap
        ))
    }

    func hide() {
        guard isShown else { return }
        isShown = false
        fade(to: 0)
        // Not when macOS reports the end of the fade: while the display is off, it does not.
        leaving = Task { [weak self] in
            try? await Task.sleep(for: .seconds(Self.fading))
            guard let self, !Task.isCancelled else { return }
            self.window.parent?.removeChildWindow(self.window)
            self.window.orderOut(nil)
            self.ignoredWindowRegistry?.set([], of: .animation)
        }
    }

    private func fade(to opacity: CGFloat) {
        NSAnimationContext.runAnimationGroup { context in
            context.duration = Self.fading
            window.animator().alphaValue = opacity
        }
    }
}
