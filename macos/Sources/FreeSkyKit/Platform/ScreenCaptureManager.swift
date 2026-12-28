import AppKit
import CoreGraphics
import CoreMedia
import CoreVideo
import Foundation
import ScreenCaptureKit

public protocol DisplayStreamHandle: AnyObject, Sendable {
    func stop() async
}

/// Result of starting or updating a display stream, including which excluded bundle IDs
/// were actually present in ScreenCaptureKit's content filter.
public struct StartedDisplayStream: Sendable {
    public let handle: any DisplayStreamHandle
    public let coveredExcludedBundleIDs: Set<String>

    public init(handle: any DisplayStreamHandle, coveredExcludedBundleIDs: Set<String>) {
        self.handle = handle
        self.coveredExcludedBundleIDs = coveredExcludedBundleIDs
    }
}

/// Pure privacy decision type deciding whether a frame may be delivered and whether a
/// workspace event requires rebuilding the ScreenCaptureKit exclusion filter.
public struct CaptureExclusionGuard: Equatable, Sendable {
    public var excludedBundleIDs: Set<String>
    public var filterCoveredBundleIDs: Set<String>
    public var frontmostBundleID: String?

    public init(
        excludedBundleIDs: Set<String> = [],
        filterCoveredBundleIDs: Set<String> = [],
        frontmostBundleID: String? = nil
    ) {
        self.excludedBundleIDs = excludedBundleIDs
        self.filterCoveredBundleIDs = filterCoveredBundleIDs
        self.frontmostBundleID = frontmostBundleID
    }

    /// Drops frames as a safety net whenever the frontmost application is excluded
    /// but is not yet covered by the active ScreenCaptureKit content filter.
    public func shouldDeliverFrame() -> Bool {
        guard let front = frontmostBundleID, !front.isEmpty else {
            return true
        }
        if excludedBundleIDs.contains(front) && !filterCoveredBundleIDs.contains(front) {
            return false
        }
        return true
    }

    public func shouldRefreshFilter(forBundleID bundleID: String?) -> Bool {
        guard let bundleID, !bundleID.isEmpty else {
            return true
        }
        return excludedBundleIDs.contains(bundleID)
    }
}

public protocol CaptureBackend: Sendable {
    func displays() async throws -> [DisplayInfo]
    func startStream(
        for display: DisplayInfo,
        options: CaptureOptions,
        excludedBundleIDs: Set<String>,
        onFrame: @escaping @Sendable (CapturedFrame) -> Void,
        onStoppedWithError: @escaping @Sendable (Error) -> Void
    ) async throws -> StartedDisplayStream
    func updateFilter(
        stream: any DisplayStreamHandle,
        display: DisplayInfo,
        excludedBundleIDs: Set<String>
    ) async throws -> Set<String>
}

