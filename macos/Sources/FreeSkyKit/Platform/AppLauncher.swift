import AppKit
import Foundation

public struct AppCandidate: Equatable, Hashable, Sendable {
    public let bundleID: String
    public let localizedName: String
    public let displayName: String

    public init(bundleID: String, localizedName: String, displayName: String = "") {
        self.bundleID = bundleID
        self.localizedName = localizedName
        self.displayName = displayName.isEmpty ? localizedName : displayName
    }
}

/// Pure resolution logic matching by bundle ID, localized name, or app bundle name.
public enum AppMatchResolver {
    public static func bestMatch(query: String, candidates: [AppCandidate]) -> AppCandidate? {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        let normalized = stripAppSuffix(trimmed).lowercased()

        // 1. Exact bundle identifier match.
        if let exactID = candidates.first(where: { $0.bundleID.lowercased() == normalized }) {
            return exactID
        }
        // 2. Exact localized name or bundle display name match.
        if let exactName = candidates.first(where: {
            stripAppSuffix($0.localizedName).lowercased() == normalized
                || stripAppSuffix($0.displayName).lowercased() == normalized
        }) {
            return exactName
        }
        // 3. Unambiguous prefix match.
        let prefixes = candidates.filter {
            stripAppSuffix($0.localizedName).lowercased().hasPrefix(normalized)
                || stripAppSuffix($0.displayName).lowercased().hasPrefix(normalized)
        }
        if prefixes.count == 1 {
            return prefixes[0]
        }
        return nil
    }

    /// The names most like `query`, the best first. Speech recognition turns Helium into Iridium.
    public static func similarNames(to query: String, candidates: [AppCandidate]) -> [String] {
        let wanted = stripAppSuffix(query.trimmingCharacters(in: .whitespacesAndNewlines)).lowercased()
        let names = Set(candidates.map { stripAppSuffix($0.localizedName) }.filter { !$0.isEmpty })
        let ranked = names.map { name in
            let longest = max(1, max(name.count, wanted.count))
            return (unlike: Double(distance(name.lowercased(), wanted)) / Double(longest), name: name)
        }
        return ranked.sorted { ($0.unlike, $0.name) < ($1.unlike, $1.name) }.prefix(5).map(\.name)
    }

    /// How many letters have to be changed, added or left out to turn one into the other.
    static func distance(_ a: String, _ b: String) -> Int {
        let b = Array(b)
        var row = Array(0...b.count)
        for (i, x) in a.enumerated() {
            var corner = row[0]
            row[0] = i + 1
            for (j, y) in b.enumerated() {
                let changed = corner + (x == y ? 0 : 1)
                corner = row[j + 1]
                row[j + 1] = min(changed, corner + 1, row[j] + 1)
            }
        }
        return row[b.count]
    }

    private static func stripAppSuffix(_ text: String) -> String {
        if text.lowercased().hasSuffix(".app") {
            return String(text.dropLast(4))
        }
        return text
    }
}

public protocol AppLaunching: Sendable {
    func openApp(named name: String) async throws
    /// What the user has chosen to open web pages with, by a name that `openApp` knows.
    func defaultBrowser() -> String?
}

/// Focuses an already-running app or launches it through NSWorkspace by name, localised name, or bundle ID.
public final class SystemAppLauncher: AppLaunching, Sendable {
    private let targets: AgentTargetStore

    /// The opened application becomes the one the agent works in.
    public init(targets: AgentTargetStore) {
        self.targets = targets
    }

    public func openApp(named name: String) async throws {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            throw PlatformError.failed(message: "Application name was empty.")
        }

        let runningURL = await MainActor.run { () -> URL? in
            let running = NSWorkspace.shared.runningApplications.filter { $0.activationPolicy != .prohibited }
            let candidates = running.map { app in
                AppCandidate(
                    bundleID: app.bundleIdentifier ?? "",
                    localizedName: app.localizedName ?? "",
                    displayName: app.bundleURL?.deletingPathExtension().lastPathComponent ?? ""
                )
            }
            guard let matched = AppMatchResolver.bestMatch(query: trimmed, candidates: candidates),
                  let target = running.first(where: {
                      ($0.bundleIdentifier ?? "") == matched.bundleID
                          && ($0.localizedName ?? "") == matched.localizedName
                  }) else {
                return nil
            }
            target.unhide()
            return target.bundleURL
        }

        // Also for an application that runs: macOS does not let one application bring another
        // forward by itself, but it does follow a request to open it.
        guard let appURL = runningURL ?? resolveInstalledAppURL(named: trimmed) else {
            let similar = AppMatchResolver.similarNames(to: trimmed, candidates: installedApps().map(\.0))
            throw PlatformError.failed(
                message: "There is no application named \"\(trimmed)\". Similar names: \(similar.joined(separator: ", "))."
            )
        }

