import Foundation

public enum MouseButton: String, Codable, Equatable, Hashable, Sendable {
    case left
    case middle
    case right
}

public enum Action: Equatable, Hashable, Sendable {
    case move(to: Point)
    case click(at: Point, button: MouseButton = .left, count: UInt8, modifiers: [String] = [])
    case drag(from: Point, to: Point)
    case scroll(at: Point, dx: Double, dy: Double)
    case type(text: String)
    case keypress(keys: [String])
    case wait(ms: UInt32)
    case openApp(name: String)
    case highlight(bounds: Rect, label: String?)
    case arrow(from: Point, to: Point, label: String?)
    case annotate(at: Point, text: String)
    case clearOverlays

    public var isInput: Bool {
        switch self {
        case .wait, .highlight, .arrow, .annotate, .clearOverlays:
            return false
        case .move, .click, .drag, .scroll, .type, .keypress, .openApp:
            return true
        }
    }
}

extension Action: Codable {
    private enum CodingKeys: String, CodingKey {
        case type
        case to
        case at
        case button
        case count
        case modifiers
        case from
        case dx
        case dy
        case text
        case keys
        case ms
        case name
        case bounds
        case label
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        let type = try container.decode(String.self, forKey: .type)
        switch type {
        case "move":
            self = .move(to: try container.decode(Point.self, forKey: .to))
        case "click":
            self = .click(
                at: try container.decode(Point.self, forKey: .at),
                button: try container.decodeIfPresent(MouseButton.self, forKey: .button) ?? .left,
                count: try container.decode(UInt8.self, forKey: .count),
                modifiers: try container.decodeIfPresent([String].self, forKey: .modifiers) ?? []
            )
        case "drag":
            self = .drag(
                from: try container.decode(Point.self, forKey: .from),
                to: try container.decode(Point.self, forKey: .to)
            )
        case "scroll":
            self = .scroll(
                at: try container.decode(Point.self, forKey: .at),
                dx: try container.decode(Double.self, forKey: .dx),
                dy: try container.decode(Double.self, forKey: .dy)
            )
        case "type":
            self = .type(text: try container.decode(String.self, forKey: .text))
        case "keypress":
            self = .keypress(keys: try container.decode([String].self, forKey: .keys))
        case "wait":
            self = .wait(ms: try container.decode(UInt32.self, forKey: .ms))
        case "open_app":
            self = .openApp(name: try container.decode(String.self, forKey: .name))
        case "highlight":
            self = .highlight(
                bounds: try container.decode(Rect.self, forKey: .bounds),
                label: try container.decodeIfPresent(String.self, forKey: .label)
            )
        case "arrow":
            self = .arrow(
                from: try container.decode(Point.self, forKey: .from),
                to: try container.decode(Point.self, forKey: .to),
                label: try container.decodeIfPresent(String.self, forKey: .label)
            )
        case "annotate":
            self = .annotate(
                at: try container.decode(Point.self, forKey: .at),
                text: try container.decode(String.self, forKey: .text)
            )
        case "clear_overlays":
            self = .clearOverlays
        default:
            throw DecodingError.dataCorruptedError(
                forKey: .type,
                in: container,
                debugDescription: "Unknown Action type: \(type)"
            )
        }
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        switch self {
        case .move(let to):
            try container.encode("move", forKey: .type)
            try container.encode(to, forKey: .to)
        case .click(let at, let button, let count, let modifiers):
            try container.encode("click", forKey: .type)
            try container.encode(at, forKey: .at)
            try container.encode(button, forKey: .button)
            try container.encode(count, forKey: .count)
            try container.encode(modifiers, forKey: .modifiers)
        case .drag(let from, let to):
            try container.encode("drag", forKey: .type)
            try container.encode(from, forKey: .from)
            try container.encode(to, forKey: .to)
        case .scroll(let at, let dx, let dy):
            try container.encode("scroll", forKey: .type)
            try container.encode(at, forKey: .at)
            try container.encode(dx, forKey: .dx)
            try container.encode(dy, forKey: .dy)
        case .type(let text):
            try container.encode("type", forKey: .type)
            try container.encode(text, forKey: .text)
        case .keypress(let keys):
            try container.encode("keypress", forKey: .type)
            try container.encode(keys, forKey: .keys)
        case .wait(let ms):
            try container.encode("wait", forKey: .type)
            try container.encode(ms, forKey: .ms)
        case .openApp(let name):
            try container.encode("open_app", forKey: .type)
            try container.encode(name, forKey: .name)
        case .highlight(let bounds, let label):
            try container.encode("highlight", forKey: .type)
            try container.encode(bounds, forKey: .bounds)
            try container.encode(label, forKey: .label)
        case .arrow(let from, let to, let label):
            try container.encode("arrow", forKey: .type)
            try container.encode(from, forKey: .from)
            try container.encode(to, forKey: .to)
            try container.encode(label, forKey: .label)
        case .annotate(let at, let text):
            try container.encode("annotate", forKey: .type)
            try container.encode(at, forKey: .at)
            try container.encode(text, forKey: .text)
        case .clearOverlays:
            try container.encode("clear_overlays", forKey: .type)
        }
    }
}

public enum Risk: String, Codable, Equatable, Hashable, Comparable, CaseIterable, Sendable {
    case observe
    case navigate
    case edit
    case communicate
    case agree
    case delete
    case purchase
    case credential
    case security
    case privileged

    private var severity: Int {
        switch self {
        case .observe: return 0
        case .navigate: return 1
        case .edit: return 2
        case .communicate: return 3
        case .agree: return 4
        case .delete: return 5
        case .purchase: return 6
        case .credential: return 7
        case .security: return 8
        case .privileged: return 9
        }
    }

    public static func < (lhs: Risk, rhs: Risk) -> Bool {
        lhs.severity < rhs.severity
    }
}
