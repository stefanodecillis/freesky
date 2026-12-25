import CoreGraphics
import XCTest
@testable import FreeSkyKit

final class CoordinateConversionTests: XCTestCase {
    func testPrimaryAndSideBySideSecondDisplay() {
        let primaryHeight = 982.0

        // Primary display (1512x982) at origin.
        let primaryAppKit = CGRect(x: 0, y: 0, width: 1512, height: 982)
        let primaryTopLeft = CoordinateSpaceConverter.appKitToTopLeft(
            rect: primaryAppKit,
            primaryDisplayHeight: primaryHeight
        )
        XCTAssertEqual(primaryTopLeft, Rect(x: 0, y: 0, w: 1512, h: 982))

        // Panel 16 pt from top-right of primary (width 420, height 120):
        // AppKit y = 982 - 16 - 120 = 846.
        let panelAppKit = CGRect(x: 1076, y: 846, width: 420, height: 120)
        let panelTopLeft = CoordinateSpaceConverter.appKitToTopLeft(
            rect: panelAppKit,
            primaryDisplayHeight: primaryHeight
        )
        XCTAssertEqual(panelTopLeft, Rect(x: 1076, y: 16, w: 420, h: 120))
        XCTAssertEqual(
            CoordinateSpaceConverter.topLeftToAppKit(rect: panelTopLeft, primaryDisplayHeight: primaryHeight),
            panelAppKit
        )

        // Secondary 2560x1440 display to the right, top-aligned with primary.
        // Top in AppKit is 982, bottom is 982 - 1440 = -458.
        let secondaryAppKit = CGRect(x: 1512, y: -458, width: 2560, height: 1440)
        let secondaryTopLeft = CoordinateSpaceConverter.appKitToTopLeft(
            rect: secondaryAppKit,
            primaryDisplayHeight: primaryHeight
        )
        XCTAssertEqual(secondaryTopLeft, Rect(x: 1512, y: 0, w: 2560, h: 1440))

        // Window 50 pt below top edge of secondary display (400x200).
        let secondWinAppKit = CGRect(x: 1562, y: 732, width: 400, height: 200)
        let secondWinTopLeft = CoordinateSpaceConverter.appKitToTopLeft(
            rect: secondWinAppKit,
            primaryDisplayHeight: primaryHeight
        )
        XCTAssertEqual(secondWinTopLeft, Rect(x: 1562, y: 50, w: 400, h: 200))
        XCTAssertEqual(
            CoordinateSpaceConverter.topLeftToAppKit(rect: secondWinTopLeft, primaryDisplayHeight: primaryHeight),
            secondWinAppKit
        )

        // Display-local coordinates on secondary display.
        let localRect = CoordinateSpaceConverter.globalToDisplayLocal(
            rect: secondWinTopLeft,
            displayBounds: secondaryTopLeft
        )
        XCTAssertEqual(localRect, CGRect(x: 50, y: 50, width: 400, height: 200))
    }

    func testDisplayStackedAbovePrimaryHasNegativeTopLeftY() {
        let primaryHeight = 982.0
        // 1920x1080 monitor directly above primary: AppKit origin (0, 982).
        let upperAppKit = CGRect(x: 0, y: 982, width: 1920, height: 1080)
        let upperTopLeft = CoordinateSpaceConverter.appKitToTopLeft(
            rect: upperAppKit,
            primaryDisplayHeight: primaryHeight
        )
        XCTAssertEqual(upperTopLeft, Rect(x: 0, y: -1080, w: 1920, h: 1080))

        // 400x100 window 20 pt below the top of the upper display:
        // AppKit top = 982 + 1080 - 20 = 2042, AppKit bottom = 1942.
        let upperWinAppKit = CGRect(x: 100, y: 1942, width: 400, height: 100)
        let upperWinTopLeft = CoordinateSpaceConverter.appKitToTopLeft(
            rect: upperWinAppKit,
            primaryDisplayHeight: primaryHeight
        )
        XCTAssertEqual(upperWinTopLeft, Rect(x: 100, y: -1060, w: 400, h: 100))

        let local = CoordinateSpaceConverter.globalToDisplayLocal(
            point: Point(x: 100, y: -1060),
            displayBounds: upperTopLeft
        )
        XCTAssertEqual(local, CGPoint(x: 100, y: 20))
    }

    func testSharedDisplayEdgeBelongsToOneDisplayOnly() {
        let left = Rect(x: 0, y: 0, w: 1512, h: 982)
        let right = Rect(x: 1512, y: 0, w: 2560, h: 1440)
        let edge = Point(x: 1512, y: 100)
        XCTAssertFalse(left.contains(edge))
        XCTAssertTrue(right.contains(edge))
    }
}
