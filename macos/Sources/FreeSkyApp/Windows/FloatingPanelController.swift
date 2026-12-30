import AppKit
import FreeSkyKit
import SwiftUI

/// Non-activating floating panel that honours `control.keep_focus`.
final class FreeSkyNSPanel: NSPanel {
    var allowsKeyFocus: Bool = true

    /// Where the keyboard belongs when this window gets it.
    weak var field: NSView?
    /// The keyboard went somewhere else.
    var onResignKey: (() -> Void)?
    /// The options, for whoever clicks on the bar with the other button.
    var options: (() -> NSMenu)?

    override func sendEvent(_ event: NSEvent) {
        let isOther = event.type == .rightMouseDown
            || (event.type == .leftMouseDown && event.modifierFlags.contains(.control))
        if isOther, let options, let contentView {
            NSMenu.popUpContextMenu(options(), with: event, for: contentView)
        } else {
            super.sendEvent(event)
        }
    }

    override var canBecomeKey: Bool {
        allowsKeyFocus
    }

    override func becomeKey() {
        super.becomeKey()
        if firstResponder === self {
            makeFirstResponder(field)
        }
    }

    override func resignKey() {
        super.resignKey()
        onResignKey?()
    }

    /// `resignKey()` alone only tells the window. The keys would go on coming here, and not to the
    /// application the owner types in. They go back when the window that has them closes, so that is
    /// one nobody sees.
    func giveUpKeyboard() {
        guard isKeyWindow else { return }
        let taker = KeyboardTaker(
            contentRect: NSRect(origin: frame.origin, size: NSSize(width: 1, height: 1)),
            styleMask: [.nonactivatingPanel, .borderless], backing: .buffered, defer: false
        )
        taker.isReleasedWhenClosed = false
        taker.alphaValue = 0
        taker.orderFrontRegardless()
        taker.makeKey()
        taker.orderOut(nil)
    }

    override var canBecomeMain: Bool {
        false
    }
}

private final class KeyboardTaker: NSPanel {
    override var canBecomeKey: Bool { true }
}

/// Counts from the top, so that what is in it stays there while the window grows and shrinks.
private final class TopView: NSView {
    override var isFlipped: Bool { true }
}

/// The window of the bar: built once, at the top of the screen, as wide as the bar and as high as
/// what it shows. The bar changes inside it. During a task the window hangs a little lower, and the
/// animation is in the room above it.
@MainActor
public final class FloatingPanelController {
    /// As long as the bar takes to close.
    private static let closing: TimeInterval = 0.2
    private static let moving: TimeInterval = 0.26
    private static let maxHeight: CGFloat = 420

    private let viewModel: AppViewModel
    private let tracker: OwnWindowTracker
    private let presentation = BarPresentation(isOpen: false)
    private let panel: FreeSkyNSPanel
    private let hostingView: NSHostingView<FloatingPanelView>
    private let working: WorkingWindow
    /// The upper left corner between tasks, and how far below it the window hangs now.
    private var place = CGPoint.zero
    private var lowered: CGFloat = 0
    private var settling: Task<Void, Never>?
    /// From the pointer to the origin of the window.
    private var dragOffset: CGSize?
    private var isVisible = false
    private var pendingShrink: Task<Void, Never>?

