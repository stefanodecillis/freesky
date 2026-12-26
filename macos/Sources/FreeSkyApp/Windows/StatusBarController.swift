import AppKit
import FreeSkyKit

/// Always-present menu bar item with all options, and an unmistakable capture indicator whenever
/// the screen or microphone is being captured.
@MainActor
public final class StatusBarController: NSObject, NSMenuDelegate {
    private let viewModel: AppViewModel
    private let statusItem: NSStatusItem
    private let menu = NSMenu()

    public init(viewModel: AppViewModel) {
        self.viewModel = viewModel
        self.statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        super.init()
        menu.delegate = self
        statusItem.menu = menu
        updateIndicator()
    }

    public func updateIndicator() {
        guard let button = statusItem.button else { return }

        let what: String? = switch (viewModel.capturingScreen, viewModel.capturingMicrophone) {
        case (true, true): Strings.MenuBar.capturingBoth
        case (true, false): Strings.MenuBar.capturingScreen
        case (false, true): Strings.MenuBar.capturingMic
        case (false, false): viewModel.isTaskRunning ? Strings.MenuBar.idleStatus : nil
        }
        // During a task the recording goes on and off with every picture. Only the colour does, not the shape.
        button.image = if viewModel.isCapturingAnything {
            viewModel.capturingScreen ? Self.recording : Self.listening
        } else {
            viewModel.isTaskRunning ? Self.working : Self.resting
        }
        button.toolTip = what.map { "\(Strings.appName), \($0)" } ?? Strings.appName
        button.setAccessibilityLabel(button.toolTip)
    }

    private static let resting = Icon.mark.image(size: 19)
    private static let working = disc(.mark, nil)
    private static let recording = disc(.mark, .systemRed)
    private static let listening = disc(.microphone, .systemRed)

    /// White on a disc of this colour, or cut out of one in the colour of the menu bar.
    static func disc(_ icon: Icon, _ colour: NSColor?) -> NSImage {
        // Not the shared one, which would lose its colour.
        let drawing = icon.image(size: 12).copy() as? NSImage ?? NSImage()
        drawing.isTemplate = false
        let image = NSImage(size: NSSize(width: 19, height: 19), flipped: false) { all in
            (colour ?? .black).setFill()
            NSBezierPath(ovalIn: all.insetBy(dx: 0.75, dy: 0.75)).fill()
            // The pointer leans to its tip, and looks centred a little further down and to the right.
            let shift: CGFloat = icon == .mark ? 0.6 : 0
            drawing.draw(
                in: NSRect(x: 3.5 + shift, y: 3.5 - shift, width: 12, height: 12), from: .zero,
                operation: colour == nil ? .destinationOut : .sourceOver, fraction: 1
            )
            return true
        }
        image.isTemplate = colour == nil
        return image
    }

    public func menuNeedsUpdate(_ menu: NSMenu) {
        PanelMenu.fill(menu, for: viewModel)
    }
}
