import AppKit
import SwiftUI

private final class DesktopTextPanel: NSPanel {
    var onCancel: (() -> Void)?
    var onKeyboard: ((Bool) -> Void)?

    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }

    override func cancelOperation(_ sender: Any?) {
        onCancel?()
    }

    /// A long one can be read without a pointer.
    override func keyDown(with event: NSEvent) {
        func scroller(in view: NSView?) -> NSScrollView? {
            (view as? NSScrollView) ?? view?.subviews.lazy.compactMap { scroller(in: $0) }.first
        }
        guard let scroll = scroller(in: contentView) else { return super.keyDown(with: event) }
        switch event.keyCode {
        case 121, 49: scroll.pageDown(nil)
        case 116: scroll.pageUp(nil)
        case 125: scroll.scrollLineDown(nil)
        case 126: scroll.scrollLineUp(nil)
        default: super.keyDown(with: event)
        }
    }

    override func becomeKey() {
        super.becomeKey()
        onKeyboard?(true)
    }

    override func resignKey() {
        super.resignKey()
        onKeyboard?(false)
    }

    /// It lies over the whole screen, and the haze may even reach beyond.
    override func constrainFrameRect(_ frameRect: NSRect, to screen: NSScreen?) -> NSRect {
        frameRect
    }
}

/// The first click counts, also while another application has the keyboard.
private final class FirstClickHostingView<Content: View>: NSHostingView<Content> {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}

/// Writes answers on the screen, all of which darkens for them. It takes the keyboard only when it is
/// clicked, so it can appear while the owner types.
@MainActor
public final class DesktopTextController {
    private let viewModel: AppViewModel
    private let tracker: OwnWindowTracker
    /// Where FreeSky's panel is.
    private let screen: () -> NSScreen?
    private var panel: DesktopTextPanel?
    private var shown: DesktopText?
    private var isBesideDrawings = false
    private var shownAt: TimeInterval = 0
    /// The pointer is on the text, or the keyboard in it.
    private var (isPointedAt, hasKeyboard) = (false, false)
    /// Whoever was just about to click somewhere has not seen it yet.
    static let noticed: TimeInterval = 0.6

    public init(viewModel: AppViewModel, tracker: OwnWindowTracker, screen: @escaping () -> NSScreen?) {
        self.viewModel = viewModel
        self.tracker = tracker
        self.screen = screen
    }

    public func sync() {
        // Nothing may linger: the next thing to happen may be a picture of the screen for the agent.
        if viewModel.visibleDesktopText == nil, viewModel.sessionState == .executing { hide() }
        let drawings = !viewModel.visibleOverlays.isEmpty
        guard viewModel.visibleDesktopText != shown || (shown != nil && drawings != isBesideDrawings) else { return }
        let isNew = viewModel.visibleDesktopText != shown
        shown = viewModel.visibleDesktopText
        isBesideDrawings = drawings
        let fades = !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        guard let content = shown else {
            guard fades, let panel, panel.isVisible else { return hide() }
            NSAnimationContext.runAnimationGroup { context in
                context.duration = 0.24
                panel.animator().alphaValue = 0
            }
            // It is gone for the owner, who may be clicking on what is behind it.
            panel.ignoresMouseEvents = true
            // Not when macOS reports the end of it: while the display is off, it does not.
            Task { [weak self] in
                try? await Task.sleep(for: .seconds(0.26))
                if let self, self.shown == nil { self.hide() }
            }
            return
        }

        let panel = self.panel ?? makePanel()
        guard let screen = screen() ?? NSScreen.main ?? NSScreen.screens.first else { return }
        let visible = screen.visibleFrame
        let (writing, size) = Self.fitted(content, in: visible.size) { [weak self] isInside in
            self?.isPointedAt = isInside
            self?.reportReading()
        } onClose: { [weak self] in
            self?.viewModel.dismissDesktopText()
        }
        let view = DesktopTextView(
            writing: writing, place: Self.place(in: visible, besides: viewModel.panelCorner, drawings: drawings)
        ) { [weak self] in
            guard let self, ProcessInfo.processInfo.systemUptime - shownAt >= Self.noticed else { return }
            viewModel.dismissDesktopText()
        }
        panel.contentView = Self.host(view)
        // The bar, the menu bar and the Dock lie above it, and stay as they are.
        panel.setFrame(
            drawings ? Self.frame(size, in: visible, besides: viewModel.panelCorner) : screen.frame, display: true
        )
        guard isNew || !panel.isVisible else { return tracker.publishCurrentFrames() }
        shownAt = ProcessInfo.processInfo.systemUptime
        panel.ignoresMouseEvents = false
        panel.alphaValue = fades ? 0 : 1
        panel.orderFrontRegardless()
        if fades {
            NSAnimationContext.runAnimationGroup { context in
                context.duration = 0.18
                panel.animator().alphaValue = 1
            }
        }
        tracker.publishCurrentFrames()
    }

