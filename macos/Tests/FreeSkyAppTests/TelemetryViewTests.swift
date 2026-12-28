import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

/// What the owner sees and decides about what FreeSky measures.
@MainActor
final class TelemetryViewTests: XCTestCase {
    private final class RecordingCore: FreeSkyCore, @unchecked Sendable {
        let events = AsyncStream<Event> { _ in }
        private let lock = NSLock()
        private var recorded: [Command] = []
        var commands: [Command] { lock.withLock { recorded } }

        func send(_ command: Command) -> Bool {
            lock.withLock { recorded.append(command) }
            return true
        }

        func emergencyStop() {}
        func pushFrame(_ frame: CapturedFrame) {}
        func pushAudio(_ samples: [Int16]) {}
        func reportHumanActivity(_ activity: HumanActivity) {}
        func shutdown() {}
    }

    func testTheSettingsAreThoseOfTheCore() throws {
        let telemetry = Config().telemetry
        XCTAssertEqual(telemetry, Telemetry(usage: .minimal, keep: true, endpoint: ""))
        XCTAssertEqual(try FreeSkyJSON.decode(Config.self, from: "{}").telemetry, telemetry)
        // Mirrors crates/freesky-api/tests/contract.rs
        let written = FreeSkyJSON.encodeString(telemetry)
        for part in [#""usage":"minimal""#, #""keep":true"#, #""endpoint":"""#] {
            XCTAssertTrue(written.contains(part), written)
        }
        XCTAssertThrowsError(try FreeSkyJSON.decode(Config.self, from: #"{"telemetry":{"usage":"none"}}"#))
    }

    func testAChoiceChangesNothingElse() {
        let core = RecordingCore()
        let vm = AppViewModel(core: core)
        vm.binding(\.telemetry.usage).wrappedValue = .off
        guard case .setConfig(let sent)? = core.commands.last else { return XCTFail("\(core.commands)") }
        var expected = Config()
        expected.telemetry.usage = .off
        XCTAssertEqual(sent, expected)
    }

    func testTheAnswerIsAboutTheAddressThatWasTestedLast() {
        let core = RecordingCore()
        let vm = AppViewModel(core: core)
        vm.testTelemetry(endpoint: "http://a")
        vm.testTelemetry(endpoint: "http://b")
        XCTAssertEqual(core.commands, [.testTelemetry(endpoint: "http://a"), .testTelemetry(endpoint: "http://b")])
        vm.apply(.telemetryTested(endpoint: "http://a", error: "Nobody answers at this address."))
        XCTAssertEqual(vm.telemetryTest, .running(endpoint: "http://b"))
        vm.apply(.telemetryTested(endpoint: "http://b", error: nil))
        XCTAssertEqual(vm.telemetryTest, .done(endpoint: "http://b", error: nil))
    }

    func testWhatTheEnvironmentDecidesIsKnown() {
        let vm = AppViewModel(core: RecordingCore())
        XCTAssertNil(vm.usageOverruled)
        vm.apply(.telemetryOverruled(usage: .off, endpoint: "http://otel.example"))
        XCTAssertEqual(vm.usageOverruled, .off)
        XCTAssertEqual(vm.endpointOverruled, "http://otel.example")
    }

    func testABuildIsNamedByItsDay() {
        XCTAssertEqual(AppVersion.name(short: "0.1.0", build: "1798389987"), "0.1.0+20261227")
        XCTAssertEqual(AppVersion.name(short: "0.1.0", build: "1"), "0.1.0")
        XCTAssertEqual(AppVersion.name(short: "0.1.0", build: nil), "0.1.0")
        XCTAssertNil(AppVersion.name(short: nil, build: "1798389987"))
    }
}
