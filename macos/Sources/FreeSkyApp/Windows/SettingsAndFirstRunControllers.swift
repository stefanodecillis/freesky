import AppKit
import SwiftUI

@MainActor
public final class SettingsWindowController {
    private let viewModel: AppViewModel
    private let tracker: OwnWindowTracker
    private var window: NSWindow?
    /// Tests have a window of their own, and never bring it forward.
    var newWindow: () -> NSWindow = { NSWindow() }
    var bringForward: (NSWindow) -> Void = { window in
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    public init(viewModel: AppViewModel, tracker: OwnWindowTracker) {
        self.viewModel = viewModel
        self.tracker = tracker
    }

    public func show() {
        if window == nil {
            let window = Self.makeWindow(viewModel, in: newWindow())
            follow(window)
            window.center()
            window.setFrameAutosaveName("FreeSky Settings")
            tracker.register(window)
            self.window = window
        }
        // Something may have been started, or be back, since the last time.
        viewModel.loadModels(again: true)
        window.map(bringForward)
        viewModel.areSettingsOpen = true
        viewModel.isSettingsWindowThere = true
        tracker.publishCurrentFrames()
    }

    /// The window is kept when it is closed, and its views do not hear of it: for them nothing disappears.
    private func follow(_ window: NSWindow) {
        for (name, isOpen) in [
            (NSWindow.willCloseNotification, false), (NSWindow.didMiniaturizeNotification, false),
            (NSWindow.didDeminiaturizeNotification, true),
        ] {
            NotificationCenter.default.addObserver(forName: name, object: window, queue: .main) { [weak viewModel, weak window] _ in
                MainActor.assumeIsolated {
                    // What is being written in a field counts, as when somebody goes on to another.
                    if !isOpen { window?.makeFirstResponder(nil) }
                    viewModel?.areSettingsOpen = isOpen
                    if name == NSWindow.willCloseNotification { viewModel?.isSettingsWindowThere = false }
                }
            }
        }
    }

    /// With the sidebar up to the upper edge, as macOS makes them.
    static func makeWindow(
        _ viewModel: AppViewModel, in window: NSWindow = NSWindow(), forPicture: Bool = false
    ) -> NSWindow {
        let hosting = SettingsHosting(
            rootView: SettingsView(viewModel: viewModel).environment(\.isStaticPreviewRender, forPicture)
        )
        hosting.sceneBridgingOptions = [.title, .toolbars]
        window.styleMask = [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView]
        window.contentViewController = hosting
        window.toolbarStyle = .unified
        window.title = Strings.Settings.windowTitle
        window.isReleasedWhenClosed = false
        window.setContentSize(SettingsView.size)
        return window
    }
}

/// Takes Command Z for what was removed on a page. Without this it is left to macOS where the key goes from a list or a
/// button, and macOS 26 brings nothing back.
final class SettingsHosting<Content: View>: NSHostingController<Content> {
    /// A field that is being written in has one of its own, and that comes first.
    private var managers: [UndoManager] {
        [view.window?.firstResponder?.undoManager, view.window?.undoManager].compactMap { $0 }
    }

    @objc func undo(_ sender: Any?) {
        guard let manager = managers.first(where: \.canUndo) else { return NSSound.beep() }
        manager.undo()
    }

    @objc func redo(_ sender: Any?) {
        guard let manager = managers.first(where: \.canRedo) else { return NSSound.beep() }
        manager.redo()
    }
}

@MainActor
public final class FirstRunWindowController {
    private let viewModel: AppViewModel
    private let tracker: OwnWindowTracker
    private var window: NSWindow?
    private var closing: NSObjectProtocol?
    /// As for the settings.
    var newWindow: () -> NSWindow = { NSWindow() }
    var bringForward: (NSWindow) -> Void = { window in
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
    }

    public init(viewModel: AppViewModel, tracker: OwnWindowTracker) {
        self.viewModel = viewModel
        self.tracker = tracker
    }

    public func show() {
        // It begins from the start each time it is opened.
        if window?.isVisible != true {
            let step: FirstRunStep = FirstRunView.hasModel(viewModel.config) ? .permissions : .ai
            let window = Self.makeWindow(viewModel, step: step, in: newWindow()) { [weak self] in
                self?.window?.orderOut(nil)
                self?.viewModel.isSetupOpen = false
                self?.tracker.publishCurrentFrames()
                self?.viewModel.showPanel()
            }
            window.center()
            tracker.register(window)
            self.window = window
            closing.map(NotificationCenter.default.removeObserver)
            closing = NotificationCenter.default.addObserver(
                forName: NSWindow.willCloseNotification, object: window, queue: .main
            ) { [weak viewModel] _ in
                MainActor.assumeIsolated {
                    guard let viewModel else { return }
                    viewModel.isSetupOpen = false
                    // Whoever closes the last page has seen it all, and it does not come back at every start. On an
                    // earlier one, nobody has seen yet what they can choose about usage data.
                    if viewModel.isSetupAtItsEnd, !viewModel.config.general.onboarded {
                        viewModel.updateConfig { $0.general.onboarded = true }
                    }
                }
            }
        }
        window.map(bringForward)
        viewModel.isSetupOpen = true
        tracker.publishCurrentFrames()
    }

    static func makeWindow(
        _ viewModel: AppViewModel, step: FirstRunStep, in window: NSWindow = NSWindow(), forPicture: Bool = false,
        onFinish: @escaping () -> Void
    ) -> NSWindow {
        window.styleMask = [.titled, .closable, .fullSizeContentView]
        window.setContentSize(FirstRunView.size)
        window.title = Strings.FirstRun.windowTitle
        window.titleVisibility = .hidden
        window.titlebarAppearsTransparent = true
        window.isMovableByWindowBackground = true
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(
            rootView: FirstRunView(viewModel: viewModel, initialStep: step, onFinish: onFinish)
                .environment(\.isStaticPreviewRender, forPicture)
        )
        return window
    }
}
