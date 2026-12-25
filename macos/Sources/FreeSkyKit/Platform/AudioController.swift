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

/// Tracks playback queue duration and computes how many milliseconds were actually heard
/// since playback last started from silence.
public struct PlaybackAccounting: Sendable {
    private var sessionStart: TimeInterval?
    private var totalQueuedSeconds: TimeInterval = 0
    private var activeBufferCount: Int = 0

    public init() {}

    public mutating func enqueue(rate: UInt32, sampleCount: Int, at now: TimeInterval) {
        guard rate > 0, sampleCount > 0 else { return }
        let duration = Double(sampleCount) / Double(rate)

        // If a previous session already drained to silence, begin a fresh silence-to-sound session.
        if let start = sessionStart, now >= start + totalQueuedSeconds, activeBufferCount == 0 {
            sessionStart = nil
            totalQueuedSeconds = 0
        }

        if sessionStart == nil {
            sessionStart = now
            totalQueuedSeconds = duration
        } else {
            totalQueuedSeconds += duration
        }
        activeBufferCount += 1
    }

    public mutating func markBufferFinished(at now: TimeInterval) {
        if activeBufferCount > 0 {
            activeBufferCount -= 1
        }
        if activeBufferCount == 0, let start = sessionStart, now >= start + totalQueuedSeconds {
            sessionStart = nil
            totalQueuedSeconds = 0
        }
    }

    public mutating func stop(at now: TimeInterval, renderedSeconds: TimeInterval? = nil) -> UInt32 {
        defer {
            sessionStart = nil
            totalQueuedSeconds = 0
            activeBufferCount = 0
        }
        guard let start = sessionStart, totalQueuedSeconds > 0 else {
            return 0
        }
        let elapsed = renderedSeconds ?? max(0, now - start)
        let heardSeconds = min(totalQueuedSeconds, max(0, elapsed))
        return UInt32((heardSeconds * 1000.0).rounded())
    }

    public var isPlaying: Bool {
        sessionStart != nil
    }
}

public protocol AudioBackend: AnyObject, Sendable {
    func startInput(rate: UInt32, onSamples: @escaping @Sendable ([Int16]) -> Void) async throws
    func stopInput() async
    func play(rate: UInt32, samples: [Int16])
    func stopPlayback() async -> UInt32
}

/// Real `AVAudioEngine` implementation with system voice processing (acoustic echo cancellation),
/// microphone resampling to mono PCM16, and immediate playback stop. Compiled here; never executed in tests.
public final class SystemAudioBackend: AudioBackend, @unchecked Sendable {
    private final class EngineState: @unchecked Sendable {
        let engine = AVAudioEngine()
        let playerNode = AVAudioPlayerNode()
        var isAttached = false
        var isInputRunning = false
        var playbackAccounting = PlaybackAccounting()
        var playbackRate: Double = 24_000
    }

    private let lock = NSLock()
    private let state = EngineState()

    public init() {}

    public func startInput(rate: UInt32, onSamples: @escaping @Sendable ([Int16]) -> Void) async throws {
        let authStatus = AVCaptureDevice.authorizationStatus(for: .audio)
        switch authStatus {
        case .authorized:
            break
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

        try lock.withLock {
            if state.isInputRunning {
                state.engine.inputNode.removeTap(onBus: 0)
                state.isInputRunning = false
            }

            let engine = state.engine
            ensurePlayerAttachedLocked()

            // Enable Apple's voice processing (AEC) before starting so playback is cancelled from the mic.
            if !engine.inputNode.isVoiceProcessingEnabled {
                try engine.inputNode.setVoiceProcessingEnabled(true)
            }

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

            if !engine.isRunning {
                engine.prepare()
                try engine.start()
            }
            state.isInputRunning = true
        }
    }

    public func stopInput() async {
        lock.withLock {
            guard state.isInputRunning else { return }
            state.engine.inputNode.removeTap(onBus: 0)
            state.isInputRunning = false
            if !state.playbackAccounting.isPlaying && state.engine.isRunning {
                state.engine.stop()
            }
        }
    }

    public func play(rate: UInt32, samples: [Int16]) {
        guard rate > 0, !samples.isEmpty else { return }
        lock.withLock {
            let engine = state.engine
            ensurePlayerAttachedLocked()

            guard let sourceFormat = AVAudioFormat(
                commonFormat: .pcmFormatFloat32,
                sampleRate: Double(rate),
                channels: 1,
                interleaved: false
            ), let sourceBuffer = AVAudioPCMBuffer(
                pcmFormat: sourceFormat,
                frameCapacity: AVAudioFrameCount(samples.count)
            ) else {
                return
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
                    return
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
                guard error == nil, converted.frameLength > 0 else { return }
                playbackBuffer = converted
            } else {
                return
            }

            if !engine.isRunning {
                engine.prepare()
                try? engine.start()
            }

            let now = ProcessInfo.processInfo.systemUptime
            state.playbackRate = mixerFormat.sampleRate
            state.playbackAccounting.enqueue(rate: rate, sampleCount: samples.count, at: now)

            if !state.playerNode.isPlaying {
                state.playerNode.play()
            }

            state.playerNode.scheduleBuffer(playbackBuffer, completionCallbackType: .dataPlayedBack) { [weak self] _ in
                guard let self else { return }
                let finishedAt = ProcessInfo.processInfo.systemUptime
                self.lock.withLock {
                    self.state.playbackAccounting.markBufferFinished(at: finishedAt)
                }
            }
        }
    }

    public func stopPlayback() async -> UInt32 {
        lock.withLock {
            let renderedSeconds: TimeInterval?
            if let nodeTime = state.playerNode.lastRenderTime,
               let playerTime = state.playerNode.playerTime(forNodeTime: nodeTime),
               playerTime.sampleRate > 0,
               playerTime.sampleTime >= 0 {
                renderedSeconds = Double(playerTime.sampleTime) / playerTime.sampleRate
            } else {
                renderedSeconds = nil
            }

            state.playerNode.stop()
            let heardMs = state.playbackAccounting.stop(
                at: ProcessInfo.processInfo.systemUptime,
                renderedSeconds: renderedSeconds
            )
            if !state.isInputRunning && state.engine.isRunning {
                state.engine.stop()
            }
            return heardMs
        }
    }

    private func ensurePlayerAttachedLocked() {
        guard !state.isAttached else { return }
        let engine = state.engine
        engine.attach(state.playerNode)
        let format = engine.mainMixerNode.outputFormat(forBus: 0)
        engine.connect(state.playerNode, to: engine.mainMixerNode, format: format)
        state.isAttached = true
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
