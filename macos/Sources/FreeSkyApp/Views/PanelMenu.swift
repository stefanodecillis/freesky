import AppKit
import FreeSkyKit
import SwiftUI

/// The options of the panel. A menu of AppKit's own, because SwiftUI's `Menu` leaves no say in
/// where it opens, see `MenuAnchor`.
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

    static func make(for viewModel: AppViewModel) -> NSMenu {
        let menu = NSMenu()
        menu.autoenablesItems = false
        @discardableResult
        func add(_ title: String, to other: NSMenu? = nil, _ run: @escaping @MainActor () -> Void) -> NSMenuItem {
            let action = Action(run)
            let item = NSMenuItem(title: title, action: #selector(Action.choose), keyEquivalent: "")
            item.target = action
            // The target alone would not be kept.
            item.representedObject = action
            (other ?? menu).addItem(item)
            return item
        }

        if viewModel.sessionState == .executing {
            add(Strings.Panel.pause) { viewModel.pauseTask() }
        } else if viewModel.sessionState == .humanControl {
            add(Strings.Panel.resume) { viewModel.resumeTask() }
        }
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
        add(Strings.Panel.openSettings) { viewModel.onShowSettings?() }
        add(Strings.Panel.openFirstRun) { viewModel.onShowFirstRun?() }
        menu.addItem(.separator())
        add(Strings.Panel.quit) { viewModel.onQuit?() }
        return menu
    }
}

/// Knows where the button is on the screen, so that the menu opens below it, with both right edges
/// in line. A menu that starts at the left edge of the button has to be pushed back at the edge of
/// the screen. With another screen beyond that edge, macOS then moves it out of sight.
@MainActor
final class MenuAnchor {
    weak var view: NSView?

    /// How far to the left of the button the menu has to begin to be clear of the edge of the screen.
    /// The window of a menu is wider than what one sees of it, and that window must not reach far
    /// beyond the edge either.
    static func shift(buttonRight: CGFloat, screenRight: CGFloat) -> CGFloat {
        max(0, buttonRight - (screenRight - 30))
    }

    static func origin(below button: NSRect, isFlipped: Bool, menuWidth: CGFloat) -> NSPoint {
        // The menu begins some points above the place it is given.
        let gap: CGFloat = 8
        return NSPoint(x: button.maxX - menuWidth, y: isFlipped ? button.maxY + gap : button.minY - gap)
    }

    func open(_ menu: NSMenu) {
        guard let view else { return }
        var origin = Self.origin(below: view.bounds, isFlipped: view.isFlipped, menuWidth: menu.size.width)
        if let window = view.window, let screen = window.screen {
            let button = window.convertToScreen(view.convert(view.bounds, to: nil))
            origin.x -= Self.shift(buttonRight: button.maxX, screenRight: screen.frame.maxX)
        }
        menu.popUp(positioning: nil, at: origin, in: view)
    }
}

struct MenuAnchorView: NSViewRepresentable {
    let anchor: MenuAnchor

    func makeNSView(context: Context) -> NSView {
        let view = NSView()
        anchor.view = view
        return view
    }

    func updateNSView(_ view: NSView, context: Context) {
        anchor.view = view
    }
}