    /// For whoever has no pointer. It goes back when the answer is closed.
    public func takeKeyboard() {
        if let panel, panel.isVisible { panel.makeKey() }
    }

    private func reportReading() {
        viewModel.readDesktopText(isPointedAt || hasKeyboard)
    }

    private func hide() {
        guard let panel, panel.isVisible else { return }
        panel.orderOut(nil)
        (isPointedAt, hasKeyboard) = (false, false)
        tracker.publishCurrentFrames()
    }

    /// The window is as large as `fitted` says. Left to itself, SwiftUI makes it as high as the text
    /// would be in its narrowest form, which is thousands of points below the screen.
    static func host(_ view: DesktopTextView) -> NSView {
        let host = FirstClickHostingView(rootView: view)
        host.sizingOptions = []
        return host
    }

    /// The text in the largest letters that fit, and how much room that takes, with its reach.
    static func fitted(
        _ content: DesktopText,
        in screen: NSSize,
        onHover: @escaping (Bool) -> Void = { _ in },
        onClose: @escaping () -> Void = {}
    ) -> (DesktopWriting, NSSize) {
        let room = screen.height * 0.78
        let outside = 2 * DesktopWriting.reach
        func needed(_ view: DesktopWriting) -> NSSize {
            // Lines of more than some seventy letters are hard to follow.
            let width = min(screen.width * 0.72, view.size * 36)
            let limit = NSSize(width: width + outside, height: .greatestFiniteMagnitude)
            let size = NSHostingController(rootView: view).sizeThatFits(in: limit)
            return NSSize(width: ceil(size.width), height: ceil(size.height))
        }
        let isFact = if case .fact = content.blocks.first { true } else { false }
        let sizes = isFact ? DesktopWriting.sizes[...] : DesktopWriting.sizes[2...]
        for size in sizes {
            let view = DesktopWriting(content: content, size: size, onHover: onHover, onClose: onClose)
            let whole = needed(view)
            // A fact is seen at a glance only in one line. In small letters it may take more.
            let isInOneLine = size < 49 || whole.height - outside < size * 2
            if whole.height - outside <= room, isInOneLine || !isFact { return (view.wide(whole.width), whole) }
        }
        let view = DesktopWriting(
            content: content,
            size: DesktopWriting.sizes[DesktopWriting.sizes.count - 1],
            scrollHeight: room,
            onHover: onHover,
            onClose: onClose
        )
        let whole = needed(view)
        return (view.wide(whole.width), whole)
    }

    static func place(in visible: NSRect, besides corner: TopCorner, drawings: Bool) -> DesktopTextView.Place {
        drawings ? .besideDrawings : .wholeScreen(margin: visible.width * 0.06, isAtTheRight: corner == .topLeft)
    }

    /// Of the window with the text alone, if the rest of the screen has to stay as it is.
    static func frame(_ writing: NSSize, in visible: NSRect, besides corner: TopCorner) -> NSRect {
        let haze = DesktopTextView.haze
        let more = 2 * (haze - DesktopWriting.reach)
        let size = NSSize(width: writing.width + more, height: writing.height + more)
        let margin = visible.width * 0.06
        let x = corner == .topLeft ? visible.maxX - margin + haze - size.width : visible.minX + margin - haze
        return NSRect(
            x: x.rounded(), y: (visible.midY - size.height / 2).rounded(), width: size.width, height: size.height
        )
    }

    private func makePanel() -> DesktopTextPanel {
        let panel = DesktopTextPanel(
            contentRect: NSRect(x: 0, y: 0, width: 400, height: 200),
            styleMask: [.nonactivatingPanel, .borderless, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        panel.level = .floating
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        panel.isFloatingPanel = true
        panel.hidesOnDeactivate = false
        panel.becomesKeyOnlyIfNeeded = true
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.animationBehavior = .none
        panel.title = Strings.DesktopText.windowTitle
        panel.onCancel = { [weak self] in self?.viewModel.dismissDesktopText() }
        panel.onKeyboard = { [weak self] has in
            self?.hasKeyboard = has
            self?.reportReading()
        }
        self.panel = panel
        tracker.register(panel)
        return panel
    }
}
