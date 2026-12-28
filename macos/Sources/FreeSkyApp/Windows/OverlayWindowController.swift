import AppKit
import FreeSkyKit
import SwiftUI

/// Maintains one transparent click-through overlay window per connected display,
/// plus tiny non-activating hit-target panels exclusively over each note's close button.
/// The agent's cursor has a small window of its own, because it moves 125 times a second.
@MainActor
public final class OverlayWindowController {
    private let viewModel: AppViewModel
    private let ignoredWindowRegistry: IgnoredWindowRegistry?
    private var displayWindows: [DisplayId: (window: NSWindow, bounds: Rect)] = [:]
    private var noteCloseButtons: [UInt64: NSPanel] = [:]
    private var screenObserver: NSObjectProtocol?
    private let cursorModel = AgentCursorModel()
    private var cursorWindow: NSWindow?

    public init(viewModel: AppViewModel, ignoredWindowRegistry: IgnoredWindowRegistry? = nil) {
        self.viewModel = viewModel
        self.ignoredWindowRegistry = ignoredWindowRegistry
        screenObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.didChangeScreenParametersNotification,
            object: nil,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor in
                self?.sync()
            }
        }
    }

    public func stop() {
        hideAll()
        moveCursor(to: nil)
        if let screenObserver {
            NotificationCenter.default.removeObserver(screenObserver)
            self.screenObserver = nil
        }
    }

    public func sync() {
        guard !viewModel.visibleOverlays.isEmpty else {
            hideAll()
            return
        }

        let primaryHeight = OwnWindowTracker.primaryDisplayHeight()
        guard primaryHeight > 0 else { return }

        var activeDisplayIDs = Set<DisplayId>()
        for screen in NSScreen.ofTheUser {
            guard let id = Self.displayID(for: screen) else { continue }
            activeDisplayIDs.insert(id)
            let bounds = CoordinateSpaceConverter.appKitToTopLeft(
                rect: screen.frame,
                primaryDisplayHeight: primaryHeight
            )
            let overlayView = OverlayView(
                displayBounds: bounds,
                items: viewModel.visibleOverlays,
                onDismissNote: { [weak self] noteId in
                    self?.viewModel.dismissOverlay(id: noteId)
                }
            )

            if let existing = displayWindows[id] {
                existing.window.setFrame(screen.frame, display: false)
                if let hosting = existing.window.contentView as? NSHostingView<OverlayView> {
                    hosting.rootView = overlayView
                }
                if !existing.window.isVisible {
                    existing.window.orderFrontRegardless()
                }
                displayWindows[id] = (existing.window, bounds)
            } else {
                let window = NSWindow(
                    contentRect: screen.frame,
                    styleMask: [.borderless],
                    backing: .buffered,
                    defer: false
                )
                window.level = .floating
                window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
                window.isOpaque = false
                window.backgroundColor = .clear
                window.hasShadow = false
                window.ignoresMouseEvents = true
                window.contentView = NSHostingView(rootView: overlayView)
                window.orderFrontRegardless()
                displayWindows[id] = (window, bounds)
            }
        }

        // Remove windows for disconnected displays.
        for (id, entry) in displayWindows where !activeDisplayIDs.contains(id) {
            entry.window.orderOut(nil)
            displayWindows.removeValue(forKey: id)
        }

        syncNoteCloseTargets(primaryHeight: primaryHeight)
        publishIgnoredOverlayWindowIDs()
    }

    public func hideAll() {
        for entry in displayWindows.values {
            entry.window.orderOut(nil)
        }
        for panel in noteCloseButtons.values {
            panel.orderOut(nil)
        }
        noteCloseButtons.removeAll()
        publishIgnoredOverlayWindowIDs()
    }

    /// Shows the agent's cursor with its tip at the point, or hides it.
    public func moveCursor(to point: Point?) {
        guard let point else {
            guard let cursorWindow, cursorWindow.isVisible else { return }
            cursorWindow.orderOut(nil)
            publishIgnoredOverlayWindowIDs()
            return
        }
        let window = cursorWindow ?? makeCursorWindow()
        cursorWindow = window
        let size = AgentCursorView.size
        window.setFrameOrigin(NSPoint(
            x: point.x - AgentCursorView.tip.x,
            y: OwnWindowTracker.primaryDisplayHeight() - point.y + AgentCursorView.tip.y - size.height
        ))
        if !window.isVisible {
            window.orderFrontRegardless()
            publishIgnoredOverlayWindowIDs()
        }
    }

    /// A short ring around the tip where the agent presses.
    public func showPress(at point: Point) {
        moveCursor(to: point)
        cursorModel.press()
    }

    private func makeCursorWindow() -> NSWindow {
        let window = NSWindow(
            contentRect: NSRect(origin: .zero, size: AgentCursorView.size),
            styleMask: [.borderless],
            backing: .buffered,
            defer: false
        )
        // Above the menus it works in.
        window.level = NSWindow.Level(rawValue: NSWindow.Level.popUpMenu.rawValue + 1)
        window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
        window.isOpaque = false
        window.backgroundColor = .clear
        window.hasShadow = false
        window.ignoresMouseEvents = true
        window.animationBehavior = .none
        window.contentView = NSHostingView(rootView: AgentCursorView(model: cursorModel))
        return window
    }

    private func publishIgnoredOverlayWindowIDs() {
        let windows = displayWindows.values.map(\.window) + [cursorWindow].compactMap { $0 }
        let ids = Set(windows.filter { $0.isVisible && $0.windowNumber > 0 }.map { UInt32($0.windowNumber) })
        ignoredWindowRegistry?.set(ids, of: .drawings)
    }

    private func syncNoteCloseTargets(primaryHeight: Double) {
        var validNoteIds = Set<UInt64>()

        for item in viewModel.visibleOverlays {
            guard case .note(let at, _) = item.shape else { continue }
            guard let displayEntry = displayWindows.values.first(where: { $0.bounds.contains(at) }) else {
                continue
            }
            validNoteIds.insert(item.id)

            let localPoint = CoordinateSpaceConverter.globalToDisplayLocal(
                point: at,
                displayBounds: displayEntry.bounds
            )
            let localButtonFrame = OverlayNoteGeometry.closeButtonFrame(
                for: localPoint,
                displaySize: CGSize(width: displayEntry.bounds.w, height: displayEntry.bounds.h)
            )
            let globalTopLeft = Rect(
                x: displayEntry.bounds.x + Double(localButtonFrame.origin.x),
                y: displayEntry.bounds.y + Double(localButtonFrame.origin.y),
                w: Double(localButtonFrame.width),
                h: Double(localButtonFrame.height)
            )
            let appKitFrame = CoordinateSpaceConverter.topLeftToAppKit(
                rect: globalTopLeft,
                primaryDisplayHeight: primaryHeight
            )

            if let existing = noteCloseButtons[item.id] {
                existing.setFrame(appKitFrame, display: false)
                if !existing.isVisible {
                    existing.orderFrontRegardless()
                }
            } else {
                let buttonPanel = NSPanel(
                    contentRect: appKitFrame,
                    styleMask: [.nonactivatingPanel, .borderless],
                    backing: .buffered,
                    defer: false
                )
                buttonPanel.level = NSWindow.Level(rawValue: NSWindow.Level.floating.rawValue + 1)
                buttonPanel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
                buttonPanel.isOpaque = false
                buttonPanel.backgroundColor = .clear
                buttonPanel.hasShadow = false
                buttonPanel.ignoresMouseEvents = false

                let noteId = item.id
                let button = NSButton(frame: NSRect(origin: .zero, size: appKitFrame.size))
                button.title = ""
                button.isBordered = false
                button.isTransparent = true
                button.setAccessibilityLabel(Strings.Overlay.dismissNote)
                button.target = self
                button.action = #selector(handleNoteCloseClick(_:))
                button.tag = Int(truncatingIfNeeded: noteId)
                buttonPanel.contentView = button
                buttonPanel.orderFrontRegardless()
                noteCloseButtons[noteId] = buttonPanel
            }
        }

        for (id, panel) in noteCloseButtons where !validNoteIds.contains(id) {
            panel.orderOut(nil)
            noteCloseButtons.removeValue(forKey: id)
        }
    }

    @objc private func handleNoteCloseClick(_ sender: NSButton) {
        let noteId = UInt64(bitPattern: Int64(sender.tag))
        viewModel.dismissOverlay(id: noteId)
    }

    private static func displayID(for screen: NSScreen) -> DisplayId? {
        (screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value
    }
}
