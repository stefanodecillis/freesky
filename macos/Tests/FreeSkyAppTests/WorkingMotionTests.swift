import AppKit
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

@MainActor
final class WorkingMotionTests: XCTestCase {
    #if FREESKY_LINK_CORE
    /// The sheet is counted from its upper left corner, and layers from the lower one.
    func testTheViewShowsThePictureThatIsMeant() throws {
        let side = MotionSheet.pixels
        let sheet = try XCTUnwrap(MotionPictures.sheet(.orb, size: side))
        XCTAssertEqual(sheet.width, side * MotionPictures.columns)
        for frame in [0, 1, 17, 239] {
            let cell = CGRect(
                x: frame % MotionPictures.columns * side, y: frame / MotionPictures.columns * side,
                width: side, height: side
            )
            let wanted = try pixels { context in
                context.draw(try XCTUnwrap(sheet.cropping(to: cell)), in: CGRect(x: 0, y: 0, width: side, height: side))
            }
            let layer = CALayer()
            layer.bounds = CGRect(
                x: 0, y: 0, width: CGFloat(MotionPictures.columns) * WorkingMotion.side,
                height: CGFloat(MotionPictures.rows) * WorkingMotion.side
            )
            layer.contents = sheet
            let shown = try pixels { context in
                let place = MotionView.place(of: frame)
                context.scaleBy(x: 2, y: 2)
                context.translateBy(x: place.x, y: place.y)
                layer.render(in: context)
            }
            let difference = zip(wanted, shown).map { abs(Int($0) - Int($1)) }.reduce(0, +) / wanted.count
            XCTAssertLessThan(difference, 2, "picture \(frame)")
            XCTAssertGreaterThan(wanted.map(Int.init).reduce(0, +), 0)
        }
    }

    private func pixels(_ draw: (CGContext) throws -> Void) throws -> [UInt8] {
        let side = MotionSheet.pixels
        let context = try XCTUnwrap(CGContext(
            data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: side * 4,
            space: try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB)),
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ))
        try draw(context)
        let data = try XCTUnwrap(context.data)
        return Array(UnsafeRawBufferPointer(start: data, count: side * side * 4))
    }
    #endif

    func testNobodyHasToWorkAroundTheAnimation() async throws {
        _ = NSApplication.shared
        let registry = IgnoredWindowRegistry()
        registry.set([7], of: .drawings)
        let bar = NSWindow(
            contentRect: NSRect(x: -4000, y: -4000, width: 328, height: 68), styleMask: [.borderless],
            backing: .buffered, defer: false
        )
        bar.isReleasedWhenClosed = false
        bar.orderFrontRegardless()
        defer { bar.orderOut(nil) }
        let working = WorkingWindow(animation: .cloud, ignoredWindowRegistry: registry)
        XCTAssertTrue(working.window.ignoresMouseEvents)
        working.show(over: bar, margin: 14)
        XCTAssertEqual(registry.snapshot(), [7, UInt32(working.window.windowNumber)])
        XCTAssertEqual(working.window.frame.midX, bar.frame.midX, accuracy: 1)

        // It goes where the bar goes.
        let before = working.window.frame.origin
        bar.setFrameOrigin(NSPoint(x: -4100, y: -4050))
        XCTAssertEqual(working.window.frame.origin.x, before.x - 100, accuracy: 1)
        XCTAssertEqual(working.window.frame.origin.y, before.y - 50, accuracy: 1)

        // And back to its place, should the two have come apart.
        working.window.setFrameOrigin(NSPoint(x: -4000, y: -4000))
        working.place(over: bar, margin: 14)
        XCTAssertEqual(working.window.frame.origin.x, before.x - 100, accuracy: 1)
        XCTAssertEqual(working.window.frame.origin.y, before.y - 50, accuracy: 1)

        // Also while the display is off, when macOS never tells that a fade has ended.
        working.hide()
        try await Task.sleep(for: .seconds(0.6))
        XCTAssertEqual(registry.snapshot(), [7])
        XCTAssertFalse(working.window.isVisible)
    }
}
