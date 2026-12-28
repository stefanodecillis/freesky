import CoreGraphics
import XCTest
@testable import FreeSkyKit

final class MouseHoldRuleTests: XCTestCase {
    private typealias Step = MouseHoldRule.Step
    private static let disabled: [CGEventType] = [.tapDisabledByTimeout, .tapDisabledByUserInput]
    private static let moves: [CGEventType] = [.mouseMoved, .leftMouseDragged, .rightMouseDragged, .otherMouseDragged]
    private static let presses: [CGEventType] = [.leftMouseDown, .rightMouseDown, .otherMouseDown]

    func testAfterTheHoldTheNewsThatTheTapIsOffIsNotAnsweredBySwitchingItOffAgain() {
        // Switching a tap off is answered with this very news: answering it by switching it off is a circle.
        for type in Self.disabled {
            for isOurs in [true, false] {
                XCTAssertEqual(MouseHoldRule.step(for: type, isHolding: false, isOurs: isOurs), Step(passes: true, tap: .leave), "\(type.rawValue)")
            }
        }
    }

    func testDuringAHoldATapThatMacOSSwitchedOffComesBack() {
        for type in Self.disabled {
            XCTAssertEqual(MouseHoldRule.step(for: type, isHolding: true, isOurs: false), Step(passes: true, tap: .on), "\(type.rawValue)")
        }
    }

    func testTheFirstEventAfterTheHoldSwitchesTheTapOffAndGoesThrough() {
        for type in Self.moves + Self.presses {
            let step = MouseHoldRule.step(for: type, isHolding: false, isOurs: false)
            XCTAssertEqual(step, Step(passes: true, tap: .off, isPress: false), "\(type.rawValue)")
        }
    }

    func testDuringAHoldOnlyTheAgentsOwnMovementsReachTheApplications() {
        for type in Self.moves {
            XCTAssertEqual(MouseHoldRule.step(for: type, isHolding: true, isOurs: false), Step(passes: false))
            XCTAssertEqual(MouseHoldRule.step(for: type, isHolding: true, isOurs: true), Step(passes: true))
        }
        // Buttons always get through, and a press of the user's is reported.
        for type in Self.presses {
            XCTAssertEqual(MouseHoldRule.step(for: type, isHolding: true, isOurs: false), Step(passes: true, isPress: true))
        }
        XCTAssertEqual(MouseHoldRule.step(for: .keyDown, isHolding: true, isOurs: false), Step())
    }
}
