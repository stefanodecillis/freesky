@preconcurrency import AVFoundation
import Foundation

/// Pure mono PCM16 resampler and chunker (20 to 100 ms chunks) for deterministic tests and fallback.
public struct PCM16Resampler: Sendable {
    public let inputRate: Double
    public let outputRate: Double
    public let chunkSamples: Int
    private var buffer: [Int16] = []

    public init(inputRate: Double, outputRate: Double, chunkMilliseconds: Int = 40) {
        self.inputRate = max(1, inputRate)
        self.outputRate = max(1, outputRate)
        let clampedMs = min(100, max(20, chunkMilliseconds))
        self.chunkSamples = max(1, Int((self.outputRate * Double(clampedMs) / 1000.0).rounded()))
    }

    public mutating func append(interleavedFloat32 samples: [Float], channels: Int) -> [[Int16]] {
        let channelCount = max(1, channels)
        let frameCount = samples.count / channelCount
        guard frameCount > 0 else { return [] }

        var mono = [Float](repeating: 0, count: frameCount)
        if channelCount == 1 {
            mono = Array(samples.prefix(frameCount))
        } else {
            let scale = 1.0 / Float(channelCount)
            for frame in 0..<frameCount {
                var sum: Float = 0
                let base = frame * channelCount
                for ch in 0..<channelCount {
                    sum += samples[base + ch]
                }
                mono[frame] = sum * scale
            }
        }

        let resampled = resampleMono(mono)
        buffer.append(contentsOf: resampled)
        return drainChunks()
    }

    public mutating func flush() -> [Int16] {
        let remainder = buffer
        buffer.removeAll(keepingCapacity: true)
        return remainder
    }

    private func resampleMono(_ mono: [Float]) -> [Int16] {
        guard !mono.isEmpty else { return [] }
        if abs(inputRate - outputRate) < 0.001 {
            return mono.map(Self.floatToInt16)
        }
        let ratio = inputRate / outputRate
        let outCount = max(1, Int((Double(mono.count) / ratio).rounded(.down)))
        var out = [Int16](repeating: 0, count: outCount)
        let lastIndex = mono.count - 1
        for i in 0..<outCount {
            let srcPos = Double(i) * ratio
            let idx0 = min(lastIndex, Int(srcPos))
            let idx1 = min(lastIndex, idx0 + 1)
            let frac = Float(srcPos - Double(idx0))
            let sample = mono[idx0] * (1.0 - frac) + mono[idx1] * frac
            out[i] = Self.floatToInt16(sample)
        }
        return out
    }

    private mutating func drainChunks() -> [[Int16]] {
        var chunks: [[Int16]] = []
        while buffer.count >= chunkSamples {
            chunks.append(Array(buffer.prefix(chunkSamples)))
            buffer.removeFirst(chunkSamples)
        }
        return chunks
    }

    public static func floatToInt16(_ value: Float) -> Int16 {
        let clamped = max(-1.0, min(1.0, value))
        if clamped <= -1.0 {
            return Int16.min
        }
        return Int16((clamped * Float(Int16.max)).rounded())
    }
}

public struct PlayerSamplePosition: Equatable, Sendable {
    public let sampleTime: Int64
    public let sampleRate: Double

    public init(sampleTime: Int64, sampleRate: Double) {
        self.sampleTime = sampleTime
        self.sampleRate = sampleRate
    }
}

/// Tracks playback queue duration and computes how many milliseconds were actually heard
/// since playback last started from silence. Records the player's baseline `sampleTime`
/// whenever a new sound starts from silence so multiple replies with pauses between them
/// never count earlier audio or silence as heard.
public struct PlaybackAccounting: Sendable {
    private var sessionStartWallTime: TimeInterval?
    private var sessionStartSampleTime: Int64?
    private var sessionSampleRate: Double?
    private var totalQueuedSeconds: TimeInterval = 0
    private var activeBufferCount: Int = 0
    private var generation: UInt64 = 0

    public init() {}

    @discardableResult
    public mutating func enqueue(
        rate: UInt32,
        sampleCount: Int,
        at now: TimeInterval,
        playerPosition: PlayerSamplePosition? = nil
    ) -> UInt64 {
        guard rate > 0, sampleCount > 0 else { return generation }
        let duration = Double(sampleCount) / Double(rate)

        // Start a fresh silence-to-sound session when no active buffers remain.
        if sessionStartWallTime == nil || activeBufferCount == 0 {
            sessionStartWallTime = now
            sessionStartSampleTime = playerPosition?.sampleTime
            sessionSampleRate = playerPosition?.sampleRate
            totalQueuedSeconds = duration
            activeBufferCount = 1
        } else {
            totalQueuedSeconds += duration
            activeBufferCount += 1
        }
        return generation
    }

