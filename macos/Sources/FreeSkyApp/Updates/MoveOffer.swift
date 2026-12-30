import AppKit
import FreeSkyKit

/// Offers to go to the Applications folder, before anything else is there: updates need a place where FreeSky can be
/// replaced. Until the user has said no or it is there.
@MainActor
struct MoveOffer {
    var isWanted: @MainActor () -> Bool
    var isOtherRunning: @MainActor () -> Bool
    /// Whether none of them is left.
    var quitOthers: @MainActor () -> Bool
    var ask: @MainActor (_ detail: String) -> Bool
    var move: @MainActor () throws -> Void
    var tell: @MainActor (_ detail: String) -> Void

    /// Whether FreeSky is about to start again from there.
    func make(_ memory: UpdateMemory) -> Bool {
        guard isWanted(), !memory.wasMoveOffered else { return false }
        guard ask(isOtherRunning() ? Strings.Updates.moveDetailRunning : Strings.Updates.moveDetail) else {
            memory.wasMoveOffered = true
            return false
        }
        return go(memory)
    }

    /// The user has asked for it in the settings, perhaps long after they did not want it.
    func makeOnRequest(_ memory: UpdateMemory) -> Bool {
        guard !isOtherRunning() || ask(Strings.Updates.moveDetailRunning) else { return false }
        return go(memory)
    }

    private func go(_ memory: UpdateMemory) -> Bool {
        // The one in the Applications folder would go on from the Trash, and be the one that comes when somebody opens
        // FreeSky.
        guard quitOthers() else {
            tell(Strings.Updates.moveQuitFirst)
            return false
        }
        do {
            try move()
        } catch {
            Log.updates.error("Not moved: \(error.localizedDescription, privacy: .public)")
            tell(Strings.Updates.moveByHand)
            return false
        }
        memory.wasMoveOffered = true
        return true
    }
}

extension MoveOffer {
    /// To the user of this Mac.
    static let real = MoveOffer(
        isWanted: {
            let downloads = FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask).first
            return UpdatePlace.isWorthMoving(Bundle.main.bundleURL, downloads: downloads)
        },
        isOtherRunning: { !OtherCopies.running(at: place).isEmpty },
        quitOthers: { OtherCopies.quit(at: place) },
        ask: { detail in
            NSApp.activate(ignoringOtherApps: true)
            return Question.make(
                Strings.Updates.moveTitle, detail, yes: Strings.Updates.move, no: Strings.Updates.dontMove
            ).runModal() == .alertFirstButtonReturn
        },
        move: {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let new = try UpdatePlace.move(Bundle.main.bundleURL, to: folder)
            // `open` waits until this one is gone, or macOS would only bring this one to the front.
            let opener = Process()
            opener.executableURL = URL(fileURLWithPath: "/bin/sh")
            opener.arguments = [
                "-c", "while kill -0 \"$1\" 2>/dev/null; do sleep 0.1; done; exec open \"$2\"", "sh",
                "\(ProcessInfo.processInfo.processIdentifier)", new.path,
            ]
            try opener.run()
        },
        tell: { Question.make(Strings.Updates.moveFailed, $0, yes: Strings.Connect.gotIt).runModal() }
    )

    /// The one for everybody, or the user's own if they may not write there.
    private static var folder: URL {
        let everybodys = URL(fileURLWithPath: "/Applications", isDirectory: true)
        if FileManager.default.isWritableFile(atPath: everybodys.path) { return everybodys }
        return FileManager.default.homeDirectoryForCurrentUser.appending(path: "Applications", directoryHint: .isDirectory)
    }

    private static var place: URL { folder.appending(path: UpdatePlace.name, directoryHint: .isDirectory) }
}

/// Every other FreeSky that runs for this user, from wherever.
@MainActor
enum OtherCopies {
    /// `place`: whoever runs from there counts, too, whatever its identifier. FreeSky's was another one once.
    static func running(at place: URL? = nil) -> [NSRunningApplication] {
        NSWorkspace.shared.runningApplications.filter { other in
            guard other != .current else { return false }
            if let id = other.bundleIdentifier, id == Bundle.main.bundleIdentifier { return true }
            return place != nil && other.bundleURL?.standardizedFileURL.path == place?.standardizedFileURL.path
        }
    }

    /// False if one does not want to.
    static func quit(at place: URL? = nil) -> Bool {
        running(at: place).forEach { $0.terminate() }
        let end = Date(timeIntervalSinceNow: 10)
        // Only while the run loop goes on, macOS tells who has gone.
        while !running(at: place).isEmpty, Date() < end { RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.1)) }
        return running(at: place).isEmpty
    }
}
