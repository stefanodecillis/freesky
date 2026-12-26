import AppKit
import XCTest
@testable import FreeSkyApp

@MainActor
final class IconTests: XCTestCase {
    /// macOS leaves out without a word what it cannot draw.
    func testEveryIconIsDrawn() throws {
        for icon in Icon.allCases {
            // Two eyes are enough to notice.
            let wanted = try XCTUnwrap(IconArt.covers[icon.rawValue])
            XCTAssertEqual(try inked(icon.image(size: 24)), wanted, accuracy: 0.002, "\(icon)")
            XCTAssertEqual(icon.image().isTemplate, icon != .gemini)
        }
    }

    /// How much of its square an image covers.
    private func inked(_ image: NSImage) throws -> Double {
        let side = 192
        let picture = try XCTUnwrap(NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: side, pixelsHigh: side, bitsPerSample: 8, samplesPerPixel: 4,
            hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
        ))
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: picture)
        image.draw(in: NSRect(x: 0, y: 0, width: side, height: side))
        NSGraphicsContext.restoreGraphicsState()
        var sum = 0.0
        for x in 0..<side {
            for y in 0..<side { sum += Double(picture.colorAt(x: x, y: y)?.alphaComponent ?? 0) }
        }
        return sum / Double(side * side)
    }
}
