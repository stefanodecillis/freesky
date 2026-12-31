import AppKit
import FreeSkyKit
import Observation

/// The icon in the menu bar, with all options. Only a new version that is ready changes it, by a dot: that something
/// is recorded, the bar says, and macOS itself.
@MainActor
public final class StatusBarController: NSObject, NSMenuDelegate {
    private let viewModel: AppViewModel
    private let button: NSButton?
    private let menu = NSMenu()
    private var statusItem: NSStatusItem?

    public convenience init(viewModel: AppViewModel) {
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        self.init(viewModel: viewModel, button: item.button)
        item.menu = menu
        statusItem = item
    }

    /// Tests have a button of their own. The real one would be in the menu bar of whoever runs them.
    init(viewModel: AppViewModel, button: NSButton?) {
        self.viewModel = viewModel
        self.button = button
        super.init()
        menu.delegate = self
        follow()
    }

    /// Before the end of the application, which takes it away otherwise.
    func remove() {
        if let statusItem { NSStatusBar.system.removeStatusItem(statusItem) }
        statusItem = nil
    }

    public func menuNeedsUpdate(_ menu: NSMenu) {
        PanelMenu.fill(menu, for: viewModel)
    }

    public func menuWillOpen(_ menu: NSMenu) { viewModel.isMenuOpen = true }
    public func menuDidClose(_ menu: NSMenu) { viewModel.isMenuOpen = false }

    private func follow() {
        let ready = withObservationTracking { viewModel.updater.readyVersion } onChange: { [weak self] in
            Task { @MainActor in self?.follow() }
        }
        let words = ready.map(Strings.Updates.iconReady) ?? Strings.appName
        button?.image = Self.icon(hasDot: ready != nil)
        button?.toolTip = words
        button?.setAccessibilityLabel(words)
    }

    /// Between the dot and the rest, as both have the same colour.
    nonisolated static let gap: CGFloat = 1.5

    /// As far down and to the right as the mark goes, which leaves a margin.
    nonisolated static func dot(in icon: NSRect) -> NSRect {
        let size = icon.width * 0.33, margin = icon.width * 0.11
        return NSRect(x: icon.maxX - margin - size, y: icon.minY + margin, width: size, height: size)
    }

    static func icon(hasDot: Bool) -> NSImage {
        let mark = Icon.mark.image(size: 19)
        guard hasDot else { return mark }
        // AppKit draws it wherever it needs it, not always on the main thread.
        let image = NSImage(size: mark.size, flipped: false) { @Sendable whole in
            guard let context = NSGraphicsContext.current?.cgContext else { return false }
            // On a layer, so that the gap is cut out of the mark and not of what lies behind it.
            context.beginTransparencyLayer(auxiliaryInfo: nil)
            mark.draw(in: whole)
            let dot = dot(in: whole)
            context.setBlendMode(.clear)
            context.fillEllipse(in: dot.insetBy(dx: -gap, dy: -gap))
            context.setBlendMode(.normal)
            context.setFillColor(.white)
            context.fillEllipse(in: dot)
            context.endTransparencyLayer()
            return true
        }
        image.isTemplate = true
        return image
    }
}
