import AppKit
import FreeSkyKit

/// The icon in the menu bar, with all options. It is always the same: that something is recorded, the
/// bar says, and macOS itself.
@MainActor
public final class StatusBarController: NSObject, NSMenuDelegate {
    private let viewModel: AppViewModel
    private let statusItem: NSStatusItem

    public init(viewModel: AppViewModel) {
        self.viewModel = viewModel
        self.statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        super.init()
        let menu = NSMenu()
        menu.delegate = self
        statusItem.menu = menu
        statusItem.button?.image = Icon.mark.image(size: 19)
        statusItem.button?.toolTip = Strings.appName
        statusItem.button?.setAccessibilityLabel(Strings.appName)
    }

    public func menuNeedsUpdate(_ menu: NSMenu) {
        PanelMenu.fill(menu, for: viewModel)
    }
}