    /// Returns `true` when the last queued buffer finished and playback drained back to silence.
    @discardableResult
    public mutating func markBufferFinished(generation completedGeneration: UInt64, at now: TimeInterval) -> Bool {
        guard completedGeneration == generation else { return false }
        if activeBufferCount > 0 {
            activeBufferCount -= 1
        }
        if activeBufferCount == 0 {
            sessionStartWallTime = nil
            sessionStartSampleTime = nil
            sessionSampleRate = nil
            totalQueuedSeconds = 0
            return true
        }
        return false
    }

    public mutating func stop(at now: TimeInterval, playerPosition: PlayerSamplePosition? = nil) -> UInt32 {
        generation += 1
        defer {
            sessionStartWallTime = nil
            sessionStartSampleTime = nil
            sessionSampleRate = nil
            totalQueuedSeconds = 0
            activeBufferCount = 0
        }
        guard let startWall = sessionStartWallTime, totalQueuedSeconds > 0 else {
            return 0
        }

        let elapsedSeconds: TimeInterval
        if let startSample = sessionStartSampleTime,
           let pos = playerPosition,
           pos.sampleRate > 0,
           pos.sampleTime >= startSample {
            elapsedSeconds = Double(pos.sampleTime - startSample) / pos.sampleRate
        } else {
            elapsedSeconds = max(0, now - startWall)
        }

        let heardSeconds = min(totalQueuedSeconds, max(0, elapsedSeconds))
        return UInt32((heardSeconds * 1000.0).rounded())
    }

    public var isPlaying: Bool {
        sessionStartWallTime != nil && activeBufferCount > 0
    }
}

public protocol AudioBackend: AnyObject, Sendable {
    func startInput(rate: UInt32, onSamples: @escaping @Sendable ([Int16]) -> Void) async throws
    func stopInput() async
    func play(rate: UInt32, samples: [Int16]) throws
    func stopPlayback() async -> UInt32
}

public protocol MicrophonePermissionChecking: Sendable {
    func ensureAuthorized() async throws
}

/// Minimal abstraction over `AVAudioEngine` + `AVAudioPlayerNode` so locking, heard-ms accounting,
/// and voice-processing reconfiguration can be unit-tested with fakes.
public protocol AudioEngineDriver: AnyObject, Sendable {
    var isEngineRunning: Bool { get }
    var isPlayerPlaying: Bool { get }
    var isVoiceProcessingEnabled: Bool { get }

    func currentPlayerPosition() -> PlayerSamplePosition?
    func ensurePlayerAttached()
    func reconnectPlayerToMixer()
    func enableVoiceProcessing() throws
    func installInputTap(rate: UInt32, onSamples: @escaping @Sendable ([Int16]) -> Void) throws
    func removeInputTap()
    func startEngine() throws
    func stopEngine()
    func startPlayer()
    func stopPlayer()
    func schedulePlayback(rate: UInt32, samples: [Int16], onFinished: @escaping @Sendable () -> Void) throws
}

/// Coordinates microphone input with voice processing (AEC) and speaker playback without holding
/// the state lock across `playerNode.stop()` callbacks.
public final class AudioController: AudioBackend, @unchecked Sendable {
    private let driver: any AudioEngineDriver
    private let permission: any MicrophonePermissionChecking
    private let clock: @Sendable () -> TimeInterval
    private let stateLock = NSLock()
    /// Serializes engine start/stop/reconfiguration separately from `stateLock` so buffer
    /// completion handlers invoked synchronously during `stopPlayer()` never deadlock.
    private let engineLock = NSLock()

    private var isInputRunning = false
    private var inputGeneration: UInt64 = 0
    private var accounting = PlaybackAccounting()

