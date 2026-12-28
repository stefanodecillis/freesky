import XCTest
@testable import FreeSkyKit

/// The messages about the agent's own desktop, as `crates/freesky-api` and `crates/freesky-ffi` write them.
final class OwnDesktopProtocolTests: XCTestCase {
    private func json<T: Encodable>(_ value: T) -> String { FreeSkyJSON.encodeString(value) }

    func testTheCommandAndTheEventsAreWrittenAsTheCoreWritesThem() throws {
        XCTAssertEqual(json(Command.closeOwnDesktop), #"{"type":"close_own_desktop"}"#)
        XCTAssertEqual(try FreeSkyJSON.decode(Command.self, from: #"{"type":"close_own_desktop"}"#), .closeOwnDesktop)

        let state = #"{"type":"own_desktop","open":true,"current":false}"#
        XCTAssertEqual(try FreeSkyJSON.decode(Event.self, from: state), .ownDesktop(open: true, current: false))

        // The literal of crates/freesky-api/tests/contract.rs.
        let text = #"{"type":"own_desktop_picture","picture":{"width":2,"height":1,"jpeg":"/9j/"}}"#
        let picture = Picture(width: 2, height: 1, jpeg: Data([0xFF, 0xD8, 0xFF]))
        XCTAssertEqual(try FreeSkyJSON.decode(Event.self, from: text), .ownDesktopPicture(picture: picture))
        let written = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(json(Event.ownDesktopPicture(picture: picture)).utf8)) as? NSDictionary)
        XCTAssertEqual(written, try JSONSerialization.jsonObject(with: Data(text.utf8)) as? NSDictionary)
        XCTAssertThrowsError(try FreeSkyJSON.decode(Event.self, from: text.replacingOccurrences(of: "/9j/", with: "no base64")))
    }

    func testTheHostUnderstandsWhereTheAgentWantsToBe() throws {
        let requests: [(String, HostRequest)] = [
            (#"{"type":"switch_desktop","to":"own"}"#, .switchDesktop(to: .own)),
            (#"{"type":"switch_desktop","to":"user"}"#, .switchDesktop(to: .user)),
            (#"{"type":"close_own_desktop"}"#, .closeOwnDesktop),
        ]
        for (text, request) in requests {
            XCTAssertEqual(try FreeSkyJSON.decode(HostRequest.self, from: text), request)
            XCTAssertEqual(try FreeSkyJSON.decode(HostRequest.self, from: json(request)), request)
            // Between the stop of one recording and the start of the next, in that order.
            XCTAssertEqual(HostRequestLane.lane(for: request), .capture)
        }
    }

    /// Swift sends the whole configuration back with every change, so what it does not keep is lost.
    func testTheSettingSurvivesTheWayThroughSwift() throws {
        XCTAssertFalse(Config().lab.ownDesktop)
        XCTAssertFalse(try FreeSkyJSON.decode(Config.self, from: "{}").lab.ownDesktop)
        var config = try FreeSkyJSON.decode(Config.self, from: #"{"lab":{"own_desktop":true}}"#)
        XCTAssertTrue(config.lab.ownDesktop)
        config.general.onboarded = true
        XCTAssertTrue(json(Command.setConfig(config: config)).contains(#""lab":{"own_desktop":true}"#))
        XCTAssertTrue(json(Config()).contains(#""lab":{"own_desktop":false}"#))
    }

    func testTheCapabilityIsOffUnlessItIsSaid() throws {
        let old = #"{"desktop":"macOS 15.0","detects_takeover":true,"global_escape":true,"hides_own_windows":true,"excludes_apps":true,"overlays":true,"own_keyboard":true}"#
        XCTAssertFalse(try FreeSkyJSON.decode(Capabilities.self, from: old).ownDesktop)
        let new = old.replacingOccurrences(of: "}", with: #","own_desktop":true}"#)
        let capabilities = try FreeSkyJSON.decode(Capabilities.self, from: new)
        XCTAssertTrue(capabilities.ownDesktop)
        XCTAssertTrue(json(capabilities).contains(#""own_desktop":true"#))
        // Without a pointer of its own the agent would have to borrow the user's to get there.
        let here = Capabilities.currentMacOS()
        XCTAssertEqual(here.ownDesktop, here.ownKeyboard && AgentDisplay.isAvailable)
    }
}
