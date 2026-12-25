import AppKit
import FreeSkyKit

/// Tracks every visible FreeSky window and reports their frames in top-left logical
/// coordinates whenever any window shows, hides, moves, or resizes.
@MainActor
public final class OwnWindowTracker {
    private var trackedWindows: [ObjectIdentifier: WeakWindowBox] = [:]
    private var observers: [ObjectIdentifier: [NSObjectProtocol]] = [:]
    private var lastReported: [Rect]?
    private let onReport: ([Rect]) -> Void

    private final class WeakWindowBox {
        weak var window: NSWindow?
        init(_ window: NSWindow) {
            self.window = window
        }
    }

    public init(onReport: @escaping ([Rect]) -> Void) {
        self.onReport = onReport
    }

    public func register(_ window: NSWindow) {
        let key = ObjectIdentifier(window)
        guard trackedWindows[key] == nil else { return }
        trackedWindows[key] = WeakWindowBox(window)

        let center = NotificationCenter.default
        let names: [Notification.Name] = [
            NSWindow.didMoveNotification,
            NSWindow.didResizeNotification,
            NSWindow.didChangeScreenNotification,
            NSWindow.willCloseNotification,
        ]
        observers[key] = names.map { name in
            center.addObserver(forName: name, object: window, queue: .main) { [weak self] _ in
                Task { @MainActor in
                    self?.publishCurrentFrames()
                }
            }
        }
        publishCurrentFrames()
    }

    public func unregister(_ window: NSWindow) {
        let key = ObjectIdentifier(window)
        trackedWindows.removeValue(forKey: key)
        if let tokens = observers.removeValue(forKey: key) {
            for token in tokens {
                NotificationCenter.default.removeObserver(token)
            }
        }
        publishCurrentFrames()
    }

    public func publishCurrentFrames() {
        let primaryHeight = Self.primaryDisplayHeight()
        guard primaryHeight > 0 else { return }

        var rects: [Rect] = []
        for (key, box) in trackedWindows {
            guard let window = box.window else {
                trackedWindows.removeValue(forKey: key)
                continue
            }
            guard window.isVisible else { continue }
            let rect = CoordinateSpaceConverter.appKitToTopLeft(
                rect: window.frame,
                primaryDisplayHeight: primaryHeight
            )
            rects.append(rect)
        }

        if lastReported != rects {
            lastReported = rects
            onReport(rects)
        }
    }

    public static func primaryDisplayHeight() -> Double {
        let primary = NSScreen.screens.first { $0.frame.origin == .zero } ?? NSScreen.screens.first
        return Double(primary?.frame.height ?? 0)
    }
}