    public init(
        viewModel: AppViewModel, tracker: OwnWindowTracker, ignoredWindowRegistry: IgnoredWindowRegistry? = nil
    ) {
        self.viewModel = viewModel
        self.tracker = tracker
        // Drawn now, so that it is there when the first task begins.
        working = WorkingWindow(
            animation: viewModel.config.general.workingAnimation, ignoredWindowRegistry: ignoredWindowRegistry
        )

        let panel = FreeSkyNSPanel(
            contentRect: NSRect(x: 0, y: 0, width: FloatingPanelView.width, height: 68),
            styleMask: [.nonactivatingPanel, .borderless, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        panel.isFloatingPanel = true
        // After the line above, which puts it back to an ordinary floating window.
        panel.level = .statusBar
        panel.hidesOnDeactivate = false
        panel.becomesKeyOnlyIfNeeded = true
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = false
        panel.isMovableByWindowBackground = false
        panel.animationBehavior = .none

        let hostingView = NSHostingView(rootView: FloatingPanelView(viewModel: viewModel, presentation: presentation))
        // Always at its full height behind the window, which shows as much of it as is needed. As the
        // content of the window itself it would resize it on its own, before anything has faded away.
        hostingView.sizingOptions = [.intrinsicContentSize]
        hostingView.frame = NSRect(x: 0, y: 0, width: FloatingPanelView.width, height: Self.maxHeight)
        let content = TopView()
        content.addSubview(hostingView)
        self.panel = panel
        self.hostingView = hostingView
        panel.contentView = content
        hostingView.rootView = FloatingPanelView(
            viewModel: viewModel,
            presentation: presentation,
            onDragChanged: { [weak self] in self?.drag() },
            onDragEnded: { [weak self] in self?.endDrag() }
        )

        panel.options = { [weak viewModel] in
            let menu = NSMenu()
            if let viewModel { PanelMenu.fill(menu, for: viewModel) }
            return menu
        }
        panel.onResignKey = { [weak viewModel] in viewModel?.endTyping() }
        tracker.register(panel)
        snapToCorner(viewModel.panelCorner, animated: false)
    }

    public var screen: NSScreen? { panel.screen }

    /// The middle of the lower edge of the pill, or of the label below it, for what hangs from it.
    public var pillBottom: CGPoint {
        // Where it will be, should it be on its way.
        let bar = frame(height: fittedSize().height)
        return CGPoint(x: bar.midX, y: bar.minY + FloatingPanelView.margin)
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
            lowered = wantedRoom
            snapToCorner(viewModel.panelCorner, animated: false)
            panel.orderFrontRegardless()
            syncWork()
            takeKeyboardIfAllowed()
            withAnimation(reduceMotion ? nil : .spring(duration: 0.3, bounce: 0.22)) {
                presentation.isOpen = true
            }
        } else {
            panel.allowsKeyFocus = false
            panel.giveUpKeyboard()
            syncWork()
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

    /// The owner has clicked into the bar.
    public func takeKeyboard() {
        updateFocusAllowance()
        if panel.allowsKeyFocus { panel.makeKey() }
    }

    private func takeKeyboardIfAllowed() {
        if viewModel.canPanelKeepFocus && viewModel.sessionState != .executing {
            panel.makeKey()
        }
    }

    public func syncLayoutAndFocus() {
        updateFocusAllowance()
        syncWork()
        resizeToFitContent()
    }

    /// The same for the whole task, or the bar would jump with every question.
    private var wantedRoom: CGFloat { viewModel.isTaskRunning ? WorkingWindow.room : 0 }

    private func syncWork() {
        working.use(viewModel.config.general.workingAnimation)
        if wantedRoom != lowered {
            lowered = wantedRoom
            // Whoever is moving it puts it down in the right place.
            if dragOffset == nil { move(to: frame(height: panel.frame.height), animated: isVisible) }
        }
        if isVisible && viewModel.sessionState == .executing {
            working.show(over: panel, margin: FloatingPanelView.margin)
        } else {
            working.hide()
        }
    }

    private func frame(height: CGFloat) -> NSRect {
        NSRect(x: place.x, y: place.y - lowered - height, width: FloatingPanelView.width, height: height)
    }

    /// Together with the animation, which hangs on this window.
    private func move(to frame: NSRect, animated: Bool) {
        settling?.cancel()
        guard animated, !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else {
            panel.setFrame(frame, display: true)
            tracker.publishCurrentFrames()
            return
        }
        NSAnimationContext.runAnimationGroup { context in
            context.duration = Self.moving
            context.timingFunction = CAMediaTimingFunction(name: .easeOut)
            panel.animator().setFrame(frame, display: true)
        }
        // Not when macOS reports the end of it: while the display is off, it does not.
        settling = Task { [weak self] in
            try? await Task.sleep(for: .seconds(Self.moving + 0.1))
            guard let self, !Task.isCancelled, self.dragOffset == nil else { return }
            // What the bar shows may have changed on the way.
            self.panel.setFrame(self.frame(height: self.fittedSize().height), display: true)
            self.working.place(over: self.panel, margin: FloatingPanelView.margin)
            self.tracker.publishCurrentFrames()
        }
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
        place = CGPoint(x: x, y: visible.maxY)
        move(to: frame(height: size.height), animated: animated)
    }

    private func updateFocusAllowance() {
        let allowed = viewModel.canPanelKeepFocus && isVisible
        panel.allowsKeyFocus = allowed
        if !allowed {
            panel.giveUpKeyboard()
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
        guard abs(panel.frame.height - height) >= 1, dragOffset == nil else { return }
        panel.setFrame(frame(height: height), display: true)
        if isVisible {
            tracker.publishCurrentFrames()
        }
    }

    private func fittedSize() -> NSSize {
        hostingView.layoutSubtreeIfNeeded()
        let least = FloatingPanelView.pillHeight + 2 * FloatingPanelView.margin
        return NSSize(width: FloatingPanelView.width, height: min(Self.maxHeight, max(least, hostingView.intrinsicContentSize.height.rounded(.up))))
    }

    /// Measured on the screen, because the window moves under the pointer.
    private func drag() {
        let pointer = NSEvent.mouseLocation
        let origin = panel.frame.origin
        let offset = dragOffset ?? CGSize(width: origin.x - pointer.x, height: origin.y - pointer.y)
        dragOffset = offset
        panel.setFrameOrigin(CGPoint(x: pointer.x + offset.width, y: pointer.y + offset.height))
        tracker.publishCurrentFrames()
    }

    /// To the nearest of the three places at the top.
    private func endDrag() {
        dragOffset = nil
        guard let screen = activeScreen() else { return }
        let place = (panel.frame.midX - screen.visibleFrame.minX) / max(1, screen.visibleFrame.width)
        let corner: TopCorner = place < 1 / 3 ? .topLeft : place > 2 / 3 ? .topRight : .topCentre
        viewModel.panelCorner = corner
        snapToCorner(corner, animated: true)
    }

    /// Where the pointer is.
    private func activeScreen() -> NSScreen? {
        let mouse = NSEvent.mouseLocation
        return NSScreen.screens.first { $0.frame.contains(mouse) } ?? NSScreen.main ?? NSScreen.screens.first
    }
}
