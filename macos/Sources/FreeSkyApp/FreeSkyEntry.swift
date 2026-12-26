import AppKit
import FreeSkyKit

@main
@MainActor
struct FreeSkyEntry {
    static func main() {
        if let at = CommandLine.arguments.firstIndex(of: "--set-key") {
            Task { exit(await setKey(CommandLine.arguments.dropFirst(at + 1).first)) }
            dispatchMain()
        }
        let app = NSApplication.shared
        let delegate = AppDelegate()
        app.delegate = delegate
        app.run()
    }

    /// `FreeSky --set-key NAME` stores a key from standard input. The Keychain lets a program read what it
    /// has stored itself, while a key that a script puts there needs the owner's password first.
    private static func setKey(_ name: String?) async -> Int32 {
        let key = readLine(strippingNewline: true)?.trimmingCharacters(in: .whitespaces) ?? ""
        guard let name, !name.isEmpty, !key.isEmpty else {
            fputs("Usage: FreeSky --set-key PROVIDER, with the key on standard input\n", stderr)
            return 64
        }
        do {
            try await KeychainSecretStore().set(name: name, value: key)
            return 0
        } catch {
            fputs("The key could not be stored: \(error.localizedDescription)\n", stderr)
            return 1
        }
    }
}