    public init(
        driver: any AudioEngineDriver,
        permission: any MicrophonePermissionChecking,
        clock: @escaping @Sendable () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }
    ) {
        self.driver = driver
        self.permission = permission
        self.clock = clock
    }

    public func startInput(rate: UInt32, onSamples: @escaping @Sendable ([Int16]) -> Void) async throws {
        let myGeneration = stateLock.withLock { () -> UInt64 in
            inputGeneration += 1
            return inputGeneration
        }

        try await permission.ensureAuthorized()

        try engineLock.withLock {
            // Check generation under lock after the permission await so a stopInput during
            // the prompt prevents the microphone from starting with no session open.
            let stillCurrent = stateLock.withLock { inputGeneration == myGeneration }
            guard stillCurrent else { return }

            let wasInputRunning = stateLock.withLock { isInputRunning }
            if wasInputRunning {
                driver.removeInputTap()
                stateLock.withLock { isInputRunning = false }
            }

            driver.ensurePlayerAttached()

            // Voice processing can only be switched while AVAudioEngine is stopped and changes
            // the graph's formats, so pause playback, stop engine, enable AEC, and reconnect.
            var resumePlaybackAfterSwitch = false
            if !driver.isVoiceProcessingEnabled {
                let wasPlaying = driver.isPlayerPlaying
                let wasRunning = driver.isEngineRunning
                if wasPlaying {
                    resumePlaybackAfterSwitch = true
                    _ = stateLock.withLock {
                        accounting.stop(at: clock(), playerPosition: driver.currentPlayerPosition())
                    }
                    // Release stateLock before stopPlayer so synchronous completion callbacks cannot deadlock.
                    driver.stopPlayer()
                }
                if wasRunning {
                    driver.stopEngine()
                }
                do {
                    try driver.enableVoiceProcessing()
                } catch {
                    throw PlatformError.failed(message: "Could not enable voice processing: \(error.localizedDescription)")
                }
                driver.reconnectPlayerToMixer()
            }

            try driver.installInputTap(rate: rate, onSamples: onSamples)

            if !driver.isEngineRunning {
                do {
                    try driver.startEngine()
                } catch {
                    driver.removeInputTap()
                    throw PlatformError.failed(message: "Could not start audio engine: \(error.localizedDescription)")
                }
            }

            if resumePlaybackAfterSwitch {
                driver.startPlayer()
            }

            stateLock.withLock {
                isInputRunning = true
            }
        }
    }

    public func stopInput() async {
        // Invalidate any startInput suspended on the permission prompt before waiting on engineLock.
        stateLock.withLock {
            inputGeneration += 1
        }

        engineLock.withLock {
            let wasRunning = stateLock.withLock { () -> Bool in
                guard isInputRunning else { return false }
                isInputRunning = false
                return true
            }
            guard wasRunning else { return }
            driver.removeInputTap()

            let stillPlaying = stateLock.withLock { accounting.isPlaying }
            if !stillPlaying && driver.isEngineRunning {
                driver.stopEngine()
            }
        }
    }

    public func play(rate: UInt32, samples: [Int16]) throws {
        guard rate > 0, !samples.isEmpty else { return }
        try engineLock.withLock {
            driver.ensurePlayerAttached()

            if !driver.isEngineRunning {
                do {
                    try driver.startEngine()
                } catch {
                    throw PlatformError.failed(message: "Could not start audio engine: \(error.localizedDescription)")
                }
            }

            if !driver.isPlayerPlaying {
                driver.startPlayer()
            }

            let now = clock()
            let pos = driver.currentPlayerPosition()
            let generation = stateLock.withLock {
                accounting.enqueue(rate: rate, sampleCount: samples.count, at: now, playerPosition: pos)
            }

            try driver.schedulePlayback(rate: rate, samples: samples) { [weak self] in
                guard let self else { return }
                let finishedAt = self.clock()
                self.stateLock.withLock {
                    _ = self.accounting.markBufferFinished(generation: generation, at: finishedAt)
                }
            }
        }
    }

    public func stopPlayback() async -> UInt32 {
        engineLock.withLock {
            let now = clock()
            let pos = driver.currentPlayerPosition()
            // Capture state and advance generation under stateLock, then release BEFORE calling stopPlayer().
            let (heardMs, shouldStopEngine) = stateLock.withLock { () -> (UInt32, Bool) in
                let heard = accounting.stop(at: now, playerPosition: pos)
                return (heard, !isInputRunning)
            }

            driver.stopPlayer()

            if shouldStopEngine && driver.isEngineRunning {
                driver.stopEngine()
            }
            return heardMs
        }
    }
}

public struct SystemMicrophonePermissionChecker: MicrophonePermissionChecking, Sendable {
    public init() {}

