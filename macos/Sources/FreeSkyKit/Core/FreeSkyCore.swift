import Foundation

/// One captured BGRA frame of a single display. Debug output never prints pixel contents.
public struct CapturedFrame: Sendable, CustomDebugStringConvertible {
    public let display: DisplayId
    public let seq: UInt64
    public let width: UInt32
    public let height: UInt32
    public let stride: UInt32
    public let pixels: Data
    public let cursor: Point?

    public init(
        display: DisplayId,
        seq: UInt64,
        width: UInt32,
        height: UInt32,
        stride: UInt32,
        pixels: Data,
        cursor: Point?
    ) {
        self.display = display
        self.seq = seq
        self.width = width
        self.height = height
        self.stride = stride
        self.pixels = pixels
        self.cursor = cursor
    }

    public var debugDescription: String {
        "CapturedFrame(display: \(display), seq: \(seq), \(width)x\(height), stride: \(stride))"
    }
}

public enum InputDispatchStatus: Int32, Equatable, Sendable {
    case ok = 0
    case notPermitted = 1
    case failed = 2
    /// Refused inside an application: the user is using it themselves now, or its window is gone.
    case notThere = 3
    /// Refused inside an application: it would open something that takes the user's keyboard, or is
    /// not in this window. The model is told to do it another way, or on the whole screen.
    case notFromInside = 4
}

/// Abstracts the Rust core (or a scripted demo core) for the macOS shell.
public protocol FreeSkyCore: AnyObject, Sendable {
    var events: AsyncStream<Event> { get }
    @discardableResult
    func send(_ command: Command) -> Bool
    func emergencyStop()
    func pushFrame(_ frame: CapturedFrame)
    func pushAudio(_ samples: [Int16])
    func reportHumanActivity(_ activity: HumanActivity)
    func shutdown()
}

/// Platform operations invoked by the core over `FreeSkyHost` callbacks.
public protocol HostPlatformBridge: AnyObject, Sendable {
    func handleRequest(_ request: HostRequest) async -> HostReplyPayload
    /// Synchronous on the calling thread: the input event must be posted before returning.
    func performInput(_ event: InputEvent) -> InputDispatchStatus
    /// The agent is being stopped. An input event that is still waiting to be posted is dropped. Must
    /// not wait itself: the core calls `releaseAll` only after the event that is waiting.
    func interruptInput()
    /// Synchronous on the calling thread: release every held button and key before returning.
    func releaseAll()
    /// Synchronous enqueue of mono PCM16 playback samples.
    func playAudio(rate: UInt32, samples: [Int16])
}
