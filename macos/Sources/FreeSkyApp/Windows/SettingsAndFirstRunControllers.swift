import AppKit
import SwiftUI

@MainActor
public final class SettingsWindowController {
    private let viewModel: AppViewModel
    private let tracker: OwnWindowTracker
    private var window: NSWindow?

    public init(viewModel: AppViewModel, tracker: OwnWindowTracker) {
        self.viewModel = viewModel
        self.tracker = tracker
    }

    public func show() {
        if window == nil {
            let window = Self.makeWindow(viewModel)
            window.center()
            window.setFrameAutosaveName("FreeSky Settings")
            tracker.register(window)
            self.window = window
        }
        // Something may have been started, or be back, since the last time.
        viewModel.loadModels(again: true)
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        tracker.publishCurrentFrames()
    }

    /// With the sidebar up to the upper edge, as macOS makes them.
    static func makeWindow(_ viewModel: AppViewModel) -> NSWindow {
        let hosting = NSHostingController(rootView: SettingsView(viewModel: viewModel))
        hosting.sceneBridgingOptions = [.title, .toolbars]
        let window = NSWindow(
            contentRect: NSRect(origin: .zero, size: SettingsView.size),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        window.contentViewController = hosting
        window.toolbarStyle = .unified
        window.title = Strings.Settings.windowTitle
        window.isReleasedWhenClosed = false
        window.setContentSize(SettingsView.size)
        return window
    }
}

@MainActor
public final class FirstRunWindowController {
    private let viewModel: AppViewModel
    private let tracker: OwnWindowTracker
    private var window: NSWindow?

    public init(viewModel: AppViewModel, tracker: OwnWindowTracker) {
        self.viewModel = viewModel
        self.tracker = tracker
    }

    public func show() {
        // It begins from the start each time it is opened.
        if window?.isVisible != true {
            let step: FirstRunStep = FirstRunView.hasModel(viewModel.config) ? .permissions : .ai
            let window = Self.makeWindow(viewModel, step: step) { [weak self] task in
                self?.window?.orderOut(nil)
                self?.tracker.publishCurrentFrames()
                self?.viewModel.showPanel()
                if let task {
                    self?.viewModel.submitInstruction(task)
                }
            }
            window.center()
            tracker.register(window)
            self.window = window
        }
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        tracker.publishCurrentFrames()
    }

    static func makeWindow(
        _ viewModel: AppViewModel, step: FirstRunStep, onFinish: @escaping (String?) -> Void
    ) -> NSWindow {
        let window = NSWindow(
            contentRect: NSRect(origin: .zero, size: FirstRunView.size),
            styleMask: [.titled, .closable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        window.title = Strings.FirstRun.windowTitle
        window.titleVisibility = .hidden
        window.titlebarAppearsTransparent = true
        window.isMovableByWindowBackground = true
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(
            rootView: FirstRunView(viewModel: viewModel, initialStep: step, onFinish: onFinish)
        )
        return window
    }
}
