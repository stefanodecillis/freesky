import AppKit

/// A short question in the look of macOS, for what is seldom asked.
@MainActor
enum Question {
    static func make(_ title: String, _ detail: String = "", yes: String, no: String? = nil) -> NSAlert {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = detail
        alert.addButton(withTitle: yes)
        // By itself, Escape is only for a button called "Cancel".
        if let no { alert.addButton(withTitle: no).keyEquivalent = "\u{1B}" }
        return alert
    }

    /// While a task goes on, which has to know where the question is.
    static func ask(_ alert: NSAlert, tracker: OwnWindowTracker, onYes: @escaping @MainActor () -> Void) {
        // One is enough, if somebody chooses it again.
        guard NSApp.modalWindow == nil else { return NSApp.activate(ignoringOtherApps: true) }
        // Not from here: inside of a block of the main queue, that queue would stand still until the answer.
        RunLoop.main.perform {
            MainActor.assumeIsolated {
                let before = NSWorkspace.shared.frontmostApplication
                tracker.register(alert.window)
                defer { tracker.unregister(alert.window) }
                NSApp.activate(ignoringOtherApps: true)
                // It is on the screen by then.
                Task { tracker.publishCurrentFrames() }
                if alert.runModal() == .alertFirstButtonReturn {
                    onYes()
                } else {
                    before?.activate()
                }
            }
        }
    }
}
