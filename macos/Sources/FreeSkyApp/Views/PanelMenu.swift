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
            add(Strings.MenuBar.stopSession) { viewModel.stopTask() }
        }
        if viewModel.sessionState == .executing {
            add(Strings.Panel.pause) { viewModel.pauseTask() }
        } else if viewModel.sessionState == .humanControl {
            add(Strings.Panel.resume) { viewModel.resumeTask() }
        }
        // Only while it is there: nobody has to know of a desktop that the agent does not have.
        if viewModel.ownDesktopIsOpen {
            add(Strings.Lab.show) { viewModel.onShowOwnDesktop?() }
            add(Strings.Lab.close) { viewModel.closeOwnDesktop() }
        }
        menu.addItem(.separator())
        add(viewModel.isPanelVisible ? Strings.MenuBar.hidePanel : Strings.MenuBar.showPanel) { viewModel.togglePanel() }
        if viewModel.lastAnswer != nil {
            add(Strings.Panel.showLastAnswer) { viewModel.showLastAnswer() }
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
        menu.addItem(.separator())
        add(Strings.Panel.quit, key: "q") { viewModel.onQuit?() }
    }
}
