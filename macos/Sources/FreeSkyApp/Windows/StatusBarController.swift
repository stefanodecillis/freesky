import AppKit
import FreeSkyKit

/// Always-present menu bar item that displays an unmistakable capture indicator whenever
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
        menu.removeAllItems()

        let captureDescription: String
        switch (viewModel.capturingScreen, viewModel.capturingMicrophone) {
        case (true, true): captureDescription = Strings.MenuBar.capturingBoth
        case (true, false): captureDescription = Strings.MenuBar.capturingScreen
        case (false, true): captureDescription = Strings.MenuBar.capturingMic
        case (false, false): captureDescription = Strings.MenuBar.idleStatus
        }

        let statusLineItem = NSMenuItem(title: captureDescription, action: nil, keyEquivalent: "")
        statusLineItem.isEnabled = false
        menu.addItem(statusLineItem)

        if viewModel.isTaskRunning || viewModel.isCapturingAnything {
            let stopItem = NSMenuItem(
                title: Strings.MenuBar.stopSession,
                action: #selector(handleStop),
                keyEquivalent: ""
            )
            stopItem.target = self
            menu.addItem(stopItem)
        }

        menu.addItem(.separator())

        let toggleTitle = viewModel.isPanelVisible ? Strings.MenuBar.hidePanel : Strings.MenuBar.showPanel
        let toggleItem = NSMenuItem(title: toggleTitle, action: #selector(handleTogglePanel), keyEquivalent: "")
        toggleItem.target = self
        menu.addItem(toggleItem)

        let settingsItem = NSMenuItem(
            title: Strings.Panel.openSettings,
            action: #selector(handleOpenSettings),
            keyEquivalent: ","
        )
        settingsItem.target = self
        menu.addItem(settingsItem)

        let setupItem = NSMenuItem(
            title: Strings.Panel.openFirstRun,
            action: #selector(handleOpenFirstRun),
            keyEquivalent: ""
        )
        setupItem.target = self
        menu.addItem(setupItem)

        menu.addItem(.separator())

        let quitItem = NSMenuItem(title: Strings.Panel.quit, action: #selector(handleQuit), keyEquivalent: "q")
        quitItem.target = self
        menu.addItem(quitItem)
    }

    @objc private func handleTogglePanel() {
        viewModel.togglePanel()
    }

    @objc private func handleStop() {
        viewModel.stopTask()
    }

    @objc private func handleOpenSettings() {
        viewModel.onShowSettings?()
    }

    @objc private func handleOpenFirstRun() {
        viewModel.onShowFirstRun?()
    }

    @objc private func handleQuit() {
        viewModel.onQuit?()
    }
}
