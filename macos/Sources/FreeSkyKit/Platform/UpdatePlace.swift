import Darwin
import Foundation
import Security

/// Whether FreeSky can be replaced where it is, without a password.
public enum UpdatePlace: Equatable, Sendable {
    case good
    /// On its disk image, or where macOS has put it because it was opened right after the download. A folder of
    /// the user's own would do.
    case passing
    /// The user cannot write there, or it belongs to somebody else.
    case locked

    public static func of(_ bundle: URL) -> UpdatePlace {
        var volume = statfs()
        let isReadOnly = statfs(bundle.path, &volume) == 0 && volume.f_flags & UInt32(MNT_RDONLY) != 0
        if isReadOnly || bundle.path.contains("/AppTranslocation/") { return .passing }
        // As the updater counts it: with anything less it would ask for a password.
        let files = FileManager.default
        let isWritable = files.isWritableFile(atPath: bundle.path)
            && files.isWritableFile(atPath: bundle.deletingLastPathComponent().path)
        return isWritable && canMakeLike(bundle) ? .good : .locked
    }

    /// Whether the user can make something with the same owner and group.
    private static func canMakeLike(_ bundle: URL) -> Bool {
        var found = stat()
        guard stat(bundle.path, &found) == 0 else { return false }
        let trial = FileManager.default.temporaryDirectory.appendingPathComponent("freesky-\(UUID().uuidString)")
        guard FileManager.default.createFile(atPath: trial.path, contents: nil) else { return false }
        defer { try? FileManager.default.removeItem(at: trial) }
        return chown(trial.path, found.st_uid, found.st_gid) == 0
    }

    /// Whether to offer the Applications folder: from the disk image, and from where downloads land.
    public static func isWorthMoving(_ bundle: URL, downloads: URL?) -> Bool {
        if of(bundle) == .passing { return true }
        guard let downloads else { return false }
        return bundle.standardizedFileURL.path.hasPrefix(downloads.standardizedFileURL.path + "/")
    }

    /// What it is called where it belongs.
    public static let name = "FreeSky.app"

    /// Puts a copy into `folder` and says where it is. What is there under that name goes to the Trash.
    public static func move(_ bundle: URL, to folder: URL) throws -> URL {
        let files = FileManager.default
        let target = folder.appendingPathComponent(name, isDirectory: true)
        // Complete before anything is taken away.
        let new = folder.appendingPathComponent(".FreeSky-\(UUID().uuidString).app", isDirectory: true)
        do {
            try files.copyItem(at: bundle, to: new)
            // The user has allowed this very application already. With the mark macOS would go on running it from
            // a passing place.
            removeQuarantine(from: new)
            if files.fileExists(atPath: target.path) { try files.trashItem(at: target, resultingItemURL: nil) }
            try files.moveItem(at: new, to: target)
        } catch {
            try? files.removeItem(at: new)
            throw error
        }
        return target
    }

    private static func removeQuarantine(from bundle: URL) {
        let inside = FileManager.default.enumerator(at: bundle, includingPropertiesForKeys: nil)
        for case let file as URL in [bundle as Any] + (inside.map { Array($0) } ?? []) {
            removexattr(file.path, "com.apple.quarantine", XATTR_NOFOLLOW)
        }
    }
}

/// Who has made the build that runs.
public enum BuildSignature {
    /// Signed for the public with a certificate from Apple. Any other build is somebody's own, and a new version
    /// would take it away from them.
    public static var isForThePublic: Bool {
        var code: SecCode?
        var requirement: SecRequirement?
        // The marks of a "Developer ID Application" certificate and of the authority that gives them out.
        let rule = "anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] exists "
            + "and certificate leaf[field.1.2.840.113635.100.6.1.13] exists"
        guard SecCodeCopySelf([], &code) == errSecSuccess, let code,
              SecRequirementCreateWithString(rule as CFString, [], &requirement) == errSecSuccess
        else { return false }
        return SecCodeCheckValidity(code, [], requirement) == errSecSuccess
    }
}
