import AppKit
import FreeSkyKit
import SwiftUI

/// Non-activating confirmation panel that intercepts Escape/Return only after the 400 ms guard
/// and maps both strictly to "Don't Allow" so stray keypresses can never approve an action.
private final class ConfirmationNSPanel: NSPanel {
    var onCancelKey: (() -> Void)?

    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }

    override func keyDown(with event: NSEvent) {
        // Escape (53) or Return (36 / 76): trigger default "Don't Allow" (guarded by 400 ms check).
        if event.keyCode == 53 || event.keyCode == 36 || event.keyCode == 76 {
            onCancelKey?()
            return
        }
        // Ignore all other keys while confirmation is open.
    }
}

@MainActor
public final class ConfirmationWindowController {
    private let viewModel: AppViewModel
    private let tracker: OwnWindowTracker
    /// The lower edge of the bar, from which the question hangs.
    private let below: () -> CGPoint?
    private var panel: ConfirmationNSPanel?

    private var shownPlace: (picture: FreeSkyKit.Picture, image: NSImage)?

    public init(viewModel: AppViewModel, tracker: OwnWindowTracker, below: @escaping () -> CGPoint? = { nil }) {
        self.viewModel = viewModel
        self.tracker = tracker
        self.below = below
    }

    public func sync() {
        guard let pending = viewModel.pendingConfirmation else {
            hide()
            return
        }

        let cardView = ConfirmationCardView(
            confirmation: pending,
            isInteractive: viewModel.confirmationInputUnlocked,
            isListening: viewModel.capturingMicrophone,
            place: placeOfTheStep(),
            onDontAllow: { [weak self] in
                self?.viewModel.answerConfirmation(approve: false)
            },
            onAllowOnce: { [weak self] in
                self?.viewModel.answerConfirmation(approve: true)
            }
        )

        if let panel {
            if let hosting = panel.contentView as? NSHostingView<ConfirmationCardView> {
                hosting.rootView = cardView
                hosting.layoutSubtreeIfNeeded()
                let height = hosting.fittingSize.height.rounded(.up)
                // Not while it is as it should be: that would stop it on its way down.
                if panel.frame.height != height {
                    var frame = panel.frame
                    frame.origin.y = frame.maxY - height
                    frame.size.height = height
                    panel.setFrame(frame, display: true)
                }
            }
            if !panel.isVisible {
                present(panel)
            }
            tracker.publishCurrentFrames()
            return
        }

        let hosting = NSHostingView(rootView: cardView)
        hosting.layoutSubtreeIfNeeded()
        let initialHeight = hosting.fittingSize.height.rounded(.up)

        let created = ConfirmationNSPanel(
            contentRect: NSRect(x: 0, y: 0, width: ConfirmationCardView.width, height: initialHeight),
            styleMask: [.nonactivatingPanel, .borderless, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        created.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        created.isFloatingPanel = true
        // After the line above, which puts it back to an ordinary floating window.
        created.level = .screenSaver
        created.hidesOnDeactivate = false
        created.isOpaque = false
        created.backgroundColor = .clear
        created.hasShadow = false
        created.contentView = hosting
        created.onCancelKey = { [weak self] in
            self?.viewModel.answerConfirmation(approve: false)
        }

        self.panel = created
        tracker.register(created)
        present(created)
        tracker.publishCurrentFrames()
    }

    /// The picture is not read again for every change of the card.
    private func placeOfTheStep() -> NSImage? {
        guard viewModel.insideApp != nil, let picture = viewModel.insidePicture else {
            shownPlace = nil
            return nil
        }
        if shownPlace?.picture != picture {
            shownPlace = NSImage(data: picture.jpeg).map { (picture, $0) }
        }
        return shownPlace?.image
    }

    public func hide() {
        guard let panel else { return }
        panel.orderOut(nil)
        tracker.publishCurrentFrames()
    }

    /// Drops from the bar, which has turned to the same colour.
    private func present(_ panel: NSPanel) {
        let visible = (NSScreen.main ?? NSScreen.screens.first)?.visibleFrame ?? .zero
        let edge = below() ?? CGPoint(x: visible.midX, y: visible.maxY - 60)
        let place = CGPoint(
            x: (edge.x - panel.frame.width / 2).rounded(), y: edge.y - 8 - panel.frame.height
        )
        guard !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else {
            panel.setFrameOrigin(place)
            panel.orderFrontRegardless()
            return
        }
        panel.setFrameOrigin(CGPoint(x: place.x, y: place.y + 8))
        panel.alphaValue = 0
        panel.orderFrontRegardless()
        Task { [weak self] in
            // By then the label that was in this place is gone.
            try? await Task.sleep(for: .seconds(0.08))
            NSAnimationContext.runAnimationGroup { context in
                context.duration = 0.2
                context.timingFunction = CAMediaTimingFunction(name: .easeOut)
                panel.animator().alphaValue = 1
                // The origin alone cannot be animated.
                panel.animator().setFrame(NSRect(origin: place, size: panel.frame.size), display: true)
            } completionHandler: {
                Task { @MainActor in self?.tracker.publishCurrentFrames() }
            }
        }
    }
}
