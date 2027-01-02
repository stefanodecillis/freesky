import CFreeSky
import CoreGraphics
import Foundation

/// Function table mirroring every C symbol declared in `crates/freesky-ffi/include/freesky.h`.
/// All references to the `freesky_*` C functions live exclusively in this file.
public struct FreeSkyCInterface: Sendable {
    /// Folder of the settings, capabilities, version of the app or NULL, callbacks.
    public typealias StartFn = @convention(c) (
        UnsafePointer<CChar>?, UnsafePointer<CChar>?, UnsafePointer<CChar>?, FreeSkyHost
    ) -> OpaquePointer?
    public typealias ShutdownFn = @convention(c) (OpaquePointer?) -> Void
    public typealias SendFn = @convention(c) (OpaquePointer?, UnsafePointer<CChar>?) -> Bool
    public typealias ReplyFn = @convention(c) (OpaquePointer?, UInt64, UnsafePointer<CChar>?) -> Void
    public typealias EmergencyStopFn = @convention(c) (OpaquePointer?) -> Void
    public typealias PushFrameFn = @convention(c) (
        OpaquePointer?,
        UInt32,
        UInt64,
        UInt32,
        UInt32,
        UInt32,
        UnsafePointer<UInt8>?,
        Int,
        Double,
        Double
    ) -> Void
    public typealias PushAudioFn = @convention(c) (OpaquePointer?, UnsafePointer<Int16>?, Int) -> Void
    public typealias HumanActivityFn = @convention(c) (OpaquePointer?, Int32) -> Void

    public let start: StartFn
    public let shutdown: ShutdownFn
    public let send: SendFn
    public let reply: ReplyFn
    public let emergencyStop: EmergencyStopFn
    public let pushFrame: PushFrameFn
    public let pushAudio: PushAudioFn
    public let humanActivity: HumanActivityFn

    public init(
        start: @escaping StartFn,
        shutdown: @escaping ShutdownFn,
        send: @escaping SendFn,
        reply: @escaping ReplyFn,
        emergencyStop: @escaping EmergencyStopFn,
        pushFrame: @escaping PushFrameFn,
        pushAudio: @escaping PushAudioFn,
        humanActivity: @escaping HumanActivityFn
    ) {
        self.start = start
        self.shutdown = shutdown
        self.send = send
        self.reply = reply
        self.emergencyStop = emergencyStop
        self.pushFrame = pushFrame
        self.pushAudio = pushAudio
        self.humanActivity = humanActivity
    }

    #if FREESKY_LINK_CORE
    public static let linked = FreeSkyCInterface(
        start: freesky_start,
        shutdown: freesky_shutdown,
        send: freesky_send,
        reply: freesky_reply,
        emergencyStop: freesky_emergency_stop,
        pushFrame: freesky_push_frame,
        pushAudio: freesky_push_audio,
        humanActivity: freesky_human_activity
    )
    #endif
}

/// The pictures of `freesky-motion`. They need no core that runs, only one that is linked.
public enum MotionPictures {
    public static let columns = Int(FREESKY_MOTION_COLUMNS)
    public static let rows = Int(FREESKY_MOTION_ROWS)
    public static let framesPerSecond = Double(FREESKY_MOTION_FRAMES_PER_SECOND)

    /// All of them on one sheet, along the rows from the top. Takes a good part of a second, so not on
    /// the main thread. Nil in a build without the core.
    public static func sheet(_ animation: WorkingAnimation, size: Int) -> CGImage? {
        #if FREESKY_LINK_CORE
        let (width, height) = (columns * size, rows * size)
        var pixels = Data(count: width * height * 4)
        let isDrawn = pixels.withUnsafeMutableBytes { bytes in
            freesky_motion_sheet(
                animation.rawValue, UInt32(size), bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count
            )
        }
        guard isDrawn, let provider = CGDataProvider(data: pixels as CFData),
              let colors = CGColorSpace(name: CGColorSpace.sRGB)
        else { return nil }
        return CGImage(
            width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: width * 4,
            space: colors, bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
            provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent
        )
        #else
        return nil
        #endif
    }
}

