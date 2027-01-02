import AppKit
import CoreGraphics
import CoreMedia
import CoreVideo
import Foundation
import ScreenCaptureKit

/// Records one window, with whatever of its own application lies over it, and nothing else.
public protocol WindowCaptureBackend: Sendable {
    func startStream(
        for window: InsideWindow,
        bounds: Rect,
        scale: Double,
        options: CaptureOptions,
        onFrame: @escaping @Sendable (CapturedFrame) -> Void,
        onStoppedWithError: @escaping @Sendable (Error) -> Void
    ) async throws -> any DisplayStreamHandle
    /// How many pixels a point has where the window is.
    func scale(at bounds: Rect) async -> Double
}

/// Shows the core the displays of the place the agent is in: on the whole screen every display, as
/// always, inside an application one, which is its window. Recording has stopped before the agent
/// changes places.
public final class PlaceCaptureBackend: CaptureBackend, @unchecked Sendable {
    private let whole: any CaptureBackend
    private let window: any WindowCaptureBackend
    private let place: AgentPlace
    private let bounds: @Sendable (UInt32) -> Rect?

    /// `bounds` says where a window is now, `nil` if it is gone.
    public init(
        whole: any CaptureBackend, window: any WindowCaptureBackend, place: AgentPlace,
        bounds: @escaping @Sendable (UInt32) -> Rect?
    ) {
        self.whole = whole
        self.window = window
        self.place = place
        self.bounds = bounds
    }

    public func displays() async throws -> [DisplayInfo] {
        guard let inside = place.inside else { return try await whole.displays() }
        guard let now = bounds(inside.windowID), now.w > 0, now.h > 0 else {
            throw PlatformError.sessionLost(reason: "the window of \(inside.appName) is gone")
        }
        let scale = await window.scale(at: now)
        return [DisplayInfo(id: AgentPlace.displayID, name: inside.appName, bounds: now, scale: scale, primary: true)]
    }

    public func startStream(
        for display: DisplayInfo,
        options: CaptureOptions,
        excludedBundleIDs: Set<String>,
        onFrame: @escaping @Sendable (CapturedFrame) -> Void,
        onStoppedWithError: @escaping @Sendable (Error) -> Void
    ) async throws -> StartedDisplayStream {
        guard display.id == AgentPlace.displayID, let inside = place.inside else {
            return try await whole.startStream(
                for: display, options: options, excludedBundleIDs: excludedBundleIDs, onFrame: onFrame,
                onStoppedWithError: onStoppedWithError
            )
        }
        // An excluded application is never recorded, also not on purpose.
        guard !excludedBundleIDs.contains(inside.appID) else {
            throw PlatformError.failed(message: "The user has excluded \(inside.appName) from FreeSky.")
        }
        let handle = try await window.startStream(
            for: inside, bounds: display.bounds, scale: display.scale, options: options, onFrame: onFrame,
            onStoppedWithError: onStoppedWithError
        )
        // Nothing of any other application is in the picture, so every excluded one is left out.
        return StartedDisplayStream(handle: handle, coveredExcludedBundleIDs: excludedBundleIDs)
    }

    public func updateFilter(
        stream: any DisplayStreamHandle,
        display: DisplayInfo,
        excludedBundleIDs: Set<String>
    ) async throws -> Set<String> {
        guard display.id == AgentPlace.displayID else {
            return try await whole.updateFilter(stream: stream, display: display, excludedBundleIDs: excludedBundleIDs)
        }
        return excludedBundleIDs
    }
}

/// Real ScreenCaptureKit stream of one window. Compiled here; not executed in unit tests.
///
/// The display is recorded with nothing in it but the windows of that application, and of the display
/// only the part where the window lies. So sheets, panels and lists of the application are in the
/// picture, and nothing of the user's, whatever lies over the window.
public final class SystemWindowCapture: WindowCaptureBackend, @unchecked Sendable {
    private final class Box: NSObject, DisplayStreamHandle, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
        private let lock = NSLock()
        private var stream: SCStream?
        private var stopped = false
        private var windows: Set<CGWindowID> = []
        private var refresh: Task<Void, Never>?
        let pid: Int32
        let display: CGDirectDisplayID
        let onFrame: @Sendable (CapturedFrame) -> Void
        let onStoppedWithError: @Sendable (Error) -> Void

        init(
            pid: Int32, display: CGDirectDisplayID, onFrame: @escaping @Sendable (CapturedFrame) -> Void,
            onStoppedWithError: @escaping @Sendable (Error) -> Void
        ) {
            self.pid = pid
            self.display = display
            self.onFrame = onFrame
            self.onStoppedWithError = onStoppedWithError
        }

