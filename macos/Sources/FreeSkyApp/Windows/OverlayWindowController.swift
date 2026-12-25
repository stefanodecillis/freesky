import AppKit
import FreeSkyKit
import SwiftUI

/// Maintains one transparent click-through overlay window per connected display,
/// plus tiny non-activating hit-target panels exclusively over each note's close button.
@MainActor
public final class OverlayWindowController {
    private let viewModel: AppViewModel
    private let ignoredWindowRegistry: IgnoredWindowRegistry?
    private var displayWindows: [DisplayId: (window: NSWindow, bounds: Rect)] = [:]
    private var noteCloseButtons: [UInt64: NSPanel] = [:]
    private var screenObserver: NSObjectProtocol?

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
        if let screenObserver {
            NotificationCenter.default.removeObserver(screenObserver)
            self.screenObserver = nil
        }
    }

    public func sync() {
        let hasVisualContent = !viewModel.overlays.isEmpty || viewModel.agentCursor != nil
        guard hasVisualContent else {
            hideAll()
            return
        }

        let primaryHeight = OwnWindowTracker.primaryDisplayHeight()
        guard primaryHeight > 0 else { return }

        var activeDisplayIDs = Set<DisplayId>()
        for screen in NSScreen.screens {
            guard let id = Self.displayID(for: screen) else { continue }
            activeDisplayIDs.insert(id)
            let bounds = CoordinateSpaceConverter.appKitToTopLeft(
                rect: screen.frame,
                primaryDisplayHeight: primaryHeight
            )
            let overlayView = OverlayView(
                displayBounds: bounds,
                items: viewModel.overlays,
                agentCursor: viewModel.agentCursor,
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
        ignoredWindowRegistry?.set([])
    }

    private func publishIgnoredOverlayWindowIDs() {
        let ids = Set(
            displayWindows.values
                .filter { $0.window.isVisible && $0.window.windowNumber > 0 }
                .map { UInt32($0.window.windowNumber) }
        )
        ignoredWindowRegistry?.set(ids)
    }

    private func syncNoteCloseTargets(primaryHeight: Double) {
        var validNoteIds = Set<UInt64>()

        for item in viewModel.overlays {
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