    public func ensureAuthorized() async throws {
        switch AVCaptureDevice.authorizationStatus(for: .audio) {
        case .authorized:
            return
        case .notDetermined:
            let granted = await AVCaptureDevice.requestAccess(for: .audio)
            guard granted else {
                throw PlatformError.permissionDenied(permission: .microphone)
            }
        case .denied, .restricted:
            throw PlatformError.permissionDenied(permission: .microphone)
        @unknown default:
            throw PlatformError.permissionDenied(permission: .microphone)
        }
    }
}

/// Real `AVAudioEngine` driver with voice processing (AEC), mono PCM16 resampling, and playback.
/// Compiled here; never invoked in unit tests.
public final class SystemAVAudioEngineDriver: AudioEngineDriver, @unchecked Sendable {
    private let engine = AVAudioEngine()
    private let playerNode = AVAudioPlayerNode()
    private var isAttached = false

    public init() {}

    public var isEngineRunning: Bool { engine.isRunning }
    public var isPlayerPlaying: Bool { playerNode.isPlaying }
    public var isVoiceProcessingEnabled: Bool { engine.inputNode.isVoiceProcessingEnabled }

    public func currentPlayerPosition() -> PlayerSamplePosition? {
        guard let nodeTime = playerNode.lastRenderTime,
              let playerTime = playerNode.playerTime(forNodeTime: nodeTime),
              playerTime.sampleRate > 0,
              playerTime.sampleTime >= 0 else {
            return nil
        }
        return PlayerSamplePosition(sampleTime: playerTime.sampleTime, sampleRate: playerTime.sampleRate)
    }

    public func ensurePlayerAttached() {
        guard !isAttached else { return }
        engine.attach(playerNode)
        let format = engine.mainMixerNode.outputFormat(forBus: 0)
        engine.connect(playerNode, to: engine.mainMixerNode, format: format)
        isAttached = true
    }

    public func reconnectPlayerToMixer() {
        ensurePlayerAttached()
        engine.disconnectNodeOutput(playerNode)
        let updatedFormat = engine.mainMixerNode.outputFormat(forBus: 0)
        engine.connect(playerNode, to: engine.mainMixerNode, format: updatedFormat)
    }

    public func enableVoiceProcessing() throws {
        try engine.inputNode.setVoiceProcessingEnabled(true)
    }

    public func installInputTap(rate: UInt32, onSamples: @escaping @Sendable ([Int16]) -> Void) throws {
        let inputFormat = engine.inputNode.outputFormat(forBus: 0)
        guard inputFormat.sampleRate > 0, inputFormat.channelCount > 0 else {
            throw PlatformError.failed(message: "No active microphone input format was reported by macOS.")
        }

        guard let targetFormat = AVAudioFormat(
            commonFormat: .pcmFormatInt16,
            sampleRate: Double(rate),
            channels: 1,
            interleaved: true
        ), let converter = AVAudioConverter(from: inputFormat, to: targetFormat) else {
            throw PlatformError.failed(message: "Could not create audio resampler for \(rate) Hz.")
        }

        let targetChunkFrames = max(1, Int((Double(rate) * 0.04).rounded()))
        let chunkBox = InputChunkAccumulator(chunkSamples: targetChunkFrames)
        let tapBufferSize = AVAudioFrameCount(max(512, Int(inputFormat.sampleRate * 0.04)))

        engine.inputNode.installTap(onBus: 0, bufferSize: tapBufferSize, format: inputFormat) { buffer, _ in
            let ratio = targetFormat.sampleRate / inputFormat.sampleRate
            let outCapacity = AVAudioFrameCount(max(64, Int(ceil(Double(buffer.frameLength) * ratio)) + 32))
            guard let converted = AVAudioPCMBuffer(pcmFormat: targetFormat, frameCapacity: outCapacity) else {
                return
            }
            let supplied = InputSupplyFlag()
            var convertError: NSError?
            converter.convert(to: converted, error: &convertError) { _, outStatus in
                if supplied.takeOnce() {
                    outStatus.pointee = .haveData
                    return buffer
                }
                outStatus.pointee = .noDataNow
                return nil
            }
            guard convertError == nil,
                  converted.frameLength > 0,
                  let channelData = converted.int16ChannelData else {
                return
            }
            let count = Int(converted.frameLength)
            let slice = Array(UnsafeBufferPointer(start: channelData[0], count: count))
            for chunk in chunkBox.append(slice) {
                onSamples(chunk)
            }
        }
    }

