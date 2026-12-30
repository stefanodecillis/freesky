import AppKit
import FreeSkyKit

/// All options, in the menu of the icon in the menu bar.
@MainActor
enum PanelMenu {
    private final class Action: NSObject {
        private let run: @MainActor () -> Void

        init(_ run: @escaping @MainActor () -> Void) {
            self.run = run
        }

        @MainActor @objc func choose() {
            run()
        }
    }

    static func fill(_ menu: NSMenu, for viewModel: AppViewModel) {
        menu.removeAllItems()
        menu.autoenablesItems = false
        @discardableResult
        func add(
            _ title: String, key: String = "", to other: NSMenu? = nil, _ run: @escaping @MainActor () -> Void
        ) -> NSMenuItem {
            let action = Action(run)
            let item = NSMenuItem(title: title, action: #selector(Action.choose), keyEquivalent: key)
            item.target = action
            // The target alone would not be kept.
            item.representedObject = action
            (other ?? menu).addItem(item)
            return item
        }

        // First, because the dot on the icon is about it.
        if viewModel.updater.readyVersion != nil {
            add(Strings.Updates.restart) { viewModel.restartToUpdate() }
            menu.addItem(.separator())
        }
        let recorded = switch (viewModel.capturingScreen, viewModel.capturingMicrophone) {
        case (true, true): Strings.MenuBar.capturingBoth
        case (true, false): Strings.MenuBar.capturingScreen
        case (false, true): Strings.MenuBar.capturingMic
        case (false, false): Strings.MenuBar.idleStatus
        }
        let status = NSMenuItem(title: recorded, action: nil, keyEquivalent: "")
        status.isEnabled = false
        menu.addItem(status)
        if viewModel.isTaskRunning || viewModel.isCapturingAnything {
            add(Strings.MenuBar.stopSession) { viewModel.stopTask() }.show(viewModel.config.general.stopShortcut)
        }
        if viewModel.sessionState == .executing {
            add(Strings.Panel.pause) { viewModel.pauseTask() }
        } else if viewModel.sessionState == .humanControl {
            add(Strings.Panel.resume) { viewModel.resumeTask() }
        }
        menu.addItem(.separator())
        let general = viewModel.config.general
        add(viewModel.isPanelVisible ? Strings.MenuBar.hidePanel : Strings.MenuBar.showPanel) {
            viewModel.isPanelVisible ? viewModel.minimisePanel() : viewModel.showPanel()
        }
        .show(general.shortcut)
        if viewModel.isPanelVisible {
            add(viewModel.capturingMicrophone ? Strings.Panel.mute : Strings.Panel.unmute) { viewModel.toggleMicrophone() }
                .show(general.muteShortcut)
        }
        if viewModel.canShowLastAnswer {
            add(Strings.Panel.showLastAnswer) { viewModel.showLastAnswer() }
        }
        if viewModel.lastAnswer != nil {
            add(Strings.Panel.copyLastAnswer) { viewModel.copyLastAnswer() }
        }
        if let lastTask = viewModel.lastTask {
            let details = NSMenu()
            details.autoenablesItems = false
            for (number, line) in lastTask.enumerated() {
                if number == 1 { details.addItem(.separator()) }
                details.addItem(withTitle: line, action: nil, keyEquivalent: "").isEnabled = false
            }
            menu.addItem(withTitle: Strings.MenuBar.lastTask, action: nil, keyEquivalent: "").submenu = details
        }
        let places = NSMenu()
        for (title, corner) in [
            (Strings.Panel.left, TopCorner.topLeft), (Strings.Panel.centre, .topCentre), (Strings.Panel.right, .topRight),
        ] {
            let item = add(title, to: places) { viewModel.setCorner(corner) }
            item.state = viewModel.panelCorner == corner ? .on : .off
        }
        let position = NSMenuItem(title: Strings.Panel.position, action: nil, keyEquivalent: "")
        position.submenu = places
        menu.addItem(position)
        menu.addItem(.separator())
        add(Strings.Panel.openSettings, key: ",") { viewModel.onShowSettings?() }
        add(Strings.Panel.openFirstRun) { viewModel.onShowFirstRun?() }
        switch viewModel.updater.state {
        // There is nothing it could do, or it is at the top.
        case .ownBuild, .ready: break
        case .found(let version):
            add(Strings.Updates.found(version)) { viewModel.showUpdates() }
        default:
            add(Strings.Updates.check) {
                viewModel.showUpdates()
                viewModel.updater.check()
            }
        }
        menu.addItem(.separator())
        add(Strings.Panel.quit, key: "q") { viewModel.onQuit?() }
    }
}

private extension NSMenuItem {
    /// Says which keys do the same everywhere.
    func show(_ shortcut: String) {
        guard let spec = ShortcutSpec.parse(shortcut) else { return }
        let named: [String: String] = [
            "space": " ", "escape": "\u{1B}", "enter": "\r", "tab": "\t", "backspace": "\u{8}", "delete": "\u{7F}",
            "up": "\u{F700}", "down": "\u{F701}", "left": "\u{F702}", "right": "\u{F703}",
        ]
        guard let key = named[spec.key] ?? (spec.key.count == 1 ? spec.key : nil) else { return }
        keyEquivalent = key
        keyEquivalentModifierMask = [
            spec.modifiers.contains(.command) ? .command : [], spec.modifiers.contains(.control) ? .control : [],
            spec.modifiers.contains(.option) ? .option : [], spec.modifiers.contains(.shift) ? .shift : [],
        ]
    }
}
