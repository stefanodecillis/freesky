import AppKit
import FreeSkyKit

extension NSScreen {
    /// The agent's own display is a screen to AppKit like any other, and nobody sees what is put there.
    var isTheAgents: Bool {
        guard let agents = AgentDisplay.currentID else { return false }
        return (deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value == agents
    }

    /// The screens the user has before them.
    static var ofTheUser: [NSScreen] { screens.filter { !$0.isTheAgents } }

    /// Where FreeSky shows something if nothing says where: `main`, unless that is the agent's own.
    static var mainOfTheUser: NSScreen? {
        if let main, !main.isTheAgents { return main }
        return ofTheUser.first
    }
}

/// Shows the last picture the agent has taken of its own desktop, for a user who wants to look. Only
/// to look at: what happens there is the agent's business until it is done.
@MainActor
public final class OwnDesktopWindowController {
    private let viewModel: AppViewModel
    private let tracker: OwnWindowTracker
    private var window: NSWindow?
    private let picture = NSImageView()
    private var shown: FreeSkyKit.Picture?

    public init(viewModel: AppViewModel, tracker: OwnWindowTracker) {
        self.viewModel = viewModel
        self.tracker = tracker
    }

    public func show() {
        if window == nil {
            let size = NSSize(width: 720, height: 450)
            let window = NSWindow(
                contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled, .closable, .resizable],
                backing: .buffered, defer: true
            )
            window.title = Strings.Lab.windowTitle
            window.isReleasedWhenClosed = false
            window.contentAspectRatio = size
            window.contentMinSize = NSSize(width: 360, height: 225)
            picture.imageScaling = .scaleProportionallyUpOrDown
            picture.setAccessibilityLabel(Strings.Lab.windowTitle)
            window.contentView = picture
            window.backgroundColor = .black
            if let screen = NSScreen.mainOfTheUser {
                let visible = screen.visibleFrame
                window.setFrameOrigin(NSPoint(x: visible.midX - size.width / 2, y: visible.midY - size.height / 2))
            }
            tracker.register(window)
            self.window = window
        }
        sync()
        window?.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        tracker.publishCurrentFrames()
    }

    /// The desktop that is gone has nothing left to show.
    public func sync() {
        guard viewModel.ownDesktopIsOpen else {
            if window?.isVisible == true {
                window?.orderOut(nil)
                tracker.publishCurrentFrames()
            }
            return
        }
        guard window?.isVisible == true, shown != viewModel.ownDesktopPicture else { return }
        shown = viewModel.ownDesktopPicture
        picture.image = shown.flatMap { NSImage(data: $0.jpeg) }
    }
}