/// Manages one capture stream per active display, excludes FreeSky and configured apps,
/// prevents post-stop stream leaks across suspension points via a session number, restarts
/// streams that stop with error, and drops frames while an uncovered excluded app is frontmost.
public actor ScreenCaptureManager {
    private struct ActiveStream {
        let token: UInt64
        var display: DisplayInfo
        var handle: any DisplayStreamHandle
        let door: FrameDoor
        var coveredExcluded: Set<String>
    }

    private let backend: any CaptureBackend
    private let ownBundleID: String
    private let restartBackoffNanoseconds: [UInt64]
    private let exclusionGate = ExclusionGate()

    private var sessionID: UInt64 = 0
    private var nextStreamToken: UInt64 = 0
    private var activeStreams: [DisplayId: ActiveStream] = [:]
    private var restartTasks: [DisplayId: Task<Void, Never>] = [:]
    private var consecutiveFailures: [DisplayId: Int] = [:]
    private var sequences: [DisplayId: SequenceCounter] = [:]
    private var currentOptions: CaptureOptions?
    private var frameHandler: (@Sendable (CapturedFrame) -> Void)?
    private var isCapturing = false

    public init(
        backend: any CaptureBackend,
        ownBundleID: String = Bundle.main.bundleIdentifier ?? "io.github.freesky.FreeSky",
        restartBackoffNanoseconds: [UInt64] = [200_000_000, 500_000_000, 1_000_000_000]
    ) {
        self.backend = backend
        self.ownBundleID = ownBundleID
        self.restartBackoffNanoseconds = restartBackoffNanoseconds.isEmpty ? [200_000_000] : restartBackoffNanoseconds
    }

    public func displays() async throws -> [DisplayInfo] {
        try await backend.displays()
    }

    public func startCapture(
        options: CaptureOptions,
        initialFrontmostBundleID: String? = nil,
        onFrame: @escaping @Sendable (CapturedFrame) -> Void
    ) async throws {
        // Advance session first so any in-flight start/restart from an earlier session discards itself.
        sessionID += 1
        let mySession = sessionID

        await tearDownActiveStreams()
        guard sessionID == mySession else { return }

        currentOptions = options
        frameHandler = onFrame
        isCapturing = true
        consecutiveFailures.removeAll()
        sequences.removeAll()

        let excluded = excludedSet(for: options)
        exclusionGate.configure(
            excluded: excluded,
            covered: [],
            frontmost: initialFrontmostBundleID
        )

        let displayList: [DisplayInfo]
        do {
            displayList = try await backend.displays()
        } catch {
            if sessionID == mySession {
                await stopCapture()
            }
            throw error
        }
        guard sessionID == mySession else { return }

        // Side by side: somebody waits for the first picture of all of them.
        do {
            try await withThrowingTaskGroup(of: Void.self) { group in
                for display in displayList {
                    group.addTask {
                        try await self.startStreamForDisplay(
                            display, options: options, excluded: excluded, session: mySession
                        )
                    }
                }
                try await group.waitForAll()
            }
        } catch {
            // Roll back every stream already started in this session when any display fails.
            if sessionID == mySession {
                await stopCapture()
            }
            throw error
        }
    }

    public func stopCapture() async {
        sessionID += 1
        isCapturing = false
        currentOptions = nil
        frameHandler = nil
        consecutiveFailures.removeAll()
        sequences.removeAll()
        exclusionGate.reset()
        await tearDownActiveStreams()
    }

    public func updateExcludedApps(_ excludedApps: [String]) async {
        guard isCapturing, var options = currentOptions else { return }
        options.excludedApps = excludedApps
        currentOptions = options
        let excluded = excludedSet(for: options)
        exclusionGate.setExcluded(excluded)
        await refreshFilters(session: sessionID)
    }

    public func handleAppLaunched(bundleID: String?) async {
        guard isCapturing, let options = currentOptions else { return }
        let excluded = excludedSet(for: options)
        let guardState = CaptureExclusionGuard(excludedBundleIDs: excluded)
        guard guardState.shouldRefreshFilter(forBundleID: bundleID) else { return }
        await refreshFilters(session: sessionID)
    }

    public func handleAppActivated(bundleID: String?) async {
        exclusionGate.setFrontmost(bundleID)
        guard isCapturing, let options = currentOptions else { return }
        let excluded = excludedSet(for: options)
        let guardState = CaptureExclusionGuard(excludedBundleIDs: excluded)
        guard guardState.shouldRefreshFilter(forBundleID: bundleID) else { return }
        await refreshFilters(session: sessionID)
    }

    public func handleAppUnhidden(bundleID: String?) async {
        guard isCapturing, let options = currentOptions else { return }
        let excluded = excludedSet(for: options)
        let guardState = CaptureExclusionGuard(excludedBundleIDs: excluded)
        guard guardState.shouldRefreshFilter(forBundleID: bundleID) else { return }
        await refreshFilters(session: sessionID)
    }

    public func handleDisplaysChanged() async {
        guard isCapturing, let options = currentOptions else { return }
        let mySession = sessionID
        guard let latestDisplays = try? await backend.displays() else { return }
        guard sessionID == mySession, isCapturing else { return }

        let latestById = Dictionary(uniqueKeysWithValues: latestDisplays.map { ($0.id, $0) })
        let excluded = excludedSet(for: options)

        // Stop streams for disconnected displays.
        for (id, active) in activeStreams where latestById[id] == nil {
            restartTasks.removeValue(forKey: id)?.cancel()
            activeStreams.removeValue(forKey: id)?.door.close()
            sequences.removeValue(forKey: id)
            consecutiveFailures.removeValue(forKey: id)
            await active.handle.stop()
            guard sessionID == mySession, isCapturing else { return }
        }
        recomputeGateCoverage()

        // Start streams for newly added displays or restart streams whose geometry/scale changed.
        for display in latestDisplays {
            guard sessionID == mySession, isCapturing else { return }
            if let existing = activeStreams[display.id] {
                if existing.display.bounds != display.bounds || existing.display.scale != display.scale {
                    restartTasks.removeValue(forKey: display.id)?.cancel()
                    activeStreams.removeValue(forKey: display.id)?.door.close()
                    await existing.handle.stop()
                    guard sessionID == mySession, isCapturing else { return }
                    try? await startStreamForDisplay(display, options: options, excluded: excluded, session: mySession)
                }
            } else {
                try? await startStreamForDisplay(display, options: options, excluded: excluded, session: mySession)
            }
        }
    }

    public var activeDisplayIDs: Set<DisplayId> {
        Set(activeStreams.keys)
    }

    public var currentExclusionGuard: CaptureExclusionGuard {
        exclusionGate.snapshot()
    }

    // MARK: - Internals

    private func tearDownActiveStreams() async {
        for task in restartTasks.values {
            task.cancel()
        }
        restartTasks.removeAll()
        let handles = activeStreams.values.map(\.handle)
        activeStreams.values.forEach { $0.door.close() }
        activeStreams.removeAll()
        await withTaskGroup(of: Void.self) { group in
            for handle in handles {
                group.addTask { await handle.stop() }
            }
        }
    }

    private func excludedSet(for options: CaptureOptions) -> Set<String> {
        var set = Set(options.excludedApps)
        if !ownBundleID.isEmpty {
            set.insert(ownBundleID)
        }
        return set
    }

    private func refreshFilters(session mySession: UInt64) async {
        guard sessionID == mySession, isCapturing, let options = currentOptions else { return }
        let excluded = excludedSet(for: options)
        let snapshot = Array(activeStreams.values)

        for active in snapshot {
            guard sessionID == mySession, isCapturing else { return }
            if let covered = try? await backend.updateFilter(
                stream: active.handle,
                display: active.display,
                excludedBundleIDs: excluded
            ) {
                guard sessionID == mySession, isCapturing else { return }
                if var current = activeStreams[active.display.id], current.token == active.token {
                    current.coveredExcluded = covered
                    activeStreams[active.display.id] = current
                    recomputeGateCoverage()
                }
            }
        }
    }

    private func startStreamForDisplay(
        _ display: DisplayInfo,
        options: CaptureOptions,
        excluded: Set<String>,
        session mySession: UInt64
    ) async throws {
        guard sessionID == mySession, isCapturing else { return }
        let sink = frameHandler
        let gate = exclusionGate
        let counter = sequences[display.id] ?? {
            let created = SequenceCounter()
            sequences[display.id] = created
            return created
        }()
        nextStreamToken += 1
        let token = nextStreamToken
        let door = FrameDoor { frame in
            guard gate.shouldDeliverFrame() else { return }
            sink?(frame.numbered(counter.next()))
        }

        let started = try await backend.startStream(
            for: display,
            options: options,
            excludedBundleIDs: excluded,
            onFrame: { door.take($0) },
            onStoppedWithError: { [weak self] _ in
                Task { [weak self] in
                    await self?.handleStreamStoppedWithError(
                        displayID: display.id,
                        token: token,
                        session: mySession
                    )
                }
            }
        )

        // Check session number after `await`: if stopped or superseded while starting, stop immediately.
        guard sessionID == mySession, isCapturing else {
            await started.handle.stop()
            return
        }

        if let replaced = activeStreams[display.id] {
            replaced.door.close()
            await replaced.handle.stop()
            guard sessionID == mySession, isCapturing else {
                await started.handle.stop()
                return
            }
        }

        activeStreams[display.id] = ActiveStream(
            token: token,
            display: display,
            handle: started.handle,
            door: door,
            coveredExcluded: started.coveredExcludedBundleIDs
        )
        consecutiveFailures[display.id] = 0
        recomputeGateCoverage()
        door.open()
    }

    private func handleStreamStoppedWithError(displayID: DisplayId, token: UInt64, session mySession: UInt64) {
        guard sessionID == mySession, isCapturing else { return }
        if let current = activeStreams[displayID] {
            guard current.token == token else { return }
            current.door.close()
            activeStreams.removeValue(forKey: displayID)
            recomputeGateCoverage()
        }

        restartTasks[displayID]?.cancel()
        let attempt = consecutiveFailures[displayID, default: 0]
        consecutiveFailures[displayID] = attempt + 1
        let delayIndex = min(attempt, restartBackoffNanoseconds.count - 1)
        let delayNs = restartBackoffNanoseconds[delayIndex]

        restartTasks[displayID] = Task { [weak self] in
            if delayNs > 0 {
                try? await Task.sleep(nanoseconds: delayNs)
            }
            guard !Task.isCancelled else { return }
            await self?.performStreamRestart(displayID: displayID, session: mySession)
        }
    }

    private func performStreamRestart(displayID: DisplayId, session mySession: UInt64) async {
        restartTasks.removeValue(forKey: displayID)
        guard sessionID == mySession, isCapturing, let options = currentOptions else { return }

        guard let latestDisplays = try? await backend.displays() else {
            scheduleRetryIfStillOpen(displayID: displayID, session: mySession)
            return
        }
        guard sessionID == mySession, isCapturing else { return }
        guard let display = latestDisplays.first(where: { $0.id == displayID }) else {
            // Display was disconnected; nothing to restart.
            consecutiveFailures.removeValue(forKey: displayID)
            return
        }

        let excluded = excludedSet(for: options)
        do {
            try await startStreamForDisplay(display, options: options, excluded: excluded, session: mySession)
        } catch {
            scheduleRetryIfStillOpen(displayID: displayID, session: mySession)
        }
    }

    private func scheduleRetryIfStillOpen(displayID: DisplayId, session mySession: UInt64) {
        guard sessionID == mySession, isCapturing else { return }
        let attempt = consecutiveFailures[displayID, default: 0]
        consecutiveFailures[displayID] = attempt + 1
        let delayIndex = min(attempt, restartBackoffNanoseconds.count - 1)
        let delayNs = restartBackoffNanoseconds[delayIndex]
        restartTasks[displayID] = Task { [weak self] in
            if delayNs > 0 {
                try? await Task.sleep(nanoseconds: delayNs)
            }
            guard !Task.isCancelled else { return }
            await self?.performStreamRestart(displayID: displayID, session: mySession)
        }
    }

    private func recomputeGateCoverage() {
        // An excluded app is only considered safely covered when EVERY active stream filter covers it.
        guard let first = activeStreams.values.first else {
            exclusionGate.setCovered([])
            return
        }
        var intersection = first.coveredExcluded
        for stream in activeStreams.values.dropFirst() {
            intersection.formIntersection(stream.coveredExcluded)
        }
        exclusionGate.setCovered(intersection)
    }
}

