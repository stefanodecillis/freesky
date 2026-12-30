#if FREESKY_TESTING
import Foundation

/// Only in builds made with FREESKY_TESTING=1, for live tests on a real desktop: takes commands
/// from a pipe, one JSON object per line, and writes every event to a file. Both sit in the
/// settings folder and belong to the user alone.
public enum TestHooks {
    private static let lock = NSLock()
    nonisolated(unsafe) private static var events: FileHandle?

    public static func start(directory: String, send: @escaping @Sendable (Command) -> Void) {
        let pipe = directory + "/test-pipe"
        let log = directory + "/test-events.jsonl"
        unlink(pipe)
        guard mkfifo(pipe, 0o600) == 0,
              FileManager.default.createFile(atPath: log, contents: nil, attributes: [.posixPermissions: 0o600])
        else { return Log.session.error("The test pipe could not be made") }
        lock.withLock { events = FileHandle(forWritingAtPath: log) }
        let reader = Thread {
            // Opened for writing as well, so that it never ends when a writer goes away.
            guard let input = fdopen(open(pipe, O_RDWR), "r") else { return }
            while let line = readLine(from: input) {
                if let command = try? FreeSkyJSON.decode(Command.self, from: line) {
                    send(command)
                } else {
                    Log.session.error("A test command could not be read")
                }
            }
        }
        reader.name = "dev.freesky.test-pipe"
        reader.start()
    }

    static func saw(_ json: String) {
        let now = Int(ProcessInfo.processInfo.systemUptime * 1000)
        lock.withLock { events?.write(Data("{\"ms\":\(now),\"event\":\(json)}\n".utf8)) }
    }

    private static func readLine(from file: UnsafeMutablePointer<FILE>) -> String? {
        var line: UnsafeMutablePointer<CChar>?
        var capacity = 0
        defer { free(line) }
        guard getline(&line, &capacity, file) > 0, let line else { return nil }
        return String(cString: line)
    }
}
#endif

#if FREESKY_TEST_UPDATES
/// Only in builds made with FREESKY_TEST_UPDATES=1, for a real update on a real Mac. They look for updates without
/// a certificate from Apple, and `build-app.sh` writes into them where. They have settings and secrets of their own.
public enum UpdateTrial {
    public static let feed = Bundle.main.infoDictionary?["FreeSkyTrialFeed"] as? String
    public static let folder = Bundle.main.infoDictionary?["FreeSkyTrialFolder"] as? String
}
#endif
