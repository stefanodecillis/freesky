import AppKit
import CoreGraphics
import CoreMedia
import CoreVideo
import Foundation
import ScreenCaptureKit

public protocol DisplayStreamHandle: AnyObject, Sendable {
    func stop() async
}

public protocol CaptureBackend: Sendable {
    func displays() async throws -> [DisplayInfo]
    func startStream(
        for display: DisplayInfo,
        options: CaptureOptions,
        excludedBundleIDs: Set<String>,
        onFrame: @escaping @Sendable (CapturedFrame) -> Void
    ) async throws -> any DisplayStreamHandle
    func updateFilter(
        stream: any DisplayStreamHandle,
        display: DisplayInfo,
        excludedBundleIDs: Set<String>
    ) async throws
}

/// Manages one capture stream per active display, excludes FreeSky and configured apps,
/// updates filters when apps launch, and handles displays added or removed while running.
public actor ScreenCaptureManager {
    private struct ActiveStream {
        var display: DisplayInfo
        var handle: any DisplayStreamHandle
    }

    private let backend: any CaptureBackend
    private let ownBundleID: String
    private var activeStreams: [DisplayId: ActiveStream] = [:]
    private var sequences: [DisplayId: UInt64] = [:]
    private var currentOptions: CaptureOptions?
    private var frameHandler: (@Sendable (CapturedFrame) -> Void)?
    private var isCapturing = false

    public init(
        backend: any CaptureBackend,
        ownBundleID: String = Bundle.main.bundleIdentifier ?? "io.github.freesky.FreeSky"
    ) {
        self.backend = backend
        self.ownBundleID = ownBundleID
    }

    public func displays() async throws -> [DisplayInfo] {
        try await backend.displays()
    }

    public func startCapture(
        options: CaptureOptions,
        onFrame: @escaping @Sendable (CapturedFrame) -> Void
    ) async throws {
        await stopCapture()
        currentOptions = options
        frameHandler = onFrame
        isCapturing = true

        let displayList = try await backend.displays()
        let excluded = excludedSet(for: options)
        for display in displayList {
            try await startStreamLocked(for: display, options: options, excluded: excluded)
        }
    }

    public func stopCapture() async {
        isCapturing = false
        let handles = activeStreams.values.map(\.handle)
        activeStreams.removeAll()
        sequences.removeAll()
        currentOptions = nil
        frameHandler = nil
        for handle in handles {
            await handle.stop()
        }
    }

    public func updateExcludedApps(_ excludedApps: [String]) async {
        guard isCapturing, var options = currentOptions else { return }
        options.excludedApps = excludedApps
        currentOptions = options
        await refreshFilters()
    }

    public func handleAppLaunched(bundleID: String?) async {
        guard isCapturing, let options = currentOptions else { return }
        let excluded = excludedSet(for: options)
        if let bundleID, !excluded.contains(bundleID) {
            return
        }
        await refreshFilters()
    }

    public func handleDisplaysChanged() async {
        guard isCapturing, let options = currentOptions else { return }
        guard let latestDisplays = try? await backend.displays() else { return }

        let latestById = Dictionary(uniqueKeysWithValues: latestDisplays.map { ($0.id, $0) })
        let excluded = excludedSet(for: options)

        // Stop streams for disconnected displays.
        for (id, active) in activeStreams where latestById[id] == nil {
            await active.handle.stop()
            activeStreams.removeValue(forKey: id)
            sequences.removeValue(forKey: id)
        }

        // Start streams for newly added displays, or restart streams whose geometry/scale changed.
        for display in latestDisplays {
            if let existing = activeStreams[display.id] {
                if existing.display.bounds != display.bounds || existing.display.scale != display.scale {
                    await existing.handle.stop()
                    activeStreams.removeValue(forKey: display.id)
                    try? await startStreamLocked(for: display, options: options, excluded: excluded)
                }
            } else {
                try? await startStreamLocked(for: display, options: options, excluded: excluded)
            }
        }
    }

    public var activeDisplayIDs: Set<DisplayId> {
        Set(activeStreams.keys)
    }

    private func excludedSet(for options: CaptureOptions) -> Set<String> {
        var set = Set(options.excludedApps)
        if !ownBundleID.isEmpty {
            set.insert(ownBundleID)
        }
        return set
    }

    private func refreshFilters() async {
        guard let options = currentOptions else { return }
        let excluded = excludedSet(for: options)
        for active in activeStreams.values {
            try? await backend.updateFilter(stream: active.handle, display: active.display, excludedBundleIDs: excluded)
        }
    }

    private func startStreamLocked(
        for display: DisplayInfo,
        options: CaptureOptions,
        excluded: Set<String>
    ) async throws {
        let sink = frameHandler
        let counter = SequenceCounter()
        let handle = try await backend.startStream(
            for: display,
            options: options,
            excludedBundleIDs: excluded
        ) { rawFrame in
            let nextSeq = counter.next()
            let sequenced = CapturedFrame(
                display: rawFrame.display,
                seq: nextSeq,
                width: rawFrame.width,
                height: rawFrame.height,
                stride: rawFrame.stride,
                pixels: rawFrame.pixels,
                cursor: rawFrame.cursor
            )
            sink?(sequenced)
        }
        activeStreams[display.id] = ActiveStream(display: display, handle: handle)
    }
}

