import CoreGraphics
import Foundation

/// Converts between AppKit's bottom-left global coordinate space and FreeSky/CoreGraphics's
/// top-left global logical coordinate space across any multi-display arrangement.
///
/// On macOS, the primary display has AppKit frame `(0, 0, primaryW, primaryH)` and top-left
/// frame `(0, 0, primaryW, primaryH)`. Every coordinate on every display (including displays
/// placed above, below, left, or right of the primary) flips around `primaryDisplayHeight`.
public enum CoordinateSpaceConverter {
    public static func appKitToTopLeft(rect: CGRect, primaryDisplayHeight: Double) -> Rect {
        Rect(
            x: Double(rect.origin.x),
            y: primaryDisplayHeight - Double(rect.origin.y) - Double(rect.size.height),
            w: Double(rect.size.width),
            h: Double(rect.size.height)
        )
    }

    public static func topLeftToAppKit(rect: Rect, primaryDisplayHeight: Double) -> CGRect {
        CGRect(
            x: rect.x,
            y: primaryDisplayHeight - rect.y - rect.h,
            width: rect.w,
            height: rect.h
        )
    }

    public static func appKitToTopLeft(point: CGPoint, primaryDisplayHeight: Double) -> Point {
        Point(
            x: Double(point.x),
            y: primaryDisplayHeight - Double(point.y)
        )
    }

    public static func topLeftToAppKit(point: Point, primaryDisplayHeight: Double) -> CGPoint {
        CGPoint(
            x: point.x,
            y: primaryDisplayHeight - point.y
        )
    }

    /// Converts a global top-left point into a display's local SwiftUI (top-left) coordinate space.
    public static func globalToDisplayLocal(point: Point, displayBounds: Rect) -> CGPoint {
        CGPoint(x: point.x - displayBounds.x, y: point.y - displayBounds.y)
    }

    /// Converts a global top-left rect into a display's local SwiftUI (top-left) coordinate space.
    public static func globalToDisplayLocal(rect: Rect, displayBounds: Rect) -> CGRect {
        CGRect(
            x: rect.x - displayBounds.x,
            y: rect.y - displayBounds.y,
            width: rect.w,
            height: rect.h
        )
    }
}