public enum NativeCoreError: Error, Equatable, Sendable {
    case failedToStart
}

/// Routes host requests so stateful capture and audio operations execute strictly in the order
/// sent by the core while read-only lookups such as `element_at` run concurrently without waiting.
public enum HostRequestLane: Equatable, Sendable {
    case capture
    case audio
    case concurrent

    public static func lane(for request: HostRequest) -> HostRequestLane {
        switch request {
        // Going inside an application and leaving it come between a stop and a start, and must stay there.
        case .startCapture, .stopCapture, .workInside, .leaveApp:
            return .capture
        case .startInput, .stopInput, .stopPlayback:
            return .audio
        case .displays, .permission, .requestPermission,
             .activeWindow, .windowAt, .elementAt, .focusedElement, .elements, .inSight,
             .openApp, .defaultBrowser, .getSecret, .setSecret, .deleteSecret,
             // Not after the audio requests: one that hangs is what this is to find out about.
             .held:
            return .concurrent
        }
    }
}

/// Strictly FIFO serial queue accepting async work synchronously from C callbacks so a later
/// `stop_*` request can never overtake an earlier `start_*` request.
public final class SerialRequestQueue: @unchecked Sendable {
    private let continuation: AsyncStream<@Sendable () async -> Void>.Continuation
    private let workerTask: Task<Void, Never>

    public init(priority: TaskPriority = .userInitiated) {
        var streamContinuation: AsyncStream<@Sendable () async -> Void>.Continuation!
        let stream = AsyncStream<@Sendable () async -> Void> { cont in
            streamContinuation = cont
        }
        self.continuation = streamContinuation
        self.workerTask = Task.detached(priority: priority) {
            for await work in stream {
                await work()
            }
        }
    }

    public func enqueue(_ work: @escaping @Sendable () async -> Void) {
        continuation.yield(work)
    }

    public func finish() {
        continuation.finish()
    }
}

/// Thread-safe reader/writer lock wrapper so concurrent calls (including `emergencyStop`
/// from the event tap thread and `reply` during shutdown) do not block each other.
private final class RWLock: @unchecked Sendable {
    private var lock = pthread_rwlock_t()

    init() {
        pthread_rwlock_init(&lock, nil)
    }

    deinit {
        pthread_rwlock_destroy(&lock)
    }

    func withReadLock<T>(_ body: () -> T) -> T {
        pthread_rwlock_rdlock(&lock)
        defer { pthread_rwlock_unlock(&lock) }
        return body()
    }

    func withWriteLock<T>(_ body: () -> T) -> T {
        pthread_rwlock_wrlock(&lock)
        defer { pthread_rwlock_unlock(&lock) }
        return body()
    }
}

/// Bridges the Swift shell to `libfreesky_ffi` using `FreeSkyHost` C callbacks.
public final class NativeCore: FreeSkyCore, @unchecked Sendable {
    private final class CallbackContext: @unchecked Sendable {
        let host: any HostPlatformBridge
        let continuation: AsyncStream<Event>.Continuation
        let replyHandler: @Sendable (UInt64, HostReplyPayload) -> Void
        let onEventDecodeFailure: (@Sendable (String) -> Void)?
        let captureQueue = SerialRequestQueue(priority: .userInitiated)
        let audioQueue = SerialRequestQueue(priority: .userInitiated)

        init(
            host: any HostPlatformBridge,
            continuation: AsyncStream<Event>.Continuation,
            replyHandler: @escaping @Sendable (UInt64, HostReplyPayload) -> Void,
            onEventDecodeFailure: (@Sendable (String) -> Void)?
        ) {
            self.host = host
            self.continuation = continuation
            self.replyHandler = replyHandler
            self.onEventDecodeFailure = onEventDecodeFailure
        }