        func attach(_ stream: SCStream, windows: Set<CGWindowID>) {
            lock.withLock {
                self.stream = stream
                self.windows = windows
            }
            // A sheet or a list that opens later is a new window of the application.
            refresh = Task { [weak self] in
                while !Task.isCancelled {
                    try? await Task.sleep(nanoseconds: 400_000_000)
                    await self?.includeNewWindows()
                }
            }
        }

        private func includeNewWindows() async {
            guard let stream = lock.withLock({ stopped ? nil : stream }),
                  let filter = try? await SystemWindowCapture.filter(pid: pid, display: display) else {
                return
            }
            let changed = lock.withLock {
                defer { windows = filter.windows }
                return windows != filter.windows
            }
            if changed { try? await stream.updateContentFilter(filter.filter) }
        }

        func stop() async {
            refresh?.cancel()
            let active = lock.withLock { () -> SCStream? in
                stopped = true
                return stream
            }
            if let active { try? await active.stopCapture() }
        }

        func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of type: SCStreamOutputType) {
            guard type == .screen, sampleBuffer.isValid, !lock.withLock({ stopped }),
                  let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
                  let status = attachments.first?[.status] as? Int, SCFrameStatus(rawValue: status) == .complete,
                  let image = CMSampleBufferGetImageBuffer(sampleBuffer) else {
                return
            }
            CVPixelBufferLockBaseAddress(image, .readOnly)
            defer { CVPixelBufferUnlockBaseAddress(image, .readOnly) }
            guard let base = CVPixelBufferGetBaseAddress(image) else { return }
            let (width, height, stride) = (CVPixelBufferGetWidth(image), CVPixelBufferGetHeight(image), CVPixelBufferGetBytesPerRow(image))
            guard stride * height > 0 else { return }
            onFrame(CapturedFrame(
                display: AgentPlace.displayID, seq: 0, width: UInt32(width), height: UInt32(height), stride: UInt32(stride),
                pixels: Data(bytes: base, count: stride * height),
                // The user's pointer is none of the agent's business in there.
                cursor: nil
            ))
        }

        func stream(_ stream: SCStream, didStopWithError error: Error) {
            guard !lock.withLock({ stopped }) else { return }
            onStoppedWithError(error)
        }
    }

    public init() {}

    /// The display, with nothing in it but the windows of one application.
    fileprivate static func filter(pid: Int32, display: CGDirectDisplayID) async throws -> (filter: SCContentFilter, windows: Set<CGWindowID>, frame: CGRect) {
        let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        guard let screen = content.displays.first(where: { $0.displayID == display }) else {
            throw PlatformError.sessionLost(reason: "the display of that window is gone")
        }
        let windows = content.windows.filter { $0.owningApplication?.processID == pid }
        return (SCContentFilter(display: screen, including: windows), Set(windows.map(\.windowID)), screen.frame)
    }

    private static func display(of bounds: Rect) -> CGDirectDisplayID {
        var id: CGDirectDisplayID = 0
        var count: UInt32 = 0
        CGGetDisplaysWithPoint(CGPoint(x: bounds.center.x, y: bounds.center.y), 1, &id, &count)
        return count > 0 ? id : CGMainDisplayID()
    }

    public func scale(at bounds: Rect) async -> Double {
        let id = Self.display(of: bounds)
        return await MainActor.run {
            let screen = NSScreen.screens.first {
                ($0.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber)?.uint32Value == id
            }
            return Double(screen?.backingScaleFactor ?? 1)
        }
    }

    public func startStream(
        for window: InsideWindow,
        bounds: Rect,
        scale: Double,
        options: CaptureOptions,
        onFrame: @escaping @Sendable (CapturedFrame) -> Void,
        onStoppedWithError: @escaping @Sendable (Error) -> Void
    ) async throws -> any DisplayStreamHandle {
        guard CGPreflightScreenCaptureAccess() else {
            throw PlatformError.permissionDenied(permission: .screenCapture)
        }
        let display = Self.display(of: bounds)
        let made = try await Self.filter(pid: window.pid, display: display)
        guard made.windows.contains(window.windowID) else {
            throw PlatformError.sessionLost(reason: "the window of \(window.appName) is not on this desktop any more")
        }
        let config = SCStreamConfiguration()
        config.pixelFormat = kCVPixelFormatType_32BGRA
        config.sourceRect = CGRect(x: bounds.x - made.frame.minX, y: bounds.y - made.frame.minY, width: bounds.w, height: bounds.h)
        config.width = max(1, Int((bounds.w * scale).rounded()))
        config.height = max(1, Int((bounds.h * scale).rounded()))
        config.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(max(1, options.maxFps)))
        config.showsCursor = false
        config.queueDepth = 2
        let box = Box(pid: window.pid, display: display, onFrame: onFrame, onStoppedWithError: onStoppedWithError)
        let stream = SCStream(filter: made.filter, configuration: config, delegate: box)
        try stream.addStreamOutput(box, type: .screen, sampleHandlerQueue: DispatchQueue(label: "dev.freesky.capture.window", qos: .userInitiated))
        try await stream.startCapture()
        box.attach(stream, windows: made.windows)
        return box
    }
}

