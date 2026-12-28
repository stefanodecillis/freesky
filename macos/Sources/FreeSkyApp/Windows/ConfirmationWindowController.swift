import AppKit
import FreeSkyKit
import SwiftUI

/// Never takes the keyboard by itself, so that nothing the owner types elsewhere can answer the question.
/// The shortcut that opens the bar gives it the keyboard, or a click on it.
private final class ConfirmationNSPanel: NSPanel {
    var onKey: ((ConfirmationKey) -> Void)?
    var onKeyboard: ((Bool) -> Void)?

    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }

    override func keyDown(with event: NSEvent) {
        // A key that is held down was meant for something else.
        guard !event.isARepeat, let key = ConfirmationKey(keyCode: event.keyCode) else { return }
        onKey?(key)
    }

    override func becomeKey() {
        super.becomeKey()
        onKeyboard?(true)
    }

    override func resignKey() {
        super.resignKey()
        onKeyboard?(false)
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
            choice: viewModel.confirmationHasKeyboard ? viewModel.confirmationChoice : nil,
            shortcut: ShortcutSpec.parse(viewModel.config.general.shortcut)?.displaySymbols,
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
        created.onKey = { [weak self] in self?.viewModel.press($0) }
        created.onKeyboard = { [weak self] in self?.viewModel.confirmationHasKeyboard = $0 }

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

    public func takeKeyboard() {
        panel?.makeKey()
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
