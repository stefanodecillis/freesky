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

        let screen = viewModel.capturingScreen
        let mic = viewModel.capturingMicrophone

        if screen || mic {
            let symbolName: String
            let tooltip: String
            switch (screen, mic) {
            case (true, true):
                symbolName = "record.circle.fill"
                tooltip = Strings.MenuBar.capturingBoth
            case (true, false):
                symbolName = "record.circle.fill"
                tooltip = Strings.MenuBar.capturingScreen
            case (false, true):
                symbolName = "mic.circle.fill"
                tooltip = Strings.MenuBar.capturingMic
            case (false, false):
                symbolName = "sparkles"
                tooltip = Strings.appName
            }

            let config = NSImage.SymbolConfiguration(pointSize: 14, weight: .semibold)
                .applying(.init(paletteColors: [.white, .systemRed]))
            let image = NSImage(systemSymbolName: symbolName, accessibilityDescription: tooltip)?
                .withSymbolConfiguration(config)
            image?.isTemplate = false
            button.image = image
            button.toolTip = "\(Strings.appName) — \(tooltip)"
        } else if viewModel.isTaskRunning {
            // The same shape without the red: during a task the recording goes on and off with every picture.
            let image = NSImage(systemSymbolName: "record.circle.fill", accessibilityDescription: Strings.MenuBar.idleStatus)
            image?.isTemplate = true
            button.image = image
            button.toolTip = "\(Strings.appName) — \(Strings.MenuBar.idleStatus)"
        } else {
            let image = NSImage(systemSymbolName: "cursorarrow.motionlines", accessibilityDescription: Strings.appName)
            image?.isTemplate = true
            button.image = image
            button.toolTip = Strings.appName
        }
    }

    public func menuNeedsUpdate(_ menu: NSMenu) {
        PanelMenu.fill(menu, for: viewModel)
    }
}