        func finishQueues() {
            captureQueue.finish()
            audioQueue.finish()
        }
    }

    private final class HandleState: @unchecked Sendable {
        let rwLock = RWLock()
        let pendingLock = NSLock()
        var handle: OpaquePointer?
        var isStarting = true
        var pendingReplies: [(UInt64, HostReplyPayload)] = []
    }

    public let events: AsyncStream<Event>

    private let interface: FreeSkyCInterface
    private let state = HandleState()
    private let continuation: AsyncStream<Event>.Continuation
    private let retainedContext: Unmanaged<CallbackContext>
    private let shutdownLock = NSLock()
    private var didShutdown = false

    public init(
        configDir: String,
        capabilities: Capabilities,
        version: String? = nil,
        host: any HostPlatformBridge,
        interface: FreeSkyCInterface,
        onEventDecodeFailure: (@Sendable (String) -> Void)? = nil
    ) throws {
        var streamContinuation: AsyncStream<Event>.Continuation!
        let stream = AsyncStream<Event> { continuation in
            streamContinuation = continuation
        }
        self.events = stream
        self.continuation = streamContinuation
        self.interface = interface

        let stateBox = self.state
        let cInterface = interface
        let replyHandler: @Sendable (UInt64, HostReplyPayload) -> Void = { id, payload in
            let deferred: Bool = stateBox.pendingLock.withLock {
                if stateBox.isStarting {
                    stateBox.pendingReplies.append((id, payload))
                    return true
                }
                return false
            }
            if deferred {
                return
            }
            stateBox.rwLock.withReadLock {
                guard let handle = stateBox.handle else { return }
                payload.json.withCString { cString in
                    cInterface.reply(handle, id, cString)
                }
            }
        }

        let context = CallbackContext(
            host: host,
            continuation: streamContinuation,
            replyHandler: replyHandler,
            onEventDecodeFailure: onEventDecodeFailure
        )
        let retained = Unmanaged.passRetained(context)
        self.retainedContext = retained

        let hostCallbacks = FreeSkyHost(
            context: retained.toOpaque(),
            event: NativeCore.onEvent,
            request: NativeCore.onRequest,
            input: NativeCore.onInput,
            release_all: NativeCore.onReleaseAll,
            play: NativeCore.onPlay
        )

        let capabilitiesJSON = FreeSkyJSON.encodeString(capabilities)
        let startedHandle: OpaquePointer? = configDir.withCString { dirPtr in
            capabilitiesJSON.withCString { capPtr in
                guard let version else { return interface.start(dirPtr, capPtr, nil, hostCallbacks) }
                return version.withCString { interface.start(dirPtr, capPtr, $0, hostCallbacks) }
            }
        }

        guard let startedHandle else {
            stateBox.pendingLock.withLock {
                stateBox.isStarting = false
                stateBox.pendingReplies.removeAll()
            }
            context.finishQueues()
            streamContinuation.finish()
            retained.release()
            throw NativeCoreError.failedToStart
        }

        let queuedReplies: [(UInt64, HostReplyPayload)] = stateBox.rwLock.withWriteLock {
            stateBox.handle = startedHandle
            return stateBox.pendingLock.withLock {
                stateBox.isStarting = false
                let queued = stateBox.pendingReplies
                stateBox.pendingReplies.removeAll()
                return queued
            }
        }

        for (id, payload) in queuedReplies {
            replyHandler(id, payload)
        }
    }

    #if FREESKY_LINK_CORE
    /// `version`: only from the app that people use, see `AppVersion.told`. Without it no usage data is sent.
    public convenience init(
        configDir: String,
        capabilities: Capabilities = .currentMacOS(),
        version: String? = nil,
        host: any HostPlatformBridge
    ) throws {
        try self.init(
            configDir: configDir,
            capabilities: capabilities,
            version: version,
            host: host,
            interface: .linked
        )
    }
    #endif

