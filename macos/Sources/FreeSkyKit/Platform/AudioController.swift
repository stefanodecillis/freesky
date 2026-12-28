@preconcurrency import AVFoundation
import CoreAudio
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
    /// While it is, macOS turns every other app down.
    var isVoiceProcessingOn: Bool { get }
}

extension AudioBackend {
    public var isVoiceProcessingOn: Bool { false }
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
    /// Seconds since macOS last changed to another microphone or speaker.
    var timeSinceDeviceChange: TimeInterval { get }

    func currentPlayerPosition() -> PlayerSamplePosition?
    func ensurePlayerAttached()
    func reconnectPlayerToMixer()
    func setVoiceProcessing(_ on: Bool) throws
    /// macOS stops the engine whenever the audio devices or their formats change, which includes
    /// switching voice processing on. Called after that, from any thread.
    func onConfigurationChange(_ handler: @escaping @Sendable () -> Void)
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
    /// What the microphone was started with, for as long as it is wanted.
    private var input: (rate: UInt32, onSamples: @Sendable ([Int16]) -> Void)?
    /// Without echo cancellation the voice model would hear its own replies and interrupt itself.
    private var isDeafWhilePlaying = false
    private var restarts: [TimeInterval] = []
    private let recoveryQueue = DispatchQueue(label: "io.github.freesky.audio-recovery")
    private let idleBeforeRelease: TimeInterval
    private var releaseRequest: UInt64 = 0

    /// Restarts within `restartWindow` before voice processing is given up, and before everything is.
    static let restartsWithVoiceProcessing = 4
    static let mostRestarts = 8
    static let restartWindow: TimeInterval = 10
    /// Voice processing follows a change of the devices by itself. Switching it off meanwhile can
    /// hang or crash inside macOS.
    static let quietAfterDeviceChange: TimeInterval = 3

