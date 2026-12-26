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

    func testTheMenuBarShowsWhetherSomethingIsRecorded() throws {
        let (working, recording) = (StatusBarController.disc(.mark, nil), StatusBarController.disc(.mark, .systemRed))
        XCTAssertTrue(working.isTemplate, "In the colour of the menu bar")
        XCTAssertFalse(recording.isTemplate)
        let (cut, full) = (try inked(working), try inked(recording))
        XCTAssertLessThan(cut, full - 0.03, "The pointer is cut out of one disc and stands on the other")
        XCTAssertEqual(Icon.mark.image(size: 12).isTemplate, true, "The shared drawing stays as it was")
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
