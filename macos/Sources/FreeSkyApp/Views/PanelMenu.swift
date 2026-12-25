import AppKit
import FreeSkyKit
import SwiftUI

/// The options of the panel. A menu of AppKit's own: SwiftUI builds its `Menu` anew whenever the
/// view around it changes, and that closes it under the user's pointer.
@MainActor
enum PanelMenu {
    private final class Action: NSObject {
        private let run: @MainActor () -> Void

        init(_ run: @escaping @MainActor () -> Void) {
            self.run = run
        }

        @MainActor @objc func perform() {
            run()
        }
    }

    static func make(for viewModel: AppViewModel) -> NSMenu {
        let menu = NSMenu()
        menu.autoenablesItems = false
        func add(_ title: String, _ run: @escaping @MainActor () -> Void) {
            let action = Action(run)
            let item = NSMenuItem(title: title, action: #selector(Action.perform), keyEquivalent: "")
            item.target = action
            // The target alone would not be kept.
            item.representedObject = action
            menu.addItem(item)
        }

        if viewModel.sessionState == .executing {
            add(Strings.Panel.pause) { viewModel.pauseTask() }
        } else if viewModel.sessionState == .humanControl {
            add(Strings.Panel.resume) { viewModel.resumeTask() }
        }
        if viewModel.panelCorner == .topRight {
            add(Strings.Panel.moveToTopLeft) { viewModel.setCorner(.topLeft) }
        } else {
            add(Strings.Panel.moveToTopRight) { viewModel.setCorner(.topRight) }
        }
        menu.addItem(.separator())
        add(Strings.Panel.openSettings) { viewModel.onShowSettings?() }
        add(Strings.Panel.openFirstRun) { viewModel.onShowFirstRun?() }
        menu.addItem(.separator())
        add(Strings.Panel.quit) { viewModel.onQuit?() }
        return menu
    }
}

/// Knows where the button is on the screen, so that the menu opens below it.
@MainActor
final class MenuAnchor {
    weak var view: NSView?

    func open(_ menu: NSMenu) {
        guard let view else { return }
        let below = NSPoint(x: 0, y: view.isFlipped ? view.bounds.maxY + 4 : view.bounds.minY - 4)
        menu.popUp(positioning: nil, at: below, in: view)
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

/// A view of its own, because the level changes many times a second and nothing else should be
/// drawn again for it.
struct MicrophoneLevelBars: View {
    let viewModel: AppViewModel

    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let level = viewModel.microphoneLevel
        let clamped = CGFloat(max(0.08, min(1.0, level)))
        HStack(spacing: 2) {
            ForEach(0..<3, id: \.self) { index in
                let scale: CGFloat = index == 1 ? 1.0 : 0.65
                Capsule()
                    .fill(Color.accentColor)
                    .frame(width: 2.5, height: max(4, 13 * clamped * scale))
                    .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: level)
            }
        }
        .frame(height: 14)
    }
}
