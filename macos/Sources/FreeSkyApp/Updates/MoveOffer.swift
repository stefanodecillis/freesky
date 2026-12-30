import AppKit
import FreeSkyKit

/// Offers once to go to the Applications folder, before anything else is there: updates need a place where FreeSky
/// can be replaced.
@MainActor
enum MoveOffer {
    /// Whether FreeSky is about to start again from there.
    static func make(_ memory: UpdateMemory) -> Bool {
        let files = FileManager.default
        let isWanted = UpdatePlace.isWorthMoving(
            Bundle.main.bundleURL, downloads: files.urls(for: .downloadsDirectory, in: .userDomainMask).first
        )
        guard isWanted, !memory.wasMoveOffered else { return false }
        memory.wasMoveOffered = true
        NSApp.activate(ignoringOtherApps: true)
        guard ask(Strings.Updates.moveTitle, Strings.Updates.moveDetail, [Strings.Updates.move, Strings.Updates.dontMove])
        else { return false }
        do {
            let new = try UpdatePlace.move(Bundle.main.bundleURL, to: folder())
            // `open` waits until this one is gone, or macOS would only bring this one to the front.
            let opener = Process()
            opener.executableURL = URL(fileURLWithPath: "/bin/sh")
            opener.arguments = [
                "-c", "while kill -0 \"$1\" 2>/dev/null; do sleep 0.1; done; exec open \"$2\"", "sh",
                "\(ProcessInfo.processInfo.processIdentifier)", new.path,
            ]
            try opener.run()
            return true
        } catch {
            Log.updates.error("Not moved: \(error.localizedDescription, privacy: .public)")
            _ = ask(Strings.Updates.moveFailed, Strings.Updates.moveByHand, [Strings.Connect.gotIt])
            return false
        }
    }

    /// The one for everybody, or the user's own if they may not write there.
    private static func folder() throws -> URL {
        let files = FileManager.default
        let everybodys = URL(fileURLWithPath: "/Applications", isDirectory: true)
        if files.isWritableFile(atPath: everybodys.path) { return everybodys }
        return try files.url(for: .applicationDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
    }

    private static func ask(_ title: String, _ detail: String, _ buttons: [String]) -> Bool {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = detail
        buttons.forEach { alert.addButton(withTitle: $0) }
        return alert.runModal() == .alertFirstButtonReturn
    }
}
