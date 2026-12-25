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

    private static func stripAppSuffix(_ text: String) -> String {
        if text.lowercased().hasSuffix(".app") {
            return String(text.dropLast(4))
        }
        return text
    }
}

public protocol AppLaunching: Sendable {
    func openApp(named name: String) async throws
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
            throw PlatformError.failed(
                message: "Could not find an application named \"\(trimmed)\". Check the name and try again."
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

    private func resolveInstalledAppURL(named query: String) -> URL? {
        if let direct = NSWorkspace.shared.urlForApplication(withBundleIdentifier: query) {
            return direct
        }

        let fileManager = FileManager.default
        let searchRoots = [
            URL(fileURLWithPath: "/Applications", isDirectory: true),
            URL(fileURLWithPath: "/System/Applications", isDirectory: true),
            URL(fileURLWithPath: "/System/Applications/Utilities", isDirectory: true),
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

        guard let match = AppMatchResolver.bestMatch(query: query, candidates: urlByCandidate.map(\.0)) else {
            return nil
        }
        return urlByCandidate.first(where: { $0.0 == match })?.1
    }
}