private final class SequenceCounter: @unchecked Sendable {
    private let lock = NSLock()
    private var value: UInt64 = 0

    func next() -> UInt64 {
        lock.withLock {
            value += 1
            return value
        }
    }
}

/// Real ScreenCaptureKit backend (macOS 14+). Compiled here; not executed in unit tests.
public final class SystemScreenCaptureBackend: CaptureBackend, @unchecked Sendable {
    private final class StreamBox: NSObject, DisplayStreamHandle, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
        let displayID: DisplayId
        private let lock = NSLock()
        private var _stream: SCStream?
        let queue: DispatchQueue
        let onFrame: @Sendable (CapturedFrame) -> Void

        init(displayID: DisplayId, queue: DispatchQueue, onFrame: @escaping @Sendable (CapturedFrame) -> Void) {
            self.displayID = displayID
            self.queue = queue
            self.onFrame = onFrame
        }

        func attach(stream: SCStream) {
            lock.withLock { _stream = stream }
        }

        var stream: SCStream? {
            lock.withLock { _stream }
        }

        func stop() async {
            if let activeStream = stream {
                try? await activeStream.stopCapture()
            }
        }

        func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of type: SCStreamOutputType) {
            guard type == .screen, sampleBuffer.isValid else { return }
            guard let attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
                  let statusRaw = attachments.first?[.status] as? Int,
                  SCFrameStatus(rawValue: statusRaw) == .complete else {
                return
            }
            guard let imageBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else { return }

            CVPixelBufferLockBaseAddress(imageBuffer, .readOnly)
            defer { CVPixelBufferUnlockBaseAddress(imageBuffer, .readOnly) }

            guard let baseAddress = CVPixelBufferGetBaseAddress(imageBuffer) else { return }
            let width = UInt32(CVPixelBufferGetWidth(imageBuffer))
            let height = UInt32(CVPixelBufferGetHeight(imageBuffer))
            let stride = UInt32(CVPixelBufferGetBytesPerRow(imageBuffer))
            let length = Int(stride) * Int(height)
            guard length > 0 else { return }

            let pixels = Data(bytes: baseAddress, count: length)
            let cursorPoint: Point? = CGEvent(source: nil).map {
                Point(x: Double($0.location.x), y: Double($0.location.y))
            }

            onFrame(CapturedFrame(
                display: displayID,
                seq: 0,
                width: width,
                height: height,
                stride: stride,
                pixels: pixels,
                cursor: cursorPoint
            ))
        }

        func stream(_ stream: SCStream, didStopWithError error: Error) {
            // Stream stopped externally (for example display sleep or permission revocation).
        }
    }

    public init() {}

    public func displays() async throws -> [DisplayInfo] {
        guard CGPreflightScreenCaptureAccess() else {
            throw PlatformError.permissionDenied(permission: .screenCapture)
        }
        let content: SCShareableContent
        do {
            content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        } catch {
            throw PlatformError.failed(message: "Could not list displays: \(error.localizedDescription)")
        }

        let mainID = CGMainDisplayID()
        let screenMeta = await MainActor.run { Self.screenMetadataByDisplayID() }
        return content.displays.map { scDisplay in
            let id = scDisplay.displayID
            let cgBounds = CGDisplayBounds(id)
            let bounds = Rect(
                x: Double(cgBounds.origin.x),
                y: Double(cgBounds.origin.y),
                w: Double(cgBounds.size.width),
                h: Double(cgBounds.size.height)
            )
            let meta = screenMeta[id]
            let scale = meta?.scale ?? Self.fallbackScale(displayID: id, logicalWidth: bounds.w)
            let name = meta?.name ?? "Display \(id)"
            return DisplayInfo(
                id: id,
                name: name,
                bounds: bounds,
                scale: scale,
                primary: id == mainID
            )
        }
    }

    public func startStream(
        for display: DisplayInfo,
        options: CaptureOptions,
        excludedBundleIDs: Set<String>,
        onFrame: @escaping @Sendable (CapturedFrame) -> Void
    ) async throws -> any DisplayStreamHandle {
        guard CGPreflightScreenCaptureAccess() else {
            throw PlatformError.permissionDenied(permission: .screenCapture)
        }
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        guard let scDisplay = content.displays.first(where: { $0.displayID == display.id }) else {
            throw PlatformError.failed(message: "Display \(display.id) is no longer connected.")
        }

        let filter = makeFilter(content: content, display: scDisplay, excludedBundleIDs: excludedBundleIDs)
        let config = SCStreamConfiguration()
        config.pixelFormat = kCVPixelFormatType_32BGRA
        config.width = max(1, Int((display.bounds.w * display.scale).rounded()))
        config.height = max(1, Int((display.bounds.h * display.scale).rounded()))
        config.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(max(1, options.maxFps)))
        config.showsCursor = true
        config.queueDepth = 2

        let queue = DispatchQueue(label: "io.github.freesky.capture.\(display.id)", qos: .userInitiated)
        let box = StreamBox(displayID: display.id, queue: queue, onFrame: onFrame)
        let stream = SCStream(filter: filter, configuration: config, delegate: box)
        box.attach(stream: stream)
        try stream.addStreamOutput(box, type: .screen, sampleHandlerQueue: queue)
        try await stream.startCapture()
        return box
    }

    public func updateFilter(
        stream: any DisplayStreamHandle,
        display: DisplayInfo,
        excludedBundleIDs: Set<String>
    ) async throws {
        guard let box = stream as? StreamBox, let activeStream = box.stream else { return }
        let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
        guard let scDisplay = content.displays.first(where: { $0.displayID == display.id }) else { return }
        let filter = makeFilter(content: content, display: scDisplay, excludedBundleIDs: excludedBundleIDs)
        try await activeStream.updateContentFilter(filter)
    }

    private func makeFilter(
        content: SCShareableContent,
        display: SCDisplay,
        excludedBundleIDs: Set<String>
    ) -> SCContentFilter {
        let ownPID = ProcessInfo.processInfo.processIdentifier
        let excludedApps = content.applications.filter { app in
            app.processID == ownPID || excludedBundleIDs.contains(app.bundleIdentifier)
        }
        return SCContentFilter(display: display, excludingApplications: excludedApps, exceptingWindows: [])
    }

    @MainActor
    private static func screenMetadataByDisplayID() -> [DisplayId: (name: String, scale: Double)] {
        var result: [DisplayId: (String, Double)] = [:]
        for screen in NSScreen.screens {
            if let number = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber {
                result[number.uint32Value] = (screen.localizedName, Double(screen.backingScaleFactor))
            }
        }
        return result
    }

    private static func fallbackScale(displayID: DisplayId, logicalWidth: Double) -> Double {
        guard logicalWidth > 0, let mode = CGDisplayCopyDisplayMode(displayID) else {
            return 1.0
        }
        return max(1.0, Double(mode.pixelWidth) / logicalWidth)
    }
}

