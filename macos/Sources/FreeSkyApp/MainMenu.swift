import AppKit

/// Nobody sees it, because an accessory application has no menu bar. But macOS sends ⌘Z, ⌘X, ⌘C, ⌘V and
/// ⌘A to a text field only as the keys of such entries.
@MainActor
enum MainMenu {
    static func make() -> NSMenu {
        let edit = NSMenu(title: Strings.Edit.title)
        // Without a target, so that it goes to whatever has the keyboard.
        edit.addItem(withTitle: Strings.Edit.undo, action: Selector(("undo:")), keyEquivalent: "z")
        edit.addItem(withTitle: Strings.Edit.redo, action: Selector(("redo:")), keyEquivalent: "z")
            .keyEquivalentModifierMask = [.command, .shift]
        edit.addItem(withTitle: Strings.Edit.cut, action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: Strings.Edit.copy, action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: Strings.Edit.paste, action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: Strings.Edit.selectAll, action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")

        let menu = NSMenu()
        // The first one is always taken for the menu of the application.
        for submenu in [NSMenu(title: Strings.appName), edit] {
            menu.addItem(withTitle: submenu.title, action: nil, keyEquivalent: "").submenu = submenu
        }
        return menu
    }
}