private final class ExclusionGate: @unchecked Sendable {
    private let lock = NSLock()
    private var state = CaptureExclusionGuard()

    func configure(excluded: Set<String>, covered: Set<String>, frontmost: String?) {
        lock.withLock {
            state.excludedBundleIDs = excluded
            state.filterCoveredBundleIDs = covered
            if let frontmost {
                state.frontmostBundleID = frontmost
            }
        }
    }

    func setExcluded(_ excluded: Set<String>) {
        lock.withLock { state.excludedBundleIDs = excluded }
    }

    func setCovered(_ covered: Set<String>) {
        lock.withLock { state.filterCoveredBundleIDs = covered }
    }

    func setFrontmost(_ frontmost: String?) {
        lock.withLock { state.frontmostBundleID = frontmost }
    }

    func reset() {
        lock.withLock {
            state.excludedBundleIDs.removeAll()
            state.filterCoveredBundleIDs.removeAll()
        }
    }

    func shouldDeliverFrame() -> Bool {
        lock.withLock { state.shouldDeliverFrame() }
    }

    func snapshot() -> CaptureExclusionGuard {
        lock.withLock { state }
    }
}

/// What a stream sends gets out only between `open` and `close`. A picture from after the stop would
/// pass for one of now in the next recording.
private final class FrameDoor: @unchecked Sendable {
    private enum State {
        /// The first picture may come before the start returns, and on a still screen no other follows.
        case waiting(CapturedFrame?)
        case open
        case closed
    }

