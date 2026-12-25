import Foundation
import ServiceManagement

/// What macOS says about opening FreeSky at login.
public enum LoginItemStatus: Equatable, Sendable {
    case off
    case on
    /// Asked for, but switched off by the owner in System Settings. Only they can allow it there.
    case needsApproval
}

@MainActor
public protocol LoginItemControlling {
    var status: LoginItemStatus { get }
    func setEnabled(_ enabled: Bool) throws
    func openSystemSettings()
}

/// The application itself as a login item. macOS keeps the state: the owner can change it in
/// System Settings at any time, so it is always read from there and never from FreeSky's own file.
public struct SystemLoginItem: LoginItemControlling {
    /// Nil when not started from an application bundle, which is all that macOS can open at login.
    public init?(bundle: Bundle = .main) {
        guard bundle.bundleIdentifier != nil, bundle.bundleURL.pathExtension == "app" else { return nil }
    }

    public var status: LoginItemStatus {
        switch SMAppService.mainApp.status {
        case .enabled: return .on
        case .requiresApproval: return .needsApproval
        // An application that was never registered is "not found".
        case .notRegistered, .notFound: return .off
        @unknown default: return .off
        }
    }

    public func setEnabled(_ enabled: Bool) throws {
        if enabled {
            try SMAppService.mainApp.register()
        } else {
            try SMAppService.mainApp.unregister()
        }
    }

    public func openSystemSettings() {
        SMAppService.openSystemSettingsLoginItems()
    }
}