        let config = NSWorkspace.OpenConfiguration()
        config.activates = true
        do {
            let app = try await NSWorkspace.shared.openApplication(at: appURL, configuration: config)
            targets.set(AgentTarget(pid: app.processIdentifier))
        } catch {
            throw PlatformError.failed(
                message: "Could not open \"\(trimmed)\": \(error.localizedDescription)"
            )
        }
    }

    /// Which application a name means, and whether it runs. Changes nothing.
    public func find(named name: String) async throws -> FoundApp {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            throw PlatformError.failed(message: "Application name was empty.")
        }
        let running = await MainActor.run { () -> FoundApp? in
            let apps = NSWorkspace.shared.runningApplications.filter { $0.activationPolicy != .prohibited }
            let candidates = apps.map { app in
                AppCandidate(
                    bundleID: app.bundleIdentifier ?? "",
                    localizedName: app.localizedName ?? "",
                    displayName: app.bundleURL?.deletingPathExtension().lastPathComponent ?? ""
                )
            }
            guard let matched = AppMatchResolver.bestMatch(query: trimmed, candidates: candidates),
                  let app = apps.first(where: {
                      ($0.bundleIdentifier ?? "") == matched.bundleID && ($0.localizedName ?? "") == matched.localizedName
                  }),
                  let url = app.bundleURL else {
                return nil
            }
            return FoundApp(
                name: matched.localizedName, bundleID: matched.bundleID, url: url, pid: app.processIdentifier
            )
        }
        if let running { return running }
        let installed = installedApps()
        let direct = NSWorkspace.shared.urlForApplication(withBundleIdentifier: trimmed)
        let match = AppMatchResolver.bestMatch(query: trimmed, candidates: installed.map(\.0))
        guard let url = direct ?? installed.first(where: { $0.0 == match })?.1 else {
            let similar = AppMatchResolver.similarNames(to: trimmed, candidates: installed.map(\.0))
            throw PlatformError.failed(
                message: "There is no application named \"\(trimmed)\". Similar names: \(similar.joined(separator: ", "))."
            )
        }
        let bundleID = Bundle(url: url)?.bundleIdentifier ?? ""
        // It may run under a name the search above did not match.
        let pid = await MainActor.run {
            bundleID.isEmpty ? nil : NSRunningApplication.runningApplications(withBundleIdentifier: bundleID).first?.processIdentifier
        }
        return FoundApp(name: match?.localizedName ?? trimmed, bundleID: bundleID, url: url, pid: pid)
    }

    public func defaultBrowser() -> String? {
        browserURL()?.deletingPathExtension().lastPathComponent
    }

    private func browserURL() -> URL? {
        URL(string: "https://example.com").flatMap { NSWorkspace.shared.urlForApplication(toOpen: $0) }
    }

    private func resolveInstalledAppURL(named query: String) -> URL? {
        if let direct = NSWorkspace.shared.urlForApplication(withBundleIdentifier: query) {
            return direct
        }
        // It may lie in a folder where nobody would look for it, and the agent has its name from us.
        if let browser = browserURL(), defaultBrowser()?.lowercased() == query.lowercased() {
            return browser
        }
        let installed = installedApps()
        guard let match = AppMatchResolver.bestMatch(query: query, candidates: installed.map(\.0)) else {
            return nil
        }
        return installed.first(where: { $0.0 == match })?.1
    }

    private func installedApps() -> [(AppCandidate, URL)] {
        let fileManager = FileManager.default
        let searchRoots = [
            URL(fileURLWithPath: "/Applications", isDirectory: true),
            URL(fileURLWithPath: "/System/Applications", isDirectory: true),
            URL(fileURLWithPath: "/System/Applications/Utilities", isDirectory: true),
            // Safari lives on a volume of its own, and is only shown among the others.
            URL(fileURLWithPath: "/System/Volumes/Preboot/Cryptexes/App/System/Applications", isDirectory: true),
            fileManager.homeDirectoryForCurrentUser.appendingPathComponent("Applications", isDirectory: true),
        ]

        var urlByCandidate: [(AppCandidate, URL)] = []
        for root in searchRoots {
            guard let entries = try? fileManager.contentsOfDirectory(
                at: root,
                includingPropertiesForKeys: [.localizedNameKey],
                options: [.skipsHiddenFiles]
            ) else {
                continue
            }
            for url in entries where url.pathExtension.lowercased() == "app" {
                let bundle = Bundle(url: url)
                let bundleID = bundle?.bundleIdentifier ?? ""
                let localized = (try? url.resourceValues(forKeys: [.localizedNameKey]).localizedName)
                    ?? (bundle?.localizedInfoDictionary?["CFBundleDisplayName"] as? String)
                    ?? (bundle?.localizedInfoDictionary?["CFBundleName"] as? String)
                    ?? url.deletingPathExtension().lastPathComponent
                let display = url.deletingPathExtension().lastPathComponent
                let candidate = AppCandidate(bundleID: bundleID, localizedName: localized, displayName: display)
                urlByCandidate.append((candidate, url))
            }
        }
        return urlByCandidate
    }
}