    private let lock = NSLock()
    private var state = State.waiting(nil)
    private let deliver: @Sendable (CapturedFrame) -> Void

    init(deliver: @escaping @Sendable (CapturedFrame) -> Void) {
        self.deliver = deliver
    }

    func take(_ frame: CapturedFrame) {
        // Delivered under the lock, so that nothing is on its way any more once `close` returns.
        lock.withLock {
            switch state {
            case .waiting: state = .waiting(frame)
            case .open: deliver(frame)
            case .closed: break
            }
        }
    }

    func open() {
        lock.withLock {
            guard case .waiting(let first) = state else { return }
            state = .open
            first.map(deliver)
        }
    }

    func close() {
        lock.withLock { state = .closed }
    }
}

private extension CapturedFrame {
    func numbered(_ seq: UInt64) -> CapturedFrame {
        CapturedFrame(
            display: display, seq: seq, width: width, height: height, stride: stride, pixels: pixels, cursor: cursor
        )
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

/// What ScreenCaptureKit knows of displays and applications. Asking takes a tenth of a second, so
/// the answer is kept for as long as it is certainly still right.
private actor ShareableContents {
    /// The answer never changes, ScreenCaptureKit just does not say so.
    struct Answer: @unchecked Sendable {
        let content: SCShareableContent
    }

    private struct Known {
        let answer: Answer
        /// The excluded applications that ran, and how the displays were laid out.
        let excluded: Set<pid_t>
        let layout: [CGRect]
    }

    private var known: Known?
    private var asking: (excluded: Set<pid_t>, layout: [CGRect], task: Task<Answer, Error>)?

    func forget() {
        known = nil
        asking = nil
    }

    func answer(excluding bundleIDs: Set<String>) async throws -> Answer {
        // An excluded application that was started meanwhile is not in the old answer, and
        // ScreenCaptureKit would show it.
        let excluded = Set(NSWorkspace.shared.runningApplications.filter { app in
            app.bundleIdentifier.map(bundleIDs.contains) ?? false
        }.map(\.processIdentifier))
        var ids = [CGDirectDisplayID](repeating: 0, count: 16)
        var count: UInt32 = 0
        CGGetActiveDisplayList(16, &ids, &count)
        let layout = ids.prefix(Int(count)).map(CGDisplayBounds)

        if let known, known.excluded == excluded, known.layout == layout {
            return known.answer
        }
        // The streams of all displays start side by side and need the same answer.
        let task: Task<Answer, Error>
        if let asking, asking.excluded == excluded, asking.layout == layout {
            task = asking.task
        } else {
            // `onScreenWindowsOnly: false`, or minimised and hidden applications would be missing.
            task = Task {
                Answer(content: try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: false))
            }
            asking = (excluded, layout, task)
        }
        defer { asking = nil }
        let answer = try await task.value
        // An application is listed only once it has a window. As long as one that must not be in a
        // picture is missing, FreeSky itself or an excluded one, the next answer may be another.
        let listed = Set(answer.content.applications.map(\.processID))
        if listed.contains(ProcessInfo.processInfo.processIdentifier), excluded.isSubset(of: listed) {
            known = Known(answer: answer, excluded: excluded, layout: layout)
        }
        return answer
    }
}

/// Real ScreenCaptureKit backend (macOS 14+). Compiled here; not executed in unit tests.
public final class SystemScreenCaptureBackend: CaptureBackend, @unchecked Sendable {
    private final class StreamBox: NSObject, DisplayStreamHandle, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
        let displayID: DisplayId
        private let lock = NSLock()
        private var _stream: SCStream?
        private var stoppedIntentionally = false
        private var excludedBundleIDs: Set<String>
        private var leftOut: Set<pid_t>
        /// Processes that turned out not to be excluded ones.
        private var harmless: Set<pid_t> = []
        let queue: DispatchQueue
        let onFrame: @Sendable (CapturedFrame) -> Void
        let onStoppedWithError: @Sendable (Error) -> Void