    /// `idleBeforeRelease` bridges a short mute and the gaps in a spoken reply.
    public init(
        driver: any AudioEngineDriver,
        permission: any MicrophonePermissionChecking,
        idleBeforeRelease: TimeInterval = 1,
        clock: @escaping @Sendable () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }
    ) {
        self.driver = driver
        self.permission = permission
        self.idleBeforeRelease = idleBeforeRelease
        self.clock = clock
        driver.onConfigurationChange { [weak self] in
            guard let self else { return }
            recoveryQueue.async { [weak self] in self?.recover() }
        }
    }

    /// Starts the engine again after macOS has stopped it, with the formats that are valid now.
    func recover() {
        engineLock.withLock {
            let (wanted, playing) = stateLock.withLock { (isInputRunning ? input : nil, accounting.isPlaying) }
            // A later start may already have dealt with it.
            guard !driver.isEngineRunning, wanted != nil || playing else { return }
            let now = clock()
            restarts = restarts.filter { now - $0 < Self.restartWindow } + [now]
            Log.audio.notice("macOS stopped the audio engine, restart \(self.restarts.count, privacy: .public)")
            // What was queued has the old format.
            _ = stateLock.withLock { accounting.stop(at: now) }
            driver.stopPlayer()
            driver.removeInputTap()
            guard restarts.count <= Self.mostRestarts else {
                stateLock.withLock { isInputRunning = false }
                Log.audio.error("The audio engine does not stay on, giving up")
                return
            }
            do {
                if restarts.count > Self.restartsWithVoiceProcessing, driver.isVoiceProcessingEnabled {
                    Log.audio.error("Going on without echo cancellation")
                    try driver.setVoiceProcessing(false)
                    stateLock.withLock { isDeafWhilePlaying = true }
                }
                driver.reconnectPlayerToMixer()
                if let wanted {
                    try driver.installInputTap(rate: wanted.rate, onSamples: delivering(to: wanted.onSamples))
                }
                try driver.startEngine()
            } catch {
                Log.audio.error("Restart failed: \(error.localizedDescription, privacy: .public)")
                recoveryQueue.asyncAfter(deadline: .now() + 0.3) { [weak self] in self?.recover() }
            }
        }
    }

    private func releaseWhenIdle(after delay: TimeInterval? = nil) {
        let request = stateLock.withLock { () -> UInt64 in
            releaseRequest += 1
            return releaseRequest
        }
        recoveryQueue.asyncAfter(deadline: .now() + (delay ?? idleBeforeRelease)) { [weak self] in
            guard let self, self.stateLock.withLock({ self.releaseRequest == request }) else { return }
            release()
        }
    }

    /// Voice processing turns down the sound of all other apps for as long as it is on, even while
    /// the engine is stopped. So it goes as soon as neither the microphone nor a reply needs it.
    func release() {
        engineLock.withLock {
            guard !stateLock.withLock({ isInputRunning || accounting.isPlaying }) else { return }
            if driver.isPlayerPlaying { driver.stopPlayer() }
            if driver.isEngineRunning { driver.stopEngine() }
            guard driver.isVoiceProcessingEnabled else { return }
            let quiet = driver.timeSinceDeviceChange
            guard quiet >= Self.quietAfterDeviceChange else {
                releaseWhenIdle(after: Self.quietAfterDeviceChange - quiet)
                return
            }
            let began = clock()
            do {
                try driver.setVoiceProcessing(false)
                driver.reconnectPlayerToMixer()
                Log.audio.notice("Voice processing off, took \(self.milliseconds(since: began), privacy: .public) ms")
            } catch {
                Log.audio.error("Voice processing stays on: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    public var isVoiceProcessingOn: Bool { driver.isVoiceProcessingEnabled }

    private func milliseconds(since began: TimeInterval) -> Int {
        Int(((clock() - began) * 1000).rounded())
    }

    private func delivering(to onSamples: @escaping @Sendable ([Int16]) -> Void) -> @Sendable ([Int16]) -> Void {
        let meter = LevelLog()
        return { [weak self] samples in
            meter.add(samples)
            let deaf = self.map { me in me.stateLock.withLock { me.isDeafWhilePlaying && me.accounting.isPlaying } }
            onSamples(deaf == true ? [Int16](repeating: 0, count: samples.count) : samples)
        }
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
            let began = clock()

            let wasInputRunning = stateLock.withLock { isInputRunning }
            if wasInputRunning {
                driver.removeInputTap()
                stateLock.withLock { isInputRunning = false }
            }
            restarts = []

            driver.ensurePlayerAttached()

            // Voice processing can only be switched while AVAudioEngine is stopped and changes
            // the graph's formats, so pause playback, stop engine, enable AEC, and reconnect.
            var resumePlaybackAfterSwitch = false
            if !driver.isVoiceProcessingEnabled && !stateLock.withLock({ isDeafWhilePlaying }) {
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
                    try driver.setVoiceProcessing(true)
                } catch {
                    Log.audio.error("No echo cancellation: \(error.localizedDescription, privacy: .public)")
                    stateLock.withLock { isDeafWhilePlaying = true }
                }
                driver.reconnectPlayerToMixer()
            }

            try driver.installInputTap(rate: rate, onSamples: delivering(to: onSamples))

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
                input = (rate, onSamples)
                isInputRunning = true
            }
            let took = milliseconds(since: began)
            Log.audio.notice("Microphone on at \(rate, privacy: .public) Hz, took \(took, privacy: .public) ms")
        }
    }

    public func stopInput() async {
        // Invalidate any startInput suspended on the permission prompt before waiting on engineLock.
        stateLock.withLock {
            inputGeneration += 1
        }

        engineLock.withLock {
            // Also after a start that failed when voice processing was already on.
            defer { releaseWhenIdle() }
            let wasRunning = stateLock.withLock { () -> Bool in
                input = nil
                guard isInputRunning else { return false }
                isInputRunning = false
                return true
            }
            guard wasRunning else { return }
            driver.removeInputTap()
            Log.audio.notice("Microphone off")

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
                let isSilent = self.stateLock.withLock {
                    self.accounting.markBufferFinished(generation: generation, at: finishedAt)
                }
                if isSilent { self.releaseWhenIdle() }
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
            releaseWhenIdle()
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
/// Unit tests only use it where no audio device is touched.
public final class SystemAVAudioEngineDriver: AudioEngineDriver, @unchecked Sendable {
    private let engine = AVAudioEngine()
    private let playerNode = AVAudioPlayerNode()
    private let devices = DeviceWatch()
    private var isAttached = false
    private var observer: (any NSObjectProtocol)?

    public init() {}

    deinit {
        if let observer { NotificationCenter.default.removeObserver(observer) }
    }

    public func onConfigurationChange(_ handler: @escaping @Sendable () -> Void) {
        if let observer { NotificationCenter.default.removeObserver(observer) }
        observer = NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange,
            object: engine,
            queue: nil
        ) { _ in handler() }
    }

    public var isEngineRunning: Bool { engine.isRunning }
    public var isPlayerPlaying: Bool { playerNode.isPlaying }
    /// Not asked of the engine: its input node comes into being with the question, and with it the
    /// use of the microphone, also for somebody who only listens to replies.
    public var isVoiceProcessingEnabled: Bool { voiceProcessingLock.withLock { isVoiceProcessingSet } }
    /// Telemetry asks from outside of the controller's locks, which are taken for as long as macOS hangs.
    private let voiceProcessingLock = NSLock()
    private var isVoiceProcessingSet = false
    public var timeSinceDeviceChange: TimeInterval { devices.timeSinceChange }

    // AVFAudio raises exceptions that Swift cannot catch when a player is used without its engine.
    // A voice session can end before there was any sound, for example when its key is missing.

    public func currentPlayerPosition() -> PlayerSamplePosition? {
        guard isAttached,
              let nodeTime = playerNode.lastRenderTime,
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

    public func setVoiceProcessing(_ on: Bool) throws {
        try engine.inputNode.setVoiceProcessingEnabled(on)
        voiceProcessingLock.withLock { isVoiceProcessingSet = on }
        if on {
            // Other apps become quieter while FreeSky listens. This is the least macOS offers.
            engine.inputNode.voiceProcessingOtherAudioDuckingConfiguration =
                AVAudioVoiceProcessingOtherAudioDuckingConfiguration(
                    enableAdvancedDucking: false,
                    duckingLevel: .min
                )
        }
    }

    public func installInputTap(rate: UInt32, onSamples: @escaping @Sendable ([Int16]) -> Void) throws {
        let inputFormat = engine.inputNode.outputFormat(forBus: 0)
        let deviceFormat = engine.inputNode.inputFormat(forBus: 0)
        guard inputFormat.sampleRate > 0, inputFormat.channelCount > 0,
              deviceFormat.sampleRate > 0, deviceFormat.channelCount > 0 else {
            throw PlatformError.failed(message: "No active microphone input format was reported by macOS.")
        }

        guard let converter = MicrophoneConverter(rate: rate) else {
            throw PlatformError.failed(message: "Could not create audio resampler for \(rate) Hz.")
        }
        let channels = inputFormat.channelCount
        let hertz = inputFormat.sampleRate
        Log.audio.notice("Listening to \(channels, privacy: .public) channels at \(hertz, privacy: .public) Hz")
        let tapBufferSize = AVAudioFrameCount(max(512, Int(inputFormat.sampleRate * 0.04)))
        // Without a format of our own, which would have to match the device exactly.
        engine.inputNode.installTap(onBus: 0, bufferSize: tapBufferSize, format: nil) { buffer, _ in
            for chunk in converter.convert(buffer) {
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
        // If macOS has just stopped the engine, `recover()` follows.
        guard isAttached, engine.isRunning else { return }
        playerNode.play()
    }

    public func stopPlayer() {
        guard isAttached else { return }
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

        // Not the format of the mixer: that one follows the device, while the player keeps the format
        // it was connected with and raises an exception for any other number of channels.
        let playerFormat = playerNode.outputFormat(forBus: 0)
        let playbackBuffer: AVAudioPCMBuffer
        if abs(playerFormat.sampleRate - sourceFormat.sampleRate) < 0.001
            && playerFormat.channelCount == sourceFormat.channelCount {
            playbackBuffer = sourceBuffer
        } else if let converter = AVAudioConverter(from: sourceFormat, to: playerFormat) {
            let ratio = playerFormat.sampleRate / sourceFormat.sampleRate
            let capacity = AVAudioFrameCount(max(64, Int(ceil(Double(samples.count) * ratio)) + 32))
            guard let converted = AVAudioPCMBuffer(pcmFormat: playerFormat, frameCapacity: capacity) else {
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

/// Remembers when macOS last changed to another microphone or speaker, as it does for headphones.
private final class DeviceWatch: @unchecked Sendable {
    private let lock = NSLock()
    private var changedAt: TimeInterval?

    init() {
        let queue = DispatchQueue(label: "io.github.freesky.audio-devices")
        for selector in [kAudioHardwarePropertyDefaultInputDevice, kAudioHardwarePropertyDefaultOutputDevice] {
            var address = AudioObjectPropertyAddress(
                mSelector: selector,
                mScope: kAudioObjectPropertyScopeGlobal,
                mElement: kAudioObjectPropertyElementMain
            )
            // Never removed: a Swift closure is another block each time it is passed on.
            AudioObjectAddPropertyListenerBlock(AudioObjectID(kAudioObjectSystemObject), &address, queue) {
                [weak self] _, _ in self?.noteChange()
            }
        }
    }

    private func noteChange() {
        lock.withLock { changedAt = ProcessInfo.processInfo.systemUptime }
    }

    var timeSinceChange: TimeInterval {
        lock.withLock { changedAt.map { ProcessInfo.processInfo.systemUptime - $0 } ?? .infinity }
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

    public var isVoiceProcessingOn: Bool { controller.isVoiceProcessingOn }
}

private final class InputSupplyFlag: @unchecked Sendable {
    private var supplied = false
    func takeOnce() -> Bool {
        if supplied { return false }
        supplied = true
        return true
    }
}

/// Turns what the microphone delivers into chunks of 40 ms of mono PCM16. With voice processing a
/// Mac delivers up to nine channels: the first one is the voice, and a plain `AVAudioConverter`
/// makes silence out of more than two.
public final class MicrophoneConverter: @unchecked Sendable {
    private let target: AVAudioFormat
    private let chunkSamples: Int
    private let lock = NSLock()
    private var converter: AVAudioConverter?
    private var pending: [Int16] = []

    public init?(rate: UInt32) {
        guard rate > 0, let target = AVAudioFormat(
            commonFormat: .pcmFormatInt16,
            sampleRate: Double(rate),
            channels: 1,
            interleaved: true
        ) else { return nil }
        self.target = target
        chunkSamples = max(1, Int((Double(rate) * 0.04).rounded()))
    }

    public func convert(_ buffer: AVAudioPCMBuffer) -> [[Int16]] {
        lock.withLock {
            // The format can change while the microphone is on, for instance with a headset.
            if converter?.inputFormat != buffer.format {
                converter = AVAudioConverter(from: buffer.format, to: target)
                if buffer.format.channelCount > 1 {
                    converter?.channelMap = [0]
                }
            }
            let ratio = target.sampleRate / buffer.format.sampleRate
            let capacity = AVAudioFrameCount(max(64, Int(ceil(Double(buffer.frameLength) * ratio)) + 32))
            guard let converter, let converted = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: capacity) else {
                return []
            }
            let supplied = InputSupplyFlag()
            var failure: NSError?
            converter.convert(to: converted, error: &failure) { _, status in
                if supplied.takeOnce() {
                    status.pointee = .haveData
                    return buffer
                }
                status.pointee = .noDataNow
                return nil
            }
            guard failure == nil, let samples = converted.int16ChannelData else { return [] }
            pending.append(contentsOf: UnsafeBufferPointer(start: samples[0], count: Int(converted.frameLength)))
            var chunks: [[Int16]] = []
            while pending.count >= chunkSamples {
                chunks.append(Array(pending.prefix(chunkSamples)))
                pending.removeFirst(chunkSamples)
            }
            return chunks
        }
    }
}

/// Logs every two seconds how loud the microphone is, never what it hears.
private final class LevelLog: @unchecked Sendable {
    private let lock = NSLock()
    private var chunks = 0
    private var peak: Int32 = 0
    private var since = ProcessInfo.processInfo.systemUptime

    func add(_ samples: [Int16]) {
        lock.withLock {
            chunks += 1
            peak = samples.reduce(peak) { max($0, abs(Int32($1))) }
            let now = ProcessInfo.processInfo.systemUptime
            guard now - since >= 2 else { return }
            Log.audio.info("Microphone: \(self.chunks, privacy: .public) chunks, peak \(self.peak, privacy: .public)")
            (chunks, peak, since) = (0, 0, now)
        }
    }
}
