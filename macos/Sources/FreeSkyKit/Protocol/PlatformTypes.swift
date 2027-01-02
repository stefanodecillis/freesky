import Foundation

public enum KeyNames {
    public static let all: [String] = [
        "mod",
        "ctrl",
        "alt",
        "shift",
        "super",
        "enter",
        "tab",
        "escape",
        "space",
        "backspace",
        "delete",
        "insert",
        "up",
        "down",
        "left",
        "right",
        "home",
        "end",
        "page_up",
        "page_down",
        "caps_lock",
        "print_screen",
        "menu",
        "f1",
        "f2",
        "f3",
        "f4",
        "f5",
        "f6",
        "f7",
        "f8",
        "f9",
        "f10",
        "f11",
        "f12",
    ]
}

public enum Permission: String, Codable, Equatable, Hashable, CaseIterable, Sendable {
    case screenCapture = "screen_capture"
    case inputControl = "input_control"
    case microphone
    case accessibility
}

public enum PermissionStatus: String, Codable, Equatable, Hashable, Sendable {
    case granted
    case denied
    case notDetermined = "not_determined"
    case unavailable
}

public enum PlatformError: Error, Equatable, Hashable, Sendable {
    case permissionDenied(permission: Permission)
    case unsupported(what: String)
    case sessionLost(reason: String)
    case failed(message: String)
}

extension PlatformError: LocalizedError {
    public var errorDescription: String? {
        switch self {
        case .permissionDenied(let permission):
            return "\(permission.rawValue) permission is missing"
        case .unsupported(let what):
            return "not supported here: \(what)"
        case .sessionLost(let reason):
            return "the desktop session ended: \(reason)"
        case .failed(let message):
            return message
        }
    }
}

extension PlatformError: Codable {
    private enum CodingKeys: String, CodingKey {
        case kind
        case permission
        case what
        case reason
        case message
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let kind = try container.decode(String.self, forKey: .kind)
        switch kind {
        case "permission_denied":
            self = .permissionDenied(permission: try container.decode(Permission.self, forKey: .permission))
        case "unsupported":
            self = .unsupported(what: try container.decode(String.self, forKey: .what))
        case "session_lost":
            self = .sessionLost(reason: try container.decode(String.self, forKey: .reason))
        case "failed":
            self = .failed(message: try container.decode(String.self, forKey: .message))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .kind,
                in: container,
                debugDescription: "Unknown PlatformError kind: \(kind)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .permissionDenied(let permission):
            try container.encode("permission_denied", forKey: .kind)
            try container.encode(permission, forKey: .permission)
        case .unsupported(let what):
            try container.encode("unsupported", forKey: .kind)
            try container.encode(what, forKey: .what)
        case .sessionLost(let reason):
            try container.encode("session_lost", forKey: .kind)
            try container.encode(reason, forKey: .reason)
        case .failed(let message):
            try container.encode("failed", forKey: .kind)
            try container.encode(message, forKey: .message)
        }
    }
}

public enum InputEvent: Equatable, Hashable, Sendable {
    case pointerMove(to: Point)
    case button(button: MouseButton, down: Bool, at: Point, clickCount: UInt8)
    case scroll(dx: Double, dy: Double)
    case key(key: String, down: Bool)
    case text(grapheme: String)
}