        init(
            displayID: DisplayId,
            queue: DispatchQueue,
            excludedBundleIDs: Set<String>,
            leftOut: Set<pid_t>,
            onFrame: @escaping @Sendable (CapturedFrame) -> Void,
            onStoppedWithError: @escaping @Sendable (Error) -> Void
        ) {
            self.excludedBundleIDs = excludedBundleIDs
            self.leftOut = leftOut
            self.displayID = displayID
            self.queue = queue
            self.onFrame = onFrame
            self.onStoppedWithError = onStoppedWithError
        }

        func attach(stream: SCStream) {
            lock.withLock { _stream = stream }
        }

        var stream: SCStream? {
            lock.withLock { _stream }
        }

        var leftOutNow: Set<pid_t> {
            lock.withLock { leftOut }
        }

        func exclude(_ bundleIDs: Set<String>, leftOut: Set<pid_t>) {
            lock.withLock {
                excludedBundleIDs = bundleIDs
                self.leftOut = leftOut
                harmless = []
            }
        }

        /// An excluded application can be started at any time, and the filter knows only those that
        /// had a window when it was made. So who has a window now is asked after every picture.
        func showsExcluded() -> Bool {
            let windows = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as? [[String: Any]]
            let owners = Set((windows ?? []).compactMap { $0[kCGWindowOwnerPID as String] as? pid_t })
            return lock.withLock {
                for owner in owners.subtracting(leftOut).subtracting(harmless) {
                    let bundleID = NSRunningApplication(processIdentifier: owner)?.bundleIdentifier
                    if bundleID.map(excludedBundleIDs.contains) ?? false { return true }
                    harmless.insert(owner)
                }
                return false
            }
        }

