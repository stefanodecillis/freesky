import Foundation

/// Starts an application once this one is gone. Until then macOS would only bring this one to the front.
enum Reopening {
    static func begin(
        _ app: URL, after pid: Int32 = ProcessInfo.processInfo.processIdentifier, with opener: String = "/usr/bin/open"
    ) throws {
        let waiting = Process()
        waiting.executableURL = URL(fileURLWithPath: "/bin/sh")
        waiting.arguments = [
            "-c", "while kill -0 \"$1\" 2>/dev/null; do sleep 0.1; done; exec \"$2\" \"$3\"", "sh",
            "\(pid)", opener, app.path,
        ]
        try waiting.run()
    }
}
