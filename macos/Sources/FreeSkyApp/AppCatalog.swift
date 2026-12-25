import AppKit
import Foundation

public struct AppCatalogEntry: Identifiable, Equatable, Hashable, Sendable {
    public var id: String { bundleID }
    public let bundleID: String
    public let displayName: String
    public let appURL: URL?
    public let isRunning: Bool
    public let fallbackSymbol: String

    public init(
        bundleID: String,
        displayName: String,
        appURL: URL? = nil,
        isRunning: Bool = false,
        fallbackSymbol: String = "app"
    ) {
        self.bundleID = bundleID
        self.displayName = displayName
        self.appURL = appURL
        self.isRunning = isRunning
        self.fallbackSymbol = fallbackSymbol
    }
}

/// Resolves human-readable application names, icons, and lists of running/installed macOS apps
/// so users never have to know raw bundle identifiers.
public enum AppCatalog {
    private static let knownApps: [String: (name: String, symbol: String)] = [
        "com.1password.1password": ("1Password", "key.fill"),
        "com.apple.Passwords": ("Passwords", "key.fill"),
        "com.bitwarden.desktop": ("Bitwarden", "lock.shield.fill"),
        "org.keepassxc.keepassxc": ("KeePassXC", "key.horizontal.fill"),
        "com.apple.Safari": ("Safari", "safari"),
        "com.apple.mail": ("Mail", "envelope"),
        "com.apple.MobileSMS": ("Messages", "message"),
        "com.apple.Notes": ("Notes", "note.text"),
        "com.apple.Terminal": ("Terminal", "terminal"),
        "com.apple.finder": ("Finder", "folder"),
        "com.apple.systempreferences": ("System Settings", "gearshape"),
        "com.apple.keychainaccess": ("Keychain Access", "key.fill"),
    ]

    public static func entry(for bundleID: String, resolveSystemMetadata: Bool = true) -> AppCatalogEntry {
        if resolveSystemMetadata {
            if let running = NSWorkspace.shared.runningApplications.first(where: { $0.bundleIdentifier == bundleID }) {
                let name = running.localizedName ?? fallbackName(for: bundleID)
                return AppCatalogEntry(
                    bundleID: bundleID,
                    displayName: name,
                    appURL: running.bundleURL,
                    isRunning: true,
                    fallbackSymbol: fallbackSymbol(for: bundleID)
                )
            }
            if let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: bundleID) {
                let name = localizedName(at: url) ?? fallbackName(for: bundleID)
                return AppCatalogEntry(
                    bundleID: bundleID,
                    displayName: name,
                    appURL: url,
                    isRunning: false,
                    fallbackSymbol: fallbackSymbol(for: bundleID)
                )
            }
        }
        return AppCatalogEntry(
            bundleID: bundleID,
            displayName: fallbackName(for: bundleID),
            appURL: nil,
            isRunning: false,
            fallbackSymbol: fallbackSymbol(for: bundleID)
        )
    }

    @MainActor
    public static func discoverApplications(excluding alreadyExcluded: Set<String> = []) -> [AppCatalogEntry] {
        var byID: [String: AppCatalogEntry] = [:]

        for app in NSWorkspace.shared.runningApplications where app.activationPolicy == .regular {
            guard let id = app.bundleIdentifier, !id.isEmpty else { continue }
            let name = app.localizedName ?? fallbackName(for: id)
            byID[id] = AppCatalogEntry(
                bundleID: id,
                displayName: name,
                appURL: app.bundleURL,
                isRunning: true,
                fallbackSymbol: fallbackSymbol(for: id)
            )
        }

        let fm = FileManager.default
        let roots = [
            URL(fileURLWithPath: "/Applications", isDirectory: true),
            URL(fileURLWithPath: "/System/Applications", isDirectory: true),
            URL(fileURLWithPath: "/System/Applications/Utilities", isDirectory: true),
            fm.homeDirectoryForCurrentUser.appendingPathComponent("Applications", isDirectory: true),
        ]

        for root in roots {
            guard let urls = try? fm.contentsOfDirectory(
                at: root,
                includingPropertiesForKeys: [.localizedNameKey],
                options: [.skipsHiddenFiles]
            ) else { continue }
            for url in urls where url.pathExtension.lowercased() == "app" {
                guard let bundle = Bundle(url: url),
                      let id = bundle.bundleIdentifier,
                      !id.isEmpty,
                      byID[id] == nil else {
                    continue
                }
                let name = localizedName(at: url) ?? url.deletingPathExtension().lastPathComponent
                byID[id] = AppCatalogEntry(
                    bundleID: id,
                    displayName: name,
                    appURL: url,
                    isRunning: false,
                    fallbackSymbol: fallbackSymbol(for: id)
                )
            }
        }

        return byID.values
            .filter { !alreadyExcluded.contains($0.bundleID) }
            .sorted { lhs, rhs in
                if lhs.isRunning != rhs.isRunning {
                    return lhs.isRunning && !rhs.isRunning
                }
                return lhs.displayName.localizedCaseInsensitiveCompare(rhs.displayName) == .orderedAscending
            }
    }

    public static func icon(for entry: AppCatalogEntry) -> NSImage? {
        guard let url = entry.appURL else { return nil }
        return NSWorkspace.shared.icon(forFile: url.path)
    }

    public static func fallbackName(for bundleID: String) -> String {
        if let known = knownApps[bundleID] {
            return known.name
        }
        if let caseInsensitive = knownApps.first(where: { $0.key.lowercased() == bundleID.lowercased() }) {
            return caseInsensitive.value.name
        }
        let tail = bundleID.split(separator: ".").last.map(String.init) ?? bundleID
        guard let first = tail.first else { return bundleID }
        return first.uppercased() + tail.dropFirst()
    }

    public static func fallbackSymbol(for bundleID: String) -> String {
        if let known = knownApps[bundleID] {
            return known.symbol
        }
        if let caseInsensitive = knownApps.first(where: { $0.key.lowercased() == bundleID.lowercased() }) {
            return caseInsensitive.value.symbol
        }
        return "app"
    }

    private static func localizedName(at url: URL) -> String? {
        if let name = try? url.resourceValues(forKeys: [.localizedNameKey]).localizedName, !name.isEmpty {
            return name.hasSuffix(".app") ? String(name.dropLast(4)) : name
        }
        let bundle = Bundle(url: url)
        return (bundle?.localizedInfoDictionary?["CFBundleDisplayName"] as? String)
            ?? (bundle?.localizedInfoDictionary?["CFBundleName"] as? String)
            ?? url.deletingPathExtension().lastPathComponent
    }
}