extension InputEvent: Codable {
    private enum CodingKeys: String, CodingKey {
        case type
        case to
        case button
        case down
        case at
        case clickCount = "click_count"
        case dx
        case dy
        case key
        case grapheme
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(String.self, forKey: .type)
        switch type {
        case "pointer_move":
            self = .pointerMove(to: try container.decode(Point.self, forKey: .to))
        case "button":
            self = .button(
                button: try container.decode(MouseButton.self, forKey: .button),
                down: try container.decode(Bool.self, forKey: .down),
                at: try container.decode(Point.self, forKey: .at),
                clickCount: try container.decode(UInt8.self, forKey: .clickCount)
            )
        case "scroll":
            self = .scroll(
                dx: try container.decode(Double.self, forKey: .dx),
                dy: try container.decode(Double.self, forKey: .dy)
            )
        case "key":
            self = .key(
                key: try container.decode(String.self, forKey: .key),
                down: try container.decode(Bool.self, forKey: .down)
            )
        case "text":
            self = .text(grapheme: try container.decode(String.self, forKey: .grapheme))
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type,
                in: container,
                debugDescription: "Unknown InputEvent type: \(type)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .pointerMove(let to):
            try container.encode("pointer_move", forKey: .type)
            try container.encode(to, forKey: .to)
        case .button(let button, let down, let at, let clickCount):
            try container.encode("button", forKey: .type)
            try container.encode(button, forKey: .button)
            try container.encode(down, forKey: .down)
            try container.encode(at, forKey: .at)
            try container.encode(clickCount, forKey: .clickCount)
        case .scroll(let dx, let dy):
            try container.encode("scroll", forKey: .type)
            try container.encode(dx, forKey: .dx)
            try container.encode(dy, forKey: .dy)
        case .key(let key, let down):
            try container.encode("key", forKey: .type)
            try container.encode(key, forKey: .key)
            try container.encode(down, forKey: .down)
        case .text(let grapheme):
            try container.encode("text", forKey: .type)
            try container.encode(grapheme, forKey: .grapheme)
        }
    }
}

public enum HumanActivity: String, Codable, Equatable, Hashable, Sendable {
    case pointer
    case keyboard
    case emergencyStop = "emergency_stop"
}

public struct Element: Codable, Equatable, Hashable, Sendable {
    /// In `Element.name` when a window has more content below what is visible.
    public static let goesOnBelow = "(there is more further down — scroll down to see it)"
    /// In `Element.name` when a window has more content above what is visible.
    public static let goesOnAbove = "(there is more further up — scroll up to see it)"

    public var role: String
    public var name: String
    public var bounds: Rect?
    public var focused: Bool
    public var enabled: Bool
    /// What the control holds or is set to (a field's value, "on"/"off", "selected", "open"),
    /// if the desktop exposes it. Never set for password fields.
    public var state: String?

    public init(
        role: String = "",
        name: String = "",
        bounds: Rect? = nil,
        focused: Bool = false,
        enabled: Bool = false,
        state: String? = nil
    ) {
        self.role = role
        self.name = name
        self.bounds = bounds
        self.focused = focused
        self.enabled = enabled
        self.state = state
    }

    private enum CodingKeys: String, CodingKey {
        case role
        case name
        case bounds
        case focused
        case enabled
        case state
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        role = try container.decode(String.self, forKey: .role)
        name = try container.decode(String.self, forKey: .name)
        bounds = try container.decodeIfPresent(Rect.self, forKey: .bounds)
        focused = try container.decode(Bool.self, forKey: .focused)
        enabled = try container.decode(Bool.self, forKey: .enabled)
        state = try container.decodeIfPresent(String.self, forKey: .state)
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(role, forKey: .role)
        try container.encode(name, forKey: .name)
        try container.encode(bounds, forKey: .bounds)
        try container.encode(focused, forKey: .focused)
        try container.encode(enabled, forKey: .enabled)
        // Mirrors #[serde(skip_serializing_if = "Option::is_none")] in platform.rs.
        try container.encodeIfPresent(state, forKey: .state)
    }
}

/// One visible window paired with the elements currently in view inside it.
public struct WindowInSight: Codable, Equatable, Hashable, Sendable {
    public var window: WindowInfo
    public var elements: [Element]

    public init(window: WindowInfo, elements: [Element]) {
        self.window = window
        self.elements = elements
    }
}

public struct WindowInfo: Codable, Equatable, Hashable, Sendable {
    public var appId: String
    public var appName: String
    public var title: String
    public var bounds: Rect?

    public init(appId: String = "", appName: String = "", title: String = "", bounds: Rect? = nil) {
        self.appId = appId
        self.appName = appName
        self.title = title
        self.bounds = bounds
    }