    public func removeInputTap() {
        engine.inputNode.removeTap(onBus: 0)
    }

    public func startEngine() throws {
        engine.prepare()
        try engine.start()
    }

    public func stopEngine() {
        engine.stop()
    }

    public func startPlayer() {
        playerNode.play()
    }

    public func stopPlayer() {
        playerNode.stop()
    }

    public func schedulePlayback(rate: UInt32, samples: [Int16], onFinished: @escaping @Sendable () -> Void) throws {
        guard let sourceFormat = AVAudioFormat(
            commonFormat: .pcmFormatFloat32,
            sampleRate: Double(rate),
            channels: 1,
            interleaved: false
        ), let sourceBuffer = AVAudioPCMBuffer(
            pcmFormat: sourceFormat,
            frameCapacity: AVAudioFrameCount(samples.count)
        ) else {
            throw PlatformError.failed(message: "Could not allocate playback audio buffer.")
        }

        sourceBuffer.frameLength = AVAudioFrameCount(samples.count)
        if let dst = sourceBuffer.floatChannelData?[0] {
            let scale: Float = 1.0 / 32768.0
            for i in 0..<samples.count {
                dst[i] = Float(samples[i]) * scale
            }
        }

        let mixerFormat = engine.mainMixerNode.outputFormat(forBus: 0)
        let playbackBuffer: AVAudioPCMBuffer
        if abs(mixerFormat.sampleRate - sourceFormat.sampleRate) < 0.001
            && mixerFormat.channelCount == sourceFormat.channelCount {
            playbackBuffer = sourceBuffer
        } else if let converter = AVAudioConverter(from: sourceFormat, to: mixerFormat) {
            let ratio = mixerFormat.sampleRate / sourceFormat.sampleRate
            let capacity = AVAudioFrameCount(max(64, Int(ceil(Double(samples.count) * ratio)) + 32))
            guard let converted = AVAudioPCMBuffer(pcmFormat: mixerFormat, frameCapacity: capacity) else {
                throw PlatformError.failed(message: "Could not allocate converted playback buffer.")
            }
            let supplied = InputSupplyFlag()
            var error: NSError?
            converter.convert(to: converted, error: &error) { _, outStatus in
                if supplied.takeOnce() {
                    outStatus.pointee = .haveData
                    return sourceBuffer
                }
                outStatus.pointee = .noDataNow
                return nil
            }
            if let error {
                throw PlatformError.failed(message: "Could not convert playback audio: \(error.localizedDescription)")
            }
            guard converted.frameLength > 0 else { return }
            playbackBuffer = converted
        } else {
            throw PlatformError.failed(message: "Could not create playback audio converter.")
        }

        playerNode.scheduleBuffer(playbackBuffer, completionCallbackType: .dataPlayedBack) { _ in
            onFinished()
        }
    }
}

/// Convenience factory producing the live macOS `AudioBackend`.
public final class SystemAudioBackend: AudioBackend, @unchecked Sendable {
    private let controller: AudioController

    public init() {
        self.controller = AudioController(
            driver: SystemAVAudioEngineDriver(),
            permission: SystemMicrophonePermissionChecker()
        )
    }

    public func startInput(rate: UInt32, onSamples: @escaping @Sendable ([Int16]) -> Void) async throws {
        try await controller.startInput(rate: rate, onSamples: onSamples)
    }

    public func stopInput() async {
        await controller.stopInput()
    }

    public func play(rate: UInt32, samples: [Int16]) throws {
        try controller.play(rate: rate, samples: samples)
    }

    public func stopPlayback() async -> UInt32 {
        await controller.stopPlayback()
    }
}

private final class InputSupplyFlag: @unchecked Sendable {
    private var supplied = false
    func takeOnce() -> Bool {
        if supplied { return false }
        supplied = true
        return true
    }
}

private final class InputChunkAccumulator: @unchecked Sendable {
    private let lock = NSLock()
    private let chunkSamples: Int
    private var pending: [Int16] = []

    init(chunkSamples: Int) {
        self.chunkSamples = chunkSamples
    }

    func append(_ samples: [Int16]) -> [[Int16]] {
        lock.withLock {
            pending.append(contentsOf: samples)
            var out: [[Int16]] = []
            while pending.count >= chunkSamples {
                out.append(Array(pending.prefix(chunkSamples)))
                pending.removeFirst(chunkSamples)
            }
            return out
        }
    }
}
