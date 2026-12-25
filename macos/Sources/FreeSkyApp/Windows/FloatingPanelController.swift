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

/// The window of the bar: built once, at the top of the screen, as wide as the bar and as high as
/// what it shows. The bar moves inside it, so the window itself never has to.
@MainActor
public final class FloatingPanelController {
    /// As long as the bar takes to close.
    private static let closing: TimeInterval = 0.2

    private let viewModel: AppViewModel
    private let tracker: OwnWindowTracker
    private let presentation = BarPresentation(isOpen: false)
    private let panel: FreeSkyNSPanel
    private let hostingView: NSHostingView<FloatingPanelView>
    private var dragStartOrigin: CGPoint?
    private var isVisible = false
    private var pendingShrink: Task<Void, Never>?

    public init(viewModel: AppViewModel, tracker: OwnWindowTracker) {
        self.viewModel = viewModel
        self.tracker = tracker

        let panel = FreeSkyNSPanel(
            contentRect: NSRect(x: 0, y: 0, width: FloatingPanelView.width, height: 68),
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

        let hostingView = NSHostingView(rootView: FloatingPanelView(viewModel: viewModel, presentation: presentation))
        hostingView.translatesAutoresizingMaskIntoConstraints = false
        self.panel = panel
        self.hostingView = hostingView
        panel.contentView = hostingView
        hostingView.rootView = FloatingPanelView(
            viewModel: viewModel,
            presentation: presentation,
            onDragChanged: { [weak self] in self?.drag(by: $0) },
            onDragEnded: { [weak self] in self?.endDrag() }
        )

        tracker.register(panel)
        snapToCorner(viewModel.panelCorner, animated: false)
    }

    public var screen: NSScreen? { panel.screen }

    /// The middle of the lower edge of the pill, for what hangs from it.
    public var pillBottom: CGPoint {
        CGPoint(x: panel.frame.midX, y: panel.frame.maxY - FloatingPanelView.margin - FloatingPanelView.pillHeight)
    }

    public func setVisible(_ visible: Bool) {
        guard visible != isVisible else {
            if visible { takeKeyboardIfAllowed() }
            return
        }
        isVisible = visible
        updateFocusAllowance()
        let reduceMotion = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        if visible {
            snapToCorner(viewModel.panelCorner, animated: false)
            panel.orderFrontRegardless()
            takeKeyboardIfAllowed()
            withAnimation(reduceMotion ? nil : .spring(duration: 0.3, bounce: 0.22)) {
                presentation.isOpen = true
            }
        } else {
            if panel.isKeyWindow {
                panel.resignKey()
            }
            withAnimation(reduceMotion ? nil : .easeIn(duration: Self.closing)) {
                presentation.isOpen = false
            }
            Task { [weak self] in
                try? await Task.sleep(for: .seconds(reduceMotion ? 0 : Self.closing))
                guard let self, !self.isVisible else { return }
                self.panel.orderOut(nil)
                self.tracker.publishCurrentFrames()
            }
        }
        tracker.publishCurrentFrames()
    }

    private func takeKeyboardIfAllowed() {
        if viewModel.canPanelKeepFocus && viewModel.sessionState != .executing {
            panel.makeKey()
        }
    }

    public func syncLayoutAndFocus() {
        updateFocusAllowance()
        resizeToFitContent()
    }

    public func snapToCorner(_ corner: TopCorner, animated: Bool) {
        guard let screen = activeScreen() else { return }
        let visible = screen.visibleFrame
        let size = fittedSize()
        let x = switch corner {
        case .topLeft: visible.minX
        case .topCentre: (visible.midX - size.width / 2).rounded()
        case .topRight: visible.maxX - size.width
        }
        let target = NSRect(origin: CGPoint(x: x, y: visible.maxY - size.height), size: size)
        let animates = animated && !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        panel.setFrame(target, display: true, animate: animates)
        tracker.publishCurrentFrames()
    }

    private func updateFocusAllowance() {
        let allowed = viewModel.canPanelKeepFocus
        panel.allowsKeyFocus = allowed
        if !allowed && panel.isKeyWindow {
            panel.resignKey()
        }
    }

    /// Grows at once. Shrinks when what has gone has faded away.
    private func resizeToFitContent() {
        pendingShrink?.cancel()
        pendingShrink = nil
        let height = fittedSize().height
        if height > panel.frame.height {
            setHeight(height)
        } else if height < panel.frame.height {
            pendingShrink = Task { [weak self] in
                try? await Task.sleep(for: .seconds(0.25))
                guard let self, !Task.isCancelled else { return }
                self.setHeight(self.fittedSize().height)
            }
        }
    }

    private func setHeight(_ height: CGFloat) {
        var frame = panel.frame
        guard abs(frame.height - height) >= 1 else { return }
        frame.origin.y = frame.maxY - height
        frame.size.height = height
        panel.setFrame(frame, display: true)
        if isVisible {
            tracker.publishCurrentFrames()
        }
    }

    private func fittedSize() -> NSSize {
        hostingView.layoutSubtreeIfNeeded()
        let least = FloatingPanelView.pillHeight + 2 * FloatingPanelView.margin
        return NSSize(width: FloatingPanelView.width, height: min(420, max(least, hostingView.fittingSize.height.rounded(.up))))
    }

    private func drag(by translation: CGSize) {
        let start = dragStartOrigin ?? panel.frame.origin
        dragStartOrigin = start
        // SwiftUI counts downwards, AppKit upwards.
        panel.setFrameOrigin(CGPoint(x: start.x + translation.width, y: start.y - translation.height))
        tracker.publishCurrentFrames()
    }

    /// To the nearest of the three places at the top.
    private func endDrag() {
        guard let screen = activeScreen() else { return }
        let place = (panel.frame.midX - screen.visibleFrame.minX) / max(1, screen.visibleFrame.width)
        let corner: TopCorner = place < 1 / 3 ? .topLeft : place > 2 / 3 ? .topRight : .topCentre
        viewModel.panelCorner = corner
        snapToCorner(corner, animated: true)
        dragStartOrigin = nil
    }

    /// Where the pointer is.
    private func activeScreen() -> NSScreen? {
        let mouse = NSEvent.mouseLocation
        return NSScreen.screens.first { $0.frame.contains(mouse) } ?? NSScreen.main ?? NSScreen.screens.first
    }
}
