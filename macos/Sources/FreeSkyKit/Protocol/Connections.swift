import Foundation

/// Who is signed in, instead of a key.
public enum Account: String, Codable, Equatable, Hashable, Sendable {
    /// The owner's ChatGPT plan pays for the requests.
    case chatgpt
}

/// What a model can be chosen for.
public enum Purpose: String, Codable, Equatable, Hashable, CaseIterable, Sendable {
    /// Sees the screen and acts.
    case tasks
    /// Talks.
    case voice
    /// Writes down what is said.
    case listening
}

/// A model that a provider offers.
public struct ModelInfo: Codable, Equatable, Hashable, Sendable {
    public var id: String
    public var name: String
    /// For groups in a list: "Claude".
    public var family: String
    public var purposes: [Purpose]
    /// What it is known to do well in FreeSky.
    public var recommended: [Purpose]

    public init(id: String, name: String, family: String, purposes: [Purpose], recommended: [Purpose] = []) {
        self.id = id
        self.name = name
        self.family = family
        self.purposes = purposes
        self.recommended = recommended
    }
}

/// A way to get at models.
public enum Connection: Equatable, Hashable, Sendable {
    /// One of the services FreeSky knows. Without a key the owner signs in with the browser, or it is a
    /// server on this Mac.
    case service(String, key: String?)
    /// Any other server, found by its address, as people write it.
    case server(address: String, key: String?)
}

extension Connection: Codable {
    private enum CodingKeys: String, CodingKey { case type, service, address, key }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let key = try container.decodeIfPresent(String.self, forKey: .key)
        switch try container.decode(String.self, forKey: .type) {
        case "service": self = .service(try container.decode(String.self, forKey: .service), key: key)
        case "server": self = .server(address: try container.decode(String.self, forKey: .address), key: key)
        case let type:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "Unknown Connection: \(type)")
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .service(let service, let key):
            try container.encode("service", forKey: .type)
            try container.encode(service, forKey: .service)
            try container.encode(key, forKey: .key)
        case .server(let address, let key):
            try container.encode("server", forKey: .type)
            try container.encode(address, forKey: .address)
            try container.encode(key, forKey: .key)
        }
    }
}

public enum ConnectStep: Equatable, Hashable, Sendable {
    /// The owner goes on there.
    case browser(url: String)
    case checking
    /// It is in the settings now, under this id.
    case done(provider: String)
    case failed(message: String, hint: String?)
    case cancelled
}

extension ConnectStep: Codable {
    private enum CodingKeys: String, CodingKey { case type, url, provider, message, hint }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        switch try container.decode(String.self, forKey: .type) {
        case "browser": self = .browser(url: try container.decode(String.self, forKey: .url))
        case "checking": self = .checking
        case "done": self = .done(provider: try container.decode(String.self, forKey: .provider))
        case "failed":
            self = .failed(
                message: try container.decode(String.self, forKey: .message),
                hint: try container.decodeIfPresent(String.self, forKey: .hint)
            )
        case "cancelled": self = .cancelled
        case let type:
            throw DecodingError.dataCorruptedError(forKey: .type, in: container, debugDescription: "Unknown ConnectStep: \(type)")
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .browser(let url):
            try container.encode("browser", forKey: .type)
            try container.encode(url, forKey: .url)
        case .checking:
            try container.encode("checking", forKey: .type)
        case .done(let provider):
            try container.encode("done", forKey: .type)
            try container.encode(provider, forKey: .provider)
        case .failed(let message, let hint):
            try container.encode("failed", forKey: .type)
            try container.encode(message, forKey: .message)
            try container.encode(hint, forKey: .hint)
        case .cancelled:
            try container.encode("cancelled", forKey: .type)
        }
    }
}
