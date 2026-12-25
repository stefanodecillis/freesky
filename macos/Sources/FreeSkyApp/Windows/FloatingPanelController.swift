import AppKit
import FreeSkyKit
import SwiftUI

/// Non-activating floating panel that honours `control.keep_focus`.
final class FreeSkyNSPanel: NSPanel {
    var allowsKeyFocus: Bool = true

    override var canBecomeKey: Bool {
        allowsKeyFocus
    }

    override var canBecomeMain: Bool {
        false
    }
}

/// Manages the single long-lived floating panel: created once, shown/hidden instantly,
/// pinned at top right by default, draggable to top left, growing downward.
@MainActor
public final class FloatingPanelController {
    private static let cornerInset: CGFloat = 16

    private let viewModel: AppViewModel
    private let tracker: OwnWindowTracker
    private let panel: FreeSkyNSPanel
    private let hostingView: NSHostingView<FloatingPanelView>
    private var dragStartOrigin: CGPoint?
    private var isVisible = false

    public init(viewModel: AppViewModel, tracker: OwnWindowTracker) {
        self.viewModel = viewModel
        self.tracker = tracker

        let panel = FreeSkyNSPanel(
            contentRect: NSRect(x: 0, y: 0, width: FloatingPanelView.width, height: 108),
            styleMask: [.nonactivatingPanel, .borderless, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        panel.level = .statusBar
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        panel.isFloatingPanel = true
        panel.hidesOnDeactivate = false
        panel.becomesKeyOnlyIfNeeded = true
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.isMovableByWindowBackground = false
        panel.animationBehavior = .none

        let rootView = FloatingPanelView(viewModel: viewModel)
        let hostingView = NSHostingView(rootView: rootView)
        hostingView.translatesAutoresizingMaskIntoConstraints = false

        self.panel = panel
        self.hostingView = hostingView

        panel.contentView = hostingView
        hostingView.rootView = FloatingPanelView(
            viewModel: viewModel,
            onDragHeaderChanged: { [weak self] translation in
                self?.handleHeaderDragChanged(translation)
            },
            onDragHeaderEnded: { [weak self] in
                self?.handleHeaderDragEnded()
            }
        )

        tracker.register(panel)
        snapToCorner(viewModel.panelCorner, animated: false)
    }

    public var screen: NSScreen? { panel.screen }

    public func setVisible(_ visible: Bool) {
        isVisible = visible
        updateFocusAllowance()
        if visible {
            resizeToFitContent(preserveTopEdge: false)
            snapToCorner(viewModel.panelCorner, animated: false)
            panel.orderFrontRegardless()
            if viewModel.canPanelKeepFocus && viewModel.sessionState != .executing {
                panel.makeKey()
            }
        } else {
            panel.orderOut(nil)
        }
        tracker.publishCurrentFrames()
    }

    public func syncLayoutAndFocus() {
        updateFocusAllowance()
        resizeToFitContent(preserveTopEdge: true)
    }

    public func snapToCorner(_ corner: TopCorner, animated: Bool) {
        guard let screen = activeScreen() else { return }
        let visible = screen.visibleFrame
        let size = fittedSize()
        let x: CGFloat = corner == .topRight
            ? visible.maxX - size.width - Self.cornerInset
            : visible.minX + Self.cornerInset
        let y: CGFloat = visible.maxY - size.height - Self.cornerInset
        let target = NSRect(origin: CGPoint(x: x, y: y), size: size)

        let shouldAnimate = animated && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        if shouldAnimate {
            panel.setFrame(target, display: true, animate: true)
        } else {
            panel.setFrame(target, display: true)
        }
        tracker.publishCurrentFrames()
    }

    private func updateFocusAllowance() {
        let allowed = viewModel.canPanelKeepFocus
        panel.allowsKeyFocus = allowed
        if !allowed && panel.isKeyWindow {
            panel.resignKey()
        }
    }

    private func resizeToFitContent(preserveTopEdge: Bool) {
        let targetSize = fittedSize()
        var frame = panel.frame
        if abs(frame.size.height - targetSize.height) < 1 && abs(frame.size.width - targetSize.width) < 1 {
            return
        }
        if preserveTopEdge {
            let topEdge = frame.maxY
            frame.origin.y = topEdge - targetSize.height
        }
        frame.size = targetSize
        panel.setFrame(frame, display: true)
        if isVisible {
            tracker.publishCurrentFrames()
        }
    }

    private func fittedSize() -> NSSize {
        hostingView.layoutSubtreeIfNeeded()
        let fitting = hostingView.fittingSize
        return NSSize(
            width: FloatingPanelView.width,
            height: max(92, min(420, fitting.height))
        )
    }

    private func handleHeaderDragChanged(_ translation: CGSize) {
        if dragStartOrigin == nil {
            dragStartOrigin = panel.frame.origin
        }
        guard let start = dragStartOrigin else { return }
        // SwiftUI drag translation is top-left (+y downward); AppKit window origin is bottom-left (+y upward).
        let nextOrigin = CGPoint(x: start.x + translation.width, y: start.y - translation.height)
        panel.setFrameOrigin(nextOrigin)
        tracker.publishCurrentFrames()
    }

    private func handleHeaderDragEnded() {
        dragStartOrigin = nil
        guard let screen = activeScreen() else { return }
        let panelCenterX = panel.frame.midX
        let screenMidX = screen.visibleFrame.midX
        let chosen: TopCorner = panelCenterX < screenMidX ? .topLeft : .topRight
        viewModel.panelCorner = chosen
        snapToCorner(chosen, animated: true)
    }

    private func activeScreen() -> NSScreen? {
        let mouse = NSEvent.mouseLocation
        return NSScreen.screens.first { $0.frame.contains(mouse) } ?? NSScreen.main ?? NSScreen.screens.first
    }
}
