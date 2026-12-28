import CoreGraphics
import Foundation

/// Shows the core the displays of the desktop the agent is on, and no others: on the user's every
/// real one, on its own only that one. Recording has stopped before the agent changes sides.
public final class DesktopCaptureBackend: CaptureBackend, @unchecked Sendable {
    private let inner: any CaptureBackend
    private let desktop: AgentDesktopState

    public init(inner: any CaptureBackend, desktop: AgentDesktopState) {
        self.inner = inner
        self.desktop = desktop
    }

    public func displays() async throws -> [DisplayInfo] {
        let all = try await inner.displays()
        guard desktop.isAway else {
            // The user neither sees nor uses the agent's display, so on their side there is none.
            guard let own = desktop.own else { return all }
            return all.filter { $0.id != own.displayID }
        }
        guard let own = desktop.own, let display = all.first(where: { $0.id == own.displayID }) else {
            throw PlatformError.sessionLost(reason: "the agent's own desktop is no longer there")
        }
        // Only what lies below its menu bar: that shows the user's menu bar items, which are
        // neither the agent's to see nor to click.
        return [DisplayInfo(id: display.id, name: display.name, bounds: own.work, scale: display.scale, primary: true)]
    }

    public func startStream(
        for display: DisplayInfo,
        options: CaptureOptions,
        excludedBundleIDs: Set<String>,
        onFrame: @escaping @Sendable (CapturedFrame) -> Void,
        onStoppedWithError: @escaping @Sendable (Error) -> Void
    ) async throws -> StartedDisplayStream {
        let isOwn = desktop.own?.displayID == display.id
        return try await inner.startStream(
            for: display,
            options: options,
            excludedBundleIDs: excludedBundleIDs,
            onFrame: { frame in
                // The pointer that macOS knows of is the user's, and that is not on this display.
                onFrame(isOwn ? frame.withoutCursor() : frame)
            },
            onStoppedWithError: onStoppedWithError
        )
    }

    public func updateFilter(
        stream: any DisplayStreamHandle,
        display: DisplayInfo,
        excludedBundleIDs: Set<String>
    ) async throws -> Set<String> {
        try await inner.updateFilter(stream: stream, display: display, excludedBundleIDs: excludedBundleIDs)
    }
}

extension CapturedFrame {
    func withoutCursor() -> CapturedFrame {
        CapturedFrame(
            display: display, seq: seq, width: width, height: height, stride: stride, pixels: pixels, cursor: nil
        )
    }
}

public enum CaptureGeometry {
    /// The part of a display that a picture of `bounds` shows, counted from the display's own corner.
    /// `nil` if that is all of it, as it always is on the user's desktop.
    public static func sourceRect(of bounds: Rect, on display: Rect) -> CGRect? {
        guard bounds != display else { return nil }
        return CGRect(x: bounds.x - display.x, y: bounds.y - display.y, width: bounds.w, height: bounds.h)
    }
}
