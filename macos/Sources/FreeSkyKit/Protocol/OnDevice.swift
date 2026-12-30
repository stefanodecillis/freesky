import Foundation

/// How far listening on this Mac itself is. It needs one download.
public enum OnDeviceSetup: Equatable, Hashable, Sendable {
    /// The processor is too old for it.
    case unsupported
    case absent(bytes: UInt64)
    /// `waiting`: the connection is lost. It goes on by itself when that is back.
    case downloading(done: UInt64, bytes: UInt64, waiting: Bool)
    /// `needed`: for `SetupFault.noRoom`, so many bytes have to be freed.
    case failed(why: SetupFault, needed: UInt64, bytes: UInt64)
    case ready(bytes: UInt64)

    public var isReady: Bool {
        if case .ready = self { true } else { false }
    }

    /// The size of the download.
    public var bytes: UInt64 {
        switch self {
        case .unsupported: 0
        case .absent(let bytes), .downloading(_, let bytes, _), .failed(_, _, let bytes), .ready(let bytes): bytes
        }
    }
}

/// What the owner has to do something about. A lost connection is not among it.
public enum SetupFault: String, Codable, CaseIterable, Equatable, Hashable, Sendable {
    case noRoom = "no_room"
    /// It cannot be written.
    case disk
    /// It is not what it should be, also not the second time.
    case damaged
    /// Nobody offers it any more.
    case gone
}

extension OnDeviceSetup: Codable {
    private enum CodingKeys: String, CodingKey {
        case state, bytes, done, waiting, why, needed
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let bytes = { try container.decode(UInt64.self, forKey: .bytes) }
        let state = try container.decode(String.self, forKey: .state)
        switch state {
        case "unsupported":
            self = .unsupported
        case "absent":
            self = .absent(bytes: try bytes())
        case "downloading":
            self = .downloading(
                done: try container.decode(UInt64.self, forKey: .done), bytes: try bytes(),
                waiting: try container.decode(Bool.self, forKey: .waiting)
            )
        case "failed":
            self = .failed(
                why: try container.decode(SetupFault.self, forKey: .why),
                needed: try container.decode(UInt64.self, forKey: .needed), bytes: try bytes()
            )
        case "ready":
            self = .ready(bytes: try bytes())
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .state, in: container, debugDescription: "Unknown OnDeviceSetup state: \(state)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .unsupported:
            try container.encode("unsupported", forKey: .state)
        case .absent(let bytes):
            try container.encode("absent", forKey: .state)
            try container.encode(bytes, forKey: .bytes)
        case .downloading(let done, let bytes, let waiting):
            try container.encode("downloading", forKey: .state)
            try container.encode(done, forKey: .done)
            try container.encode(bytes, forKey: .bytes)
            try container.encode(waiting, forKey: .waiting)
        case .failed(let why, let needed, let bytes):
            try container.encode("failed", forKey: .state)
            try container.encode(why, forKey: .why)
            try container.encode(needed, forKey: .needed)
            try container.encode(bytes, forKey: .bytes)
        case .ready(let bytes):
            try container.encode("ready", forKey: .state)
            try container.encode(bytes, forKey: .bytes)
        }
    }
}
