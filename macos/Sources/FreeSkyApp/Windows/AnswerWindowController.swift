import AppKit
import SwiftUI

private final class AnswerNSPanel: NSPanel {
    var onCancel: (() -> Void)?

    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }

    override func cancelOperation(_ sender: Any?) {
        onCancel?()
    }
}

/// Shows the answer to a question at the top left of the screen, away from FreeSky's panel. It
/// takes the keyboard only when it is clicked, so it can appear while the user is typing.
@MainActor
public final class AnswerWindowController {
    private static let inset: CGFloat = 24

    private let viewModel: AppViewModel
    private let tracker: OwnWindowTracker
    private var panel: AnswerNSPanel?
    private var shown: Answer?

    public init(viewModel: AppViewModel, tracker: OwnWindowTracker) {
        self.viewModel = viewModel
        self.tracker = tracker
    }

    public func sync() {
        guard viewModel.answer != shown else { return }
        shown = viewModel.answer
        guard let answer = shown else {
            panel?.orderOut(nil)
            tracker.publishCurrentFrames()
            return
        }

        let panel = self.panel ?? makePanel()
        let visible = (NSScreen.main ?? NSScreen.screens.first)?.visibleFrame ?? .zero
        let hosting = NSHostingView(rootView: AnswerCardView(
            answer: answer,
            maxTextHeight: max(160, visible.height * 0.6),
            onCopy: {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(answer.text, forType: .string)
            },
            onClose: { [weak self] in self?.viewModel.dismissAnswer() }
        ))
        panel.contentView = hosting
        hosting.layoutSubtreeIfNeeded()
        let size = NSSize(width: AnswerCardView.width, height: hosting.fittingSize.height)
        let origin = NSPoint(x: visible.minX + Self.inset, y: visible.maxY - Self.inset - size.height)
        panel.setFrame(NSRect(origin: origin, size: size), display: true)
        panel.orderFrontRegardless()
        tracker.publishCurrentFrames()
    }

    private func makePanel() -> AnswerNSPanel {
        let panel = AnswerNSPanel(
            contentRect: NSRect(x: 0, y: 0, width: AnswerCardView.width, height: 200),
            styleMask: [.nonactivatingPanel, .borderless, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        panel.level = .floating
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        panel.isFloatingPanel = true
        panel.hidesOnDeactivate = false
        panel.becomesKeyOnlyIfNeeded = true
        panel.isMovableByWindowBackground = true
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.title = Strings.Answer.windowTitle
        panel.onCancel = { [weak self] in self?.viewModel.dismissAnswer() }
        self.panel = panel
        tracker.register(panel)
        return panel
    }
}