    deinit {
        shutdown()
    }

    @discardableResult
    public func send(_ command: Command) -> Bool {
        if let line = command.logLine { Log.session.notice("> \(line, privacy: .public)") }
        if command == .stop || command == .pause { interruptInput() }
        let json = FreeSkyJSON.encodeString(command)
        return state.rwLock.withReadLock {
            guard let handle = state.handle else { return false }
            return json.withCString { cString in
                interface.send(handle, cString)
            }
        }
    }

    /// Before the core hears of a stop: it waits for the event that is being posted.
    private func interruptInput() {
        state.rwLock.withReadLock {
            guard state.handle != nil else { return }
            retainedContext.takeUnretainedValue().host.interruptInput()
        }
    }

    public func emergencyStop() {
        interruptInput()
        state.rwLock.withReadLock {
            guard let handle = state.handle else { return }
            interface.emergencyStop(handle)
        }
    }

    public func pushFrame(_ frame: CapturedFrame) {
        let cursorX = frame.cursor?.x ?? .nan
        let cursorY = frame.cursor?.y ?? .nan
        state.rwLock.withReadLock {
            guard let handle = state.handle else { return }
            frame.pixels.withUnsafeBytes { rawBuffer in
                guard let base = rawBuffer.bindMemory(to: UInt8.self).baseAddress else { return }
                interface.pushFrame(
                    handle,
                    frame.display,
                    frame.seq,
                    frame.width,
                    frame.height,
                    frame.stride,
                    base,
                    frame.pixels.count,
                    cursorX,
                    cursorY
                )
            }
        }
    }

    public func pushAudio(_ samples: [Int16]) {
        guard !samples.isEmpty else { return }
        state.rwLock.withReadLock {
            guard let handle = state.handle else { return }
            samples.withUnsafeBufferPointer { buffer in
                guard let base = buffer.baseAddress else { return }
                interface.pushAudio(handle, base, buffer.count)
            }
        }
    }

    public func reportHumanActivity(_ activity: HumanActivity) {
        let rawKind: Int32
        switch activity {
        case .pointer:
            rawKind = Int32(FREESKY_POINTER)
        case .keyboard:
            rawKind = Int32(FREESKY_KEYBOARD)
        case .emergencyStop:
            rawKind = Int32(FREESKY_EMERGENCY_STOP)
            interruptInput()
        }
        state.rwLock.withReadLock {
            guard let handle = state.handle else { return }
            interface.humanActivity(handle, rawKind)
        }
    }

    public func shutdown() {
        let shouldShutdown: Bool = shutdownLock.withLock {
            if didShutdown { return false }
            didShutdown = true
            return true
        }
        guard shouldShutdown else { return }

        // Keep `state.handle` set while `freesky_shutdown` runs (without holding rwLock) so
        // async replies to `stop_capture` / `stop_input` reach the core during shutdown.
        let handleToClose: OpaquePointer? = state.rwLock.withReadLock {
            state.handle
        }
        if let handleToClose {
            interface.shutdown(handleToClose)
        }

        // No callbacks run after `freesky_shutdown` returns, and the Rust handle is never freed.
        state.rwLock.withWriteLock {
            state.handle = nil
        }
        retainedContext.takeUnretainedValue().finishQueues()
        continuation.finish()
        retainedContext.release()
    }

    /// Extracts only the `"type"` discriminator from a JSON event without touching payload fields.
    public static func extractEventType(from json: String) -> String {
        struct TypeTag: Decodable {
            let type: String
        }
        if let tag = try? FreeSkyJSON.decode(TypeTag.self, from: json) {
            return tag.type
        }
        return "<invalid>"
    }

    // MARK: - C Trampolines

