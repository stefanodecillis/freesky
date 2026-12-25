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
        if let window {
            window.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
            tracker.publishCurrentFrames()
            return
        }

        let created = NSWindow(
            contentRect: NSRect(origin: .zero, size: SettingsView.size),
            styleMask: [.titled, .closable, .miniaturizable],
            backing: .buffered,
            defer: false
        )
        created.title = Strings.Settings.windowTitle
        created.isReleasedWhenClosed = false
        created.center()
        created.contentView = NSHostingView(rootView: SettingsView(viewModel: viewModel))
        self.window = created

        tracker.register(created)
        created.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        tracker.publishCurrentFrames()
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
        if let window {
            window.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
            tracker.publishCurrentFrames()
            return
        }

        let firstStep: FirstRunStep = ModelSetup.isDone(viewModel.config) ? .permissions : .model
        let content = FirstRunView(viewModel: viewModel, initialStep: firstStep) { [weak self] firstTask in
            self?.window?.orderOut(nil)
            self?.tracker.publishCurrentFrames()
            self?.viewModel.showPanel()
            if let firstTask {
                self?.viewModel.submitInstruction(firstTask)
            }
        }

        let created = NSWindow(
            contentRect: NSRect(origin: .zero, size: FirstRunView.size),
            styleMask: [.titled, .closable],
            backing: .buffered,
            defer: false
        )
        created.title = Strings.FirstRun.windowTitle
        created.isReleasedWhenClosed = false
        created.center()
        created.contentView = NSHostingView(rootView: content)
        self.window = created

        tracker.register(created)
        created.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        tracker.publishCurrentFrames()
    }
}
