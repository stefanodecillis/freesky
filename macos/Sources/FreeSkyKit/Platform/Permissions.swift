import AppKit
@preconcurrency import AVFoundation
import ApplicationServices
import CoreGraphics
import Foundation

public protocol PermissionSystemBackend: Sendable {
    func status(for permission: Permission) async -> PermissionStatus
    func request(_ permission: Permission) async -> PermissionStatus
    func openSystemSettings(for permission: Permission) async
    /// Whether macOS has put its own question on the screen. It leads to System Settings by itself.
    func isAsking() async -> Bool
}

/// Coordinates permission queries, prompts, and System Settings links cleanly behind a protocol.
public actor PermissionCoordinator {
    private let backend: any PermissionSystemBackend
    private var cached: [Permission: PermissionStatus] = [:]

    public init(backend: any PermissionSystemBackend) {
        self.backend = backend
    }

    public static func settingsURL(for permission: Permission) -> URL {
        let pane: String
        switch permission {
        case .screenCapture:
            pane = "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
        case .accessibility, .inputControl:
            pane = "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
        case .microphone:
            pane = "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
        }
        return URL(string: pane)!
    }

    public func status(for permission: Permission) async -> PermissionStatus {
        let current = await backend.status(for: permission)
        cached[permission] = current
        return current
    }

    public func refreshAll() async -> [Permission: PermissionStatus] {
        for permission in Permission.allCases {
            cached[permission] = await backend.status(for: permission)
        }
        return cached
    }

    public func request(_ permission: Permission) async -> PermissionStatus {
        let before = await backend.status(for: permission)
        if before == .granted {
            cached[permission] = .granted
            return .granted
        }
        if before == .denied {
            await backend.openSystemSettings(for: permission)
            cached[permission] = .denied
            return .denied
        }
        let after = await backend.request(permission)
        cached[permission] = after
        // macOS asks only once, and in some versions not at all. A click must not go without an answer.
        if after != .granted && permission != .microphone, !(await backend.isAsking()) {
            await backend.openSystemSettings(for: permission)
        }
        return after
    }

    public func openSystemSettings(for permission: Permission) async {
        await backend.openSystemSettings(for: permission)
    }
}

/// Real macOS TCC permission checks and prompts. Compiled here; never executed in tests.
public final class SystemPermissionBackend: PermissionSystemBackend, @unchecked Sendable {
    private let lock = NSLock()
    private var requestedPermissions: Set<Permission> = []

    public init() {}

    public func status(for permission: Permission) async -> PermissionStatus {
        switch permission {
        case .screenCapture:
            if CGPreflightScreenCaptureAccess() {
                return .granted
            }
            return wasRequested(permission) ? .denied : .notDetermined

        case .accessibility:
            if AXIsProcessTrusted() {
                return .granted
            }
            return wasRequested(permission) ? .denied : .notDetermined

        case .inputControl:
            if AXIsProcessTrusted() || CGPreflightPostEventAccess() {
                return .granted
            }
            return wasRequested(permission) ? .denied : .notDetermined

        case .microphone:
            switch AVCaptureDevice.authorizationStatus(for: .audio) {
            case .authorized:
                return .granted
            case .denied, .restricted:
                return .denied
            case .notDetermined:
                return .notDetermined
            @unknown default:
                return .unavailable
            }
        }
    }

    public func request(_ permission: Permission) async -> PermissionStatus {
        markRequested(permission)
        switch permission {
        case .screenCapture:
            let granted = CGRequestScreenCaptureAccess()
            return granted ? .granted : .denied

        case .accessibility:
            let options = ["AXTrustedCheckOptionPrompt": true] as CFDictionary
            let trusted = AXIsProcessTrustedWithOptions(options)
            return trusted ? .granted : .denied

        case .inputControl:
            let options = ["AXTrustedCheckOptionPrompt": true] as CFDictionary
            let trusted = AXIsProcessTrustedWithOptions(options) || CGRequestPostEventAccess()
            return trusted ? .granted : .denied

        case .microphone:
            let granted = await AVCaptureDevice.requestAccess(for: .audio)
            return granted ? .granted : .denied
        }
    }

    public func openSystemSettings(for permission: Permission) async {
        let url = PermissionCoordinator.settingsURL(for: permission)
        await MainActor.run {
            _ = NSWorkspace.shared.open(url)
        }
    }

    /// The question comes a moment after it was asked for.
    public func isAsking() async -> Bool {
        for _ in 0..<15 {
            if await SystemSettings.isAskingForPermission() { return true }
            try? await Task.sleep(for: .milliseconds(100))
        }
        return false
    }

    private func wasRequested(_ permission: Permission) -> Bool {
        lock.withLock { requestedPermissions.contains(permission) }
    }

    private func markRequested(_ permission: Permission) {
        lock.withLock { _ = requestedPermissions.insert(permission) }
    }
}

/// What can be seen of System Settings and of the questions of macOS. None of it needs a permission.
@MainActor
public enum SystemSettings {
    private static let settings = "com.apple.systempreferences"
    /// Asks for Screen Recording and for Accessibility. It always runs, but has a window only while it asks.
    private static let asker = "com.apple.accessibility.universalAccessAuthWarn"

    static func isAskingForPermission() -> Bool { !windows(of: asker).isEmpty }

    /// Its window while the owner is using it, counted from the top left. A sheet in it is smaller.
    public static func windowInFront() -> Rect? {
        guard NSWorkspace.shared.frontmostApplication?.bundleIdentifier == settings else { return nil }
        let largest = windows(of: settings).max { $0.width * $0.height < $1.width * $1.height }
        return largest.map { Rect(x: $0.minX, y: $0.minY, w: $0.width, h: $0.height) }
    }

    /// The page for the permissions is a program of its own.
    static let page = "/System/Library/ExtensionKit/Extensions/SecurityPrivacyExtension.appex/"

    /// Whether it is System Settings that makes this application quit, and not the owner or the end of the session.
    public static func isEnding(
        by event: NSAppleEventDescriptor?, sender: (NSAppleEventDescriptor) -> String? = SystemSettings.sender
    ) -> Bool {
        guard let event, event.eventClass == AEEventClass(kCoreEventClass),
              event.eventID == AEEventID(kAEQuitApplication)
        else { return false }
        return sender(event)?.hasPrefix(page) == true
    }

    /// The program that sent it. macOS says which, and a sender cannot say anything else.
    public nonisolated static func sender(of event: NSAppleEventDescriptor) -> String? {
        guard let pid = event.attributeDescriptor(forKeyword: AEKeyword(keySenderPIDAttr))?.int32Value else { return nil }
        var buffer = [CChar](repeating: 0, count: Int(4 * MAXPATHLEN))
        let length = proc_pidpath(pid, &buffer, UInt32(buffer.count))
        return length > 0 ? String(decoding: buffer.prefix(Int(length)).map(UInt8.init(bitPattern:)), as: UTF8.self) : nil
    }

    private static func windows(of bundleID: String) -> [CGRect] {
        let pids = Set(NSRunningApplication.runningApplications(withBundleIdentifier: bundleID).map(\.processIdentifier))
        guard !pids.isEmpty else { return [] }
        return MacAgentInputSystem.list(.optionOnScreenOnly)
            .filter { pids.contains($0.pid) && $0.alpha > 0 }
            .map(\.bounds)
    }
}
