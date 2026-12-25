import Foundation

public typealias DisplayId = UInt32

public struct Point: Codable, Equatable, Hashable, Sendable {
    public var x: Double
    public var y: Double

    public static let zero = Point(x: 0, y: 0)

    public init(x: Double, y: Double) {
        self.x = x
        self.y = y
    }

    public func distance(to other: Point) -> Double {
        hypot(x - other.x, y - other.y)
    }
}

public struct Rect: Codable, Equatable, Hashable, Sendable {
    public var x: Double
    public var y: Double
    public var w: Double
    public var h: Double

    public static let zero = Rect(x: 0, y: 0, w: 0, h: 0)

    public init(x: Double, y: Double, w: Double, h: Double) {
        self.x = x
        self.y = y
        self.w = w
        self.h = h
    }

    /// Half-open, matching freesky-api so a shared display edge belongs to one display only.
    public func contains(_ point: Point) -> Bool {
        point.x >= x && point.x < x + w && point.y >= y && point.y < y + h
    }

    public var center: Point {
        Point(x: x + w / 2.0, y: y + h / 2.0)
    }
}

public struct DisplayInfo: Codable, Equatable, Hashable, Sendable, Identifiable {
    public var id: DisplayId
    public var name: String
    public var bounds: Rect
    public var scale: Double
    public var primary: Bool

    public init(id: DisplayId, name: String, bounds: Rect, scale: Double, primary: Bool) {
        self.id = id
        self.name = name
        self.bounds = bounds
        self.scale = scale
        self.primary = primary
    }
}
