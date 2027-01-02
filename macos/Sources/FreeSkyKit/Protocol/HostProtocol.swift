import Foundation

/// Mirrors `HostRequest` in `crates/freesky-ffi/src/host.rs`.
public enum HostRequest: Equatable, Hashable, Sendable {
    case permission(permission: Permission)
    case requestPermission(permission: Permission)
    case displays
    case startCapture(options: CaptureOptions)
    case stopCapture
    case activeWindow
    case windowAt(at: Point)
    case elementAt(at: Point)
    case focusedElement
    case elements(limit: Int)
    case inSight(limit: Int)
    case openApp(name: String)
    /// Everything after the answer, a `WindowInfo`, is about one window of that application.
    case workInside(app: String)
    /// Back to the whole computer.
    case leaveApp
    /// Answered with the name of the application that opens web pages, or null.
    case defaultBrowser
    /// Answered with a list of what FreeSky still holds of macOS, such as "voice_processing".
    case held
    case startInput(rate: UInt32)
    case stopInput
    case stopPlayback
    case getSecret(name: String)
    case setSecret(name: String, value: String)
    case deleteSecret(name: String)
}

extension HostRequest: Codable {
    private enum CodingKeys: String, CodingKey {
        case type
        case permission
        case options
        case at
        case limit
        case name
        case rate
        case value
        case app
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(String.self, forKey: .type)
        switch type {
        case "permission":
            self = .permission(permission: try container.decode(Permission.self, forKey: .permission))
        case "request_permission":
            self = .requestPermission(permission: try container.decode(Permission.self, forKey: .permission))
        case "displays":
            self = .displays
        case "start_capture":
            self = .startCapture(options: try container.decode(CaptureOptions.self, forKey: .options))
        case "stop_capture":
            self = .stopCapture
        case "active_window":
            self = .activeWindow
        case "window_at":
            self = .windowAt(at: try container.decode(Point.self, forKey: .at))
        case "element_at":
            self = .elementAt(at: try container.decode(Point.self, forKey: .at))
        case "focused_element":
            self = .focusedElement
        case "elements":
            self = .elements(limit: try container.decode(Int.self, forKey: .limit))
        case "in_sight":
            self = .inSight(limit: try container.decode(Int.self, forKey: .limit))
        case "open_app":
            self = .openApp(name: try container.decode(String.self, forKey: .name))
        case "work_inside":
            self = .workInside(app: try container.decode(String.self, forKey: .app))
        case "leave_app":
            self = .leaveApp
        case "default_browser":
            self = .defaultBrowser
        case "held":
            self = .held
        case "start_input":
            self = .startInput(rate: try container.decode(UInt32.self, forKey: .rate))
        case "stop_input":
            self = .stopInput
        case "stop_playback":
            self = .stopPlayback
        case "get_secret":
            self = .getSecret(name: try container.decode(String.self, forKey: .name))
        case "set_secret":
            self = .setSecret(
                name: try container.decode(String.self, forKey: .name),
                value: try container.decode(String.self, forKey: .value)
            )
        case "delete_secret":
            self = .deleteSecret(name: try container.decode(String.self, forKey: .name))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type,
                in: container,
                debugDescription: "Unknown HostRequest type: \(type)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .permission(let permission):
            try container.encode("permission", forKey: .type)
            try container.encode(permission, forKey: .permission)
        case .requestPermission(let permission):
            try container.encode("request_permission", forKey: .type)
            try container.encode(permission, forKey: .permission)
        case .displays:
            try container.encode("displays", forKey: .type)
        case .startCapture(let options):
            try container.encode("start_capture", forKey: .type)
            try container.encode(options, forKey: .options)
        case .stopCapture:
            try container.encode("stop_capture", forKey: .type)
        case .activeWindow:
            try container.encode("active_window", forKey: .type)
        case .windowAt(let at):
            try container.encode("window_at", forKey: .type)
            try container.encode(at, forKey: .at)
        case .elementAt(let at):
            try container.encode("element_at", forKey: .type)
            try container.encode(at, forKey: .at)
        case .focusedElement:
            try container.encode("focused_element", forKey: .type)
        case .elements(let limit):
            try container.encode("elements", forKey: .type)
            try container.encode(limit, forKey: .limit)
        case .inSight(let limit):
            try container.encode("in_sight", forKey: .type)
            try container.encode(limit, forKey: .limit)
        case .openApp(let name):
            try container.encode("open_app", forKey: .type)
            try container.encode(name, forKey: .name)
        case .workInside(let app):
            try container.encode("work_inside", forKey: .type)
            try container.encode(app, forKey: .app)
        case .leaveApp:
            try container.encode("leave_app", forKey: .type)
        case .defaultBrowser:
            try container.encode("default_browser", forKey: .type)
        case .held:
            try container.encode("held", forKey: .type)
        case .startInput(let rate):
            try container.encode("start_input", forKey: .type)
            try container.encode(rate, forKey: .rate)
        case .stopInput:
            try container.encode("stop_input", forKey: .type)
        case .stopPlayback:
            try container.encode("stop_playback", forKey: .type)
        case .getSecret(let name):
            try container.encode("get_secret", forKey: .type)
            try container.encode(name, forKey: .name)
        case .setSecret(let name, let value):
            try container.encode("set_secret", forKey: .type)
            try container.encode(name, forKey: .name)
            try container.encode(value, forKey: .value)
        case .deleteSecret(let name):
            try container.encode("delete_secret", forKey: .type)
            try container.encode(name, forKey: .name)
        }
    }
}

/// Sentinel for `{"ok": null}` responses expected by Rust `ask::<()>` and `ask::<Option<T>>`.
public struct HostNull: Codable, Equatable, Sendable {
    public init() {}

    public init(from decoder: Decoder) throws {
        let container = try decoder.singleValueContainer()
        guard container.decodeNil() else {
            throw DecodingError.typeMismatch(
                HostNull.self,
                DecodingError.Context(codingPath: decoder.codingPath, debugDescription: "Expected null")
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encodeNil()
    }
}

/// Wire reply passed to `freesky_reply`: either `{"ok": value}` or `{"error": PlatformError}`.
public struct HostReplyPayload: Sendable {
    public let json: String

    private struct OkEnvelope<T: Encodable>: Encodable {
        let ok: T?

        private enum CodingKeys: String, CodingKey {
            case ok
        }

        func encode(to encoder: Encoder) throws {
            var container = encoder.container(keyedBy: CodingKeys.self)
            // Always emit `"ok": null` when nil so Rust's Reply::Ok(Value::Null) deserialises cleanly.
            if let ok {
                try container.encode(ok, forKey: .ok)
            } else {
                try container.encodeNil(forKey: .ok)
            }
        }
    }

    private struct ErrorEnvelope: Encodable {
        let error: PlatformError
    }

    public static func ok<T: Encodable>(_ value: T) -> HostReplyPayload {
        HostReplyPayload(json: FreeSkyJSON.encodeString(OkEnvelope(ok: value)))
    }

    public static func okOptional<T: Encodable>(_ value: T?) -> HostReplyPayload {
        HostReplyPayload(json: FreeSkyJSON.encodeString(OkEnvelope(ok: value)))
    }

    public static let okNull: HostReplyPayload = {
        HostReplyPayload(json: #"{"ok":null}"#)
    }()

    public static func error(_ error: PlatformError) -> HostReplyPayload {
        HostReplyPayload(json: FreeSkyJSON.encodeString(ErrorEnvelope(error: error)))
    }
}