    private enum CodingKeys: String, CodingKey {
        case appId = "app_id"
        case appName = "app_name"
        case title
        case bounds
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encode(appId, forKey: .appId)
        try container.encode(appName, forKey: .appName)
        try container.encode(title, forKey: .title)
        try container.encode(bounds, forKey: .bounds)
    }
}

public struct Capabilities: Codable, Equatable, Hashable, Sendable {
    public var desktop: String
    public var detectsTakeover: Bool
    public var globalEscape: Bool
    public var hidesOwnWindows: Bool
    public var excludesApps: Bool
    public var overlays: Bool
    /// The agent's keys reach the application it works in, whatever the owner types to.
    public var ownKeyboard: Bool
    /// The agent can also work inside one application, behind what the user does.
    public var insideApps: Bool
    /// What the owner clicks while something is drawn on the screen is passed on, see `Command.touched`.
    public var noticesClicks: Bool

    public init(
        desktop: String,
        detectsTakeover: Bool,
        globalEscape: Bool,
        hidesOwnWindows: Bool,
        excludesApps: Bool,
        overlays: Bool,
        ownKeyboard: Bool = false,
        insideApps: Bool = false,
        noticesClicks: Bool = false
    ) {
        self.desktop = desktop
        self.detectsTakeover = detectsTakeover
        self.globalEscape = globalEscape
        self.hidesOwnWindows = hidesOwnWindows
        self.excludesApps = excludesApps
        self.overlays = overlays
        self.ownKeyboard = ownKeyboard
        self.insideApps = insideApps
        self.noticesClicks = noticesClicks
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        desktop = try container.decode(String.self, forKey: .desktop)
        detectsTakeover = try container.decode(Bool.self, forKey: .detectsTakeover)
        globalEscape = try container.decode(Bool.self, forKey: .globalEscape)
        hidesOwnWindows = try container.decode(Bool.self, forKey: .hidesOwnWindows)
        excludesApps = try container.decode(Bool.self, forKey: .excludesApps)
        overlays = try container.decode(Bool.self, forKey: .overlays)
        // These came later, and an older core does not send them.
        ownKeyboard = try container.decodeIfPresent(Bool.self, forKey: .ownKeyboard) ?? false
        insideApps = try container.decodeIfPresent(Bool.self, forKey: .insideApps) ?? false
        noticesClicks = try container.decodeIfPresent(Bool.self, forKey: .noticesClicks) ?? false
    }

    private enum CodingKeys: String, CodingKey {
        case desktop
        case detectsTakeover = "detects_takeover"
        case globalEscape = "global_escape"
        case hidesOwnWindows = "hides_own_windows"
        case excludesApps = "excludes_apps"
        case overlays
        case ownKeyboard = "own_keyboard"
        case insideApps = "inside_apps"
        case noticesClicks = "notices_clicks"
    }

    public static func currentMacOS() -> Capabilities {
        let v = ProcessInfo.processInfo.operatingSystemVersion
        let versionString = "\(v.majorVersion).\(v.minorVersion)"
        return Capabilities(
            desktop: "macOS \(versionString)",
            detectsTakeover: true,
            globalEscape: true,
            hidesOwnWindows: true,
            excludesApps: true,
            overlays: true,
            ownKeyboard: WindowServer.shared != nil,
            // It needs the agent's own pointer and keyboard, and one function more to post with.
            insideApps: WindowServer.shared != nil && InsideEvents.shared != nil,
            noticesClicks: true
        )
    }
}

public struct CaptureOptions: Codable, Equatable, Hashable, Sendable {
    public var maxFps: UInt32
    public var excludedApps: [String]

    public init(maxFps: UInt32, excludedApps: [String]) {
        self.maxFps = maxFps
        self.excludedApps = excludedApps
    }

    private enum CodingKeys: String, CodingKey {
        case maxFps = "max_fps"
        case excludedApps = "excluded_apps"
    }
}
