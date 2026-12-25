import AppKit
import SwiftUI

private final class DesktopTextPanel: NSPanel {
    var onCancel: (() -> Void)?

    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }

    override func cancelOperation(_ sender: Any?) {
        onCancel?()
    }

    /// The haze may reach beyond the screen.
    override func constrainFrameRect(_ frameRect: NSRect, to screen: NSScreen?) -> NSRect {
        frameRect
    }
}

/// Writes on the desktop: an answer beside FreeSky's panel, a question or a result below, like a
/// subtitle. It takes the keyboard only when it is clicked, so it can appear while the owner types.
@MainActor
public final class DesktopTextController {
    private let viewModel: AppViewModel
    private let tracker: OwnWindowTracker
    /// Where FreeSky's panel is.
    private let screen: () -> NSScreen?
    private var panel: DesktopTextPanel?
    private var shown: DesktopText?

    public init(viewModel: AppViewModel, tracker: OwnWindowTracker, screen: @escaping () -> NSScreen?) {
        self.viewModel = viewModel
        self.tracker = tracker
        self.screen = screen
    }

    public func sync() {
        guard viewModel.visibleDesktopText != shown else { return }
        shown = viewModel.visibleDesktopText
        guard let content = shown else {
            // At once: the next thing to happen may be a picture of the screen for the agent.
            panel?.orderOut(nil)
            tracker.publishCurrentFrames()
            return
        }

        let panel = self.panel ?? makePanel()
        let visible = (screen() ?? NSScreen.main ?? NSScreen.screens.first)?.visibleFrame ?? .zero
        let (view, size) = Self.fitted(content, in: visible.size) {
            NSPasteboard.general.clearContents()
            NSPasteboard.general.setString(content.text, forType: .string)
        } onClose: { [weak self] in
            self?.viewModel.dismissDesktopText()
        }
        panel.contentView = Self.host(view)
        panel.setFrame(
            Self.frame(size, for: content.kind, in: visible, besides: viewModel.panelCorner), display: true
        )
        let fades = !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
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

    /// The window is as large as `fitted` says. Left to itself, SwiftUI makes it as high as the text
    /// would be in its narrowest form, which is thousands of points below the screen.
    static func host(_ view: DesktopTextView) -> NSView {
        let host = NSHostingView(rootView: view)
        host.sizingOptions = []
        return host
    }

    /// The text in the largest letters that fit, and how much room that takes with the haze.
    static func fitted(
        _ content: DesktopText,
        in screen: NSSize,
        onCopy: @escaping () -> Void = {},
        onClose: @escaping () -> Void = {}
    ) -> (DesktopTextView, NSSize) {
        let isAnswer = content.kind == .answer
        // Lines of more than some fifty letters are hard to follow.
        let width = isAnswer ? min(screen.width * 0.56, 1100) : min(screen.width * 0.6, 1000)
        let room = screen.height * (isAnswer ? 0.8 : 0.4)
        let outside = 2 * DesktopTextView.haze
        func needed(_ view: DesktopTextView) -> NSSize {
            let limit = NSSize(width: width + outside, height: .greatestFiniteMagnitude)
            let size = NSHostingController(rootView: view).sizeThatFits(in: limit)
            return NSSize(width: ceil(size.width), height: ceil(size.height))
        }
        for size in DesktopTextView.sizes {
            let view = DesktopTextView(content: content, size: size, onCopy: onCopy, onClose: onClose)
            let whole = needed(view)
            if whole.height - outside <= room {
                return (view, whole)
            }
        }
        let view = DesktopTextView(
            content: content,
            size: DesktopTextView.sizes[DesktopTextView.sizes.count - 1],
            scrollHeight: room - 60,
            onCopy: onCopy,
            onClose: onClose
        )
        return (view, needed(view))
    }

    static func frame(
        _ size: NSSize, for kind: DesktopText.Kind, in visible: NSRect, besides corner: TopCorner
    ) -> NSRect {
        let haze = DesktopTextView.haze
        guard kind == .answer else {
            return NSRect(
                x: (visible.midX - size.width / 2).rounded(),
                y: (visible.minY + visible.height * 0.07 - haze).rounded(),
                width: size.width,
                height: size.height
            )
        }
        let margin = visible.width * 0.05
        let x = corner == .topRight ? visible.minX + margin - haze : visible.maxX - margin + haze - size.width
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
        self.panel = panel
        tracker.register(panel)
        return panel
    }
}