    private static let onEvent: @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<CChar>?) -> Void = {
        rawContext, rawJSON in
        guard let rawContext, let rawJSON else { return }
        let context = Unmanaged<CallbackContext>.fromOpaque(rawContext).takeUnretainedValue()
        let json = String(cString: rawJSON)
        #if FREESKY_TESTING
        TestHooks.saw(json)
        #endif
        do {
            let event = try FreeSkyJSON.decode(Event.self, from: json)
            if let line = event.logLine { Log.session.notice("< \(line, privacy: .public)") }
            // The agent has lost the desktop in a way only the core knows of: the owner took over, or said so.
            switch event {
            case .state(.humanControl), .state(.listening), .state(.idle): context.host.interruptInput()
            default: break
            }
            context.continuation.yield(event)
        } catch {
            // Log only the event's `type`, never its content, so secrets/text/transcripts are never logged.
            let eventType = NativeCore.extractEventType(from: json)
            if let handler = context.onEventDecodeFailure {
                handler(eventType)
            } else {
                fputs("FreeSky: failed to decode event of type '\(eventType)'\n", stderr)
                #if DEBUG
                assertionFailure("Failed to decode FreeSky event of type '\(eventType)'")
                #endif
            }
        }
    }

    private static let onRequest: @convention(c) (UnsafeMutableRawPointer?, UInt64, UnsafePointer<CChar>?) -> Void = {
        rawContext, id, rawJSON in
        guard let rawContext, let rawJSON else { return }
        let context = Unmanaged<CallbackContext>.fromOpaque(rawContext).takeUnretainedValue()
        let json = String(cString: rawJSON)
        guard let request = try? FreeSkyJSON.decode(HostRequest.self, from: json) else {
            context.replyHandler(id, .error(.failed(message: "Core sent a malformed host request")))
            return
        }
        let work: @Sendable () async -> Void = {
            let reply = await context.host.handleRequest(request)
            context.replyHandler(id, reply)
        }
        switch HostRequestLane.lane(for: request) {
        case .capture:
            context.captureQueue.enqueue(work)
        case .audio:
            context.audioQueue.enqueue(work)
        case .concurrent:
            Task.detached(priority: .userInitiated) {
                await work()
            }
        }
    }

    private static let onInput: @convention(c) (UnsafeMutableRawPointer?, UnsafePointer<CChar>?) -> Int32 = {
        rawContext, rawJSON in
        guard let rawContext, let rawJSON else { return Int32(FREESKY_INPUT_FAILED) }
        let context = Unmanaged<CallbackContext>.fromOpaque(rawContext).takeUnretainedValue()
        let json = String(cString: rawJSON)
        guard let event = try? FreeSkyJSON.decode(InputEvent.self, from: json) else {
            return Int32(FREESKY_INPUT_FAILED)
        }
        switch context.host.performInput(event) {
        case .ok:
            return Int32(FREESKY_INPUT_OK)
        case .notPermitted:
            return Int32(FREESKY_INPUT_NOT_PERMITTED)
        case .failed:
            return Int32(FREESKY_INPUT_FAILED)
        case .notThere:
            return Int32(FREESKY_INPUT_NOT_THERE)
        case .notFromInside:
            return Int32(FREESKY_INPUT_NOT_FROM_INSIDE)
        }
    }

    private static let onReleaseAll: @convention(c) (UnsafeMutableRawPointer?) -> Void = { rawContext in
        guard let rawContext else { return }
        let context = Unmanaged<CallbackContext>.fromOpaque(rawContext).takeUnretainedValue()
        context.host.releaseAll()
    }

    private static let onPlay: @convention(c) (UnsafeMutableRawPointer?, UInt32, UnsafePointer<Int16>?, Int) -> Void = {
        rawContext, rate, rawSamples, count in
        guard let rawContext, let rawSamples, count > 0 else { return }
        let context = Unmanaged<CallbackContext>.fromOpaque(rawContext).takeUnretainedValue()
        let buffer = Array(UnsafeBufferPointer(start: rawSamples, count: count))
        context.host.playAudio(rate: rate, samples: buffer)
    }
}