/// Observes application launches and display configuration changes to keep `ScreenCaptureManager` synced.
@MainActor
public final class SystemCaptureEnvironmentObserver {
    private let manager: ScreenCaptureManager
    private var launchObserver: NSObjectProtocol?
    private var displayObserver: NSObjectProtocol?

    public init(manager: ScreenCaptureManager) {
        self.manager = manager
    }

    public func start() {
        guard launchObserver == nil else { return }
        let manager = self.manager
        launchObserver = NSWorkspace.shared.notificationCenter.addObserver(
            forName: NSWorkspace.didLaunchApplicationNotification,
            object: nil,
            queue: .main
        ) { notification in
            let app = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
            let bundleID = app?.bundleIdentifier
            Task {
                await manager.handleAppLaunched(bundleID: bundleID)
            }
        }

        displayObserver = NotificationCenter.default.addObserver(
            forName: NSApplication.didChangeScreenParametersNotification,
            object: nil,
            queue: .main
        ) { _ in
            Task {
                await manager.handleDisplaysChanged()
            }
        }
    }

    public func stop() {
        if let launchObserver {
            NSWorkspace.shared.notificationCenter.removeObserver(launchObserver)
            self.launchObserver = nil
        }
        if let displayObserver {
            NotificationCenter.default.removeObserver(displayObserver)
            self.displayObserver = nil
        }
    }
}