/// Answers questions about windows and controls for the place the agent is in. Inside an application
/// they are about its window alone, whatever the user has in front and whatever lies over it.
public final class PlaceAccessibilityBackend: AccessibilityBackend, @unchecked Sendable {
    private let whole: any AccessibilityBackend
    private let place: AgentPlace
    private let system: any InsideSystem
    private let elementInside: @Sendable (Point, Int32) async -> Element?

    /// `elementInside`: the control of one application at a point of the screen.
    public init(
        whole: any AccessibilityBackend, place: AgentPlace, system: any InsideSystem,
        elementInside: @escaping @Sendable (Point, Int32) async -> Element?
    ) {
        self.whole = whole
        self.place = place
        self.system = system
        self.elementInside = elementInside
    }

    private func window(_ inside: InsideWindow) -> WindowInfo? {
        guard let bounds = system.bounds(of: inside.windowID) else { return nil }
        // Where the core was last told it is: its points are counted from there.
        return WindowInfo(
            appId: inside.appID, appName: inside.appName, title: system.title(of: inside.windowID, pid: inside.pid),
            bounds: place.pictured ?? bounds
        )
    }

    public func activeWindow() async -> WindowInfo? {
        guard let inside = place.inside else { return await whole.activeWindow() }
        return window(inside)
    }

    public func windowAt(_ point: Point) async -> WindowInfo? {
        guard let inside = place.inside else { return await whole.windowAt(point) }
        guard let shown = window(inside), shown.bounds?.contains(point) == true else { return nil }
        note(point, in: inside)
        return shown
    }

    /// Which window of the application the core is answered about: a click there reaches no other.
    private func note(_ point: Point, in inside: InsideWindow) {
        guard let local = place.local(point), let now = system.bounds(of: inside.windowID) else { return }
        let screen = Point(x: now.x + local.x, y: now.y + local.y)
        place.judge(point, as: system.window(of: inside.pid, at: screen) ?? inside.windowID)
    }

    public func elementAt(_ point: Point) async -> Element? {
        guard let inside = place.inside else { return await whole.elementAt(point) }
        // The window may have moved since the picture: the point is counted from its corner.
        guard let local = place.local(point), let now = system.bounds(of: inside.windowID),
              local.x >= 0, local.y >= 0, local.x < now.w, local.y < now.h else {
            return nil
        }
        note(point, in: inside)
        return await elementInside(Point(x: now.x + local.x, y: now.y + local.y), inside.pid).map { asPictured($0) }
    }

    /// Controls are where the window is now. The core has them where its picture shows them.
    private func asPictured(_ element: Element) -> Element {
        guard let inside = place.inside, let shown = place.pictured, let now = system.bounds(of: inside.windowID),
              let bounds = element.bounds, shown.x != now.x || shown.y != now.y else {
            return element
        }
        var moved = element
        moved.bounds = Rect(x: bounds.x - now.x + shown.x, y: bounds.y - now.y + shown.y, w: bounds.w, h: bounds.h)
        return moved
    }

    /// The application the agent works in is its target, and these two are about the target already.
    public func focusedElement() async -> Element? {
        await whole.focusedElement().map { place.isInside ? asPictured($0) : $0 }
    }

    public func elements(limit: Int) async -> [Element] {
        let all = await whole.elements(limit: limit)
        return place.isInside ? all.map { asPictured($0) } : all
    }

    public func inSight(limit: Int) async -> [WindowInSight] {
        guard let inside = place.inside else { return await whole.inSight(limit: limit) }
        guard let shown = window(inside) else { return [] }
        return [WindowInSight(window: shown, elements: await elements(limit: limit))]
    }
}