        /// Ends the stream as if it had failed, and a new one with a new filter follows.
        func giveUp() {
            let isFirst = lock.withLock {
                defer { stoppedIntentionally = true }
                return !stoppedIntentionally
            }
            guard isFirst else { return }
            Task {
                await stop()
                onStoppedWithError(PlatformError.failed(message: "An excluded application has opened a window."))
            }
        }

        func stop() async {
            let activeStream = lock.withLock { () -> SCStream? in
                stoppedIntentionally = true
                return _stream
            }
            if let activeStream {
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
            guard !lock.withLock({ stoppedIntentionally }) else { return }
            guard !showsExcluded() else { return giveUp() }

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
            let intentional = lock.withLock { stoppedIntentionally }
            guard !intentional else { return }
            onStoppedWithError(error)
        }
    }

    private let contents = ShareableContents()

    public init() {}

    /// Asked for with every picture, so not from ScreenCaptureKit, which takes a tenth of a second.
    public func displays() async throws -> [DisplayInfo] {
        guard CGPreflightScreenCaptureAccess() else {
            throw PlatformError.permissionDenied(permission: .screenCapture)
        }
        var count: UInt32 = 0
        CGGetActiveDisplayList(0, nil, &count)
        var ids = [CGDirectDisplayID](repeating: 0, count: Int(count))
        CGGetActiveDisplayList(count, &ids, &count)
        let awake = ids.prefix(Int(count)).filter { CGDisplayIsAsleep($0) == 0 }
        // ScreenCaptureKit would start, say that all is well, and never send a picture.
        guard !awake.isEmpty else {
            throw PlatformError.failed(message: "No display is on.")
        }

        let mainID = CGMainDisplayID()
        let screenMeta = await MainActor.run { Self.screenMetadataByDisplayID() }
        return awake.map { id in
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
        onFrame: @escaping @Sendable (CapturedFrame) -> Void,
        onStoppedWithError: @escaping @Sendable (Error) -> Void
    ) async throws -> StartedDisplayStream {
        guard CGPreflightScreenCaptureAccess() else {
            throw PlatformError.permissionDenied(permission: .screenCapture)
        }
        let (filter, leftOut, covered) = try await makeFilter(for: display, excluding: excludedBundleIDs)
        let config = SCStreamConfiguration()
        config.pixelFormat = kCVPixelFormatType_32BGRA
        config.width = max(1, Int((display.bounds.w * display.scale).rounded()))
        config.height = max(1, Int((display.bounds.h * display.scale).rounded()))
        let whole = CGDisplayBounds(display.id)
        let all = Rect(x: whole.origin.x, y: whole.origin.y, w: whole.size.width, h: whole.size.height)
        // Of the agent's own display only a part is asked for, and the picture must be of just that.
        if let part = CaptureGeometry.sourceRect(of: display.bounds, on: all) {
            config.sourceRect = part
        }
        config.minimumFrameInterval = CMTime(value: 1, timescale: CMTimeScale(max(1, options.maxFps)))
        // The owner's pointer says nothing about where the agent is, if the agent has its own.
        config.showsCursor = WindowServer.shared == nil
        config.queueDepth = 2

        let queue = DispatchQueue(label: "io.github.freesky.capture.\(display.id)", qos: .userInitiated)
        let box = StreamBox(
            displayID: display.id,
            queue: queue,
            excludedBundleIDs: excludedBundleIDs,
            leftOut: leftOut,
            onFrame: onFrame,
            onStoppedWithError: onStoppedWithError
        )
        let stream = SCStream(filter: filter, configuration: config, delegate: box)
        box.attach(stream: stream)
        try stream.addStreamOutput(box, type: .screen, sampleHandlerQueue: queue)
        try await stream.startCapture()
        return StartedDisplayStream(handle: box, coveredExcludedBundleIDs: covered)
    }

    public func updateFilter(
        stream: any DisplayStreamHandle,
        display: DisplayInfo,
        excludedBundleIDs: Set<String>
    ) async throws -> Set<String> {
        guard let box = stream as? StreamBox, let activeStream = box.stream else { return [] }
        let (filter, leftOut, covered) = try await makeFilter(for: display, excluding: excludedBundleIDs)
        try await activeStream.updateContentFilter(filter)
        // With a window already open, pictures of it may still be on their way.
        box.exclude(excludedBundleIDs, leftOut: box.leftOutNow)
        if box.showsExcluded() { box.giveUp() }
        box.exclude(excludedBundleIDs, leftOut: leftOut)
        return covered
    }

    /// Everything on the display but the excluded applications, and which of those it knows.
    private func makeFilter(
        for display: DisplayInfo,
        excluding bundleIDs: Set<String>
    ) async throws -> (SCContentFilter, Set<pid_t>, Set<String>) {
        let content = try await contents.answer(excluding: bundleIDs).content
        guard let scDisplay = content.displays.first(where: { $0.displayID == display.id }) else {
            await contents.forget()
            throw PlatformError.failed(message: "Display \(display.id) is no longer connected.")
        }
        let ownPID = ProcessInfo.processInfo.processIdentifier
        let excludedApps = content.applications.filter { app in
            app.processID == ownPID || bundleIDs.contains(app.bundleIdentifier)
        }
        let covered = Set(excludedApps.map(\.bundleIdentifier).filter { !$0.isEmpty })
        let filter = SCContentFilter(display: scDisplay, excludingApplications: excludedApps, exceptingWindows: [])
        return (filter, Set(excludedApps.map(\.processID)), covered)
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

/// Observes application launches, activations, unhides, and display changes to keep
/// `ScreenCaptureManager` filters and frontmost exclusion state current.
@MainActor
public final class SystemCaptureEnvironmentObserver {
    private let manager: ScreenCaptureManager
    private var workspaceObservers: [NSObjectProtocol] = []
    private var displayObserver: NSObjectProtocol?

    public init(manager: ScreenCaptureManager) {
        self.manager = manager
    }

    public func start() {
        guard workspaceObservers.isEmpty else { return }
        let manager = self.manager
        let wsCenter = NSWorkspace.shared.notificationCenter

        let initialFrontmost = NSWorkspace.shared.frontmostApplication?.bundleIdentifier
        Task {
            await manager.handleAppActivated(bundleID: initialFrontmost)
        }

        workspaceObservers.append(
            wsCenter.addObserver(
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
        )

        workspaceObservers.append(
            wsCenter.addObserver(
                forName: NSWorkspace.didActivateApplicationNotification,
                object: nil,
                queue: .main
            ) { notification in
                let app = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
                let bundleID = app?.bundleIdentifier
                Task {
                    await manager.handleAppActivated(bundleID: bundleID)
                }
            }
        )

        workspaceObservers.append(
            wsCenter.addObserver(
                forName: NSWorkspace.didUnhideApplicationNotification,
                object: nil,
                queue: .main
            ) { notification in
                let app = notification.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication
                let bundleID = app?.bundleIdentifier
                Task {
                    await manager.handleAppUnhidden(bundleID: bundleID)
                }
            }
        )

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
        let wsCenter = NSWorkspace.shared.notificationCenter
        for token in workspaceObservers {
            wsCenter.removeObserver(token)
        }
        workspaceObservers.removeAll()
        if let displayObserver {
            NotificationCenter.default.removeObserver(displayObserver)
            self.displayObserver = nil
        }
    }
}
