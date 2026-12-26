import AppKit

/// Tells when the screen is locked, or another user takes over. Whoever may be talking there then is
/// not talking to FreeSky.
@MainActor
final class ScreenLock {
    private var observers: [(NotificationCenter, any NSObjectProtocol)] = []

    static var isLocked: Bool {
        let session = CGSessionCopyCurrentDictionary() as? [String: Any]
        return session?["CGSSessionScreenIsLocked"] as? Bool ?? false
    }

    init(onLock: @escaping @MainActor @Sendable () -> Void) {
        let report: @Sendable (Notification) -> Void = { _ in MainActor.assumeIsolated { onLock() } }
        for (center, name) in [
            (DistributedNotificationCenter.default(), Notification.Name("com.apple.screenIsLocked")),
            (NSWorkspace.shared.notificationCenter, NSWorkspace.sessionDidResignActiveNotification),
        ] {
            observers.append((center, center.addObserver(forName: name, object: nil, queue: .main, using: report)))
        }
    }

    func stop() {
        observers.forEach { $0.0.removeObserver($0.1) }
        observers = []
    }
}
