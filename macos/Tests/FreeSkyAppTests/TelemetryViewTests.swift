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
        XCTAssertTrue(FreeSkyJSON.encodeString(sent).contains(#""usage":"off""#), "The core has to hear of it")
    }

    func testTheWordsAreThoseOfTheCore() throws {
        // Mirrors crates/freesky-api/tests/contract.rs
        let test = FreeSkyJSON.encodeString(Command.testTelemetry(endpoint: "x"))
        XCTAssertTrue(test.contains(#""type":"test_telemetry""#) && test.contains(#""endpoint":"x""#), test)
        XCTAssertEqual(
            try FreeSkyJSON.decode(Event.self, from: #"{"type":"telemetry_overruled","usage":"off","endpoint":null}"#),
            .telemetryOverruled(usage: .off, endpoint: nil)
        )
        XCTAssertEqual(
            try FreeSkyJSON.decode(Event.self, from: #"{"type":"telemetry_tested","endpoint":"x","error":"No."}"#),
            .telemetryTested(endpoint: "x", error: "No.")
        )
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

    /// Without a version nothing goes to FreeSky's makers.
    func testOnlyABuildWithAVersionTellsItToTheCore() throws {
        final class Told: @unchecked Sendable {
            static let shared = Told()
            var versions: [String?] = []
        }
        final class NoHost: HostPlatformBridge, @unchecked Sendable {
            func handleRequest(_ request: HostRequest) async -> HostReplyPayload { .okNull }
            func performInput(_ event: InputEvent) -> InputDispatchStatus { .ok }
            func interruptInput() {}
            func releaseAll() {}
            func playAudio(rate: UInt32, samples: [Int16]) {}
        }
        let interface = FreeSkyCInterface(
            start: { _, _, version, _ in
                Told.shared.versions.append(version.map { String(cString: $0) })
                return OpaquePointer(bitPattern: 0x1234)
            },
            shutdown: { _ in }, send: { _, _ in true }, reply: { _, _, _ in }, emergencyStop: { _ in },
            pushFrame: { _, _, _, _, _, _, _, _, _, _ in }, pushAudio: { _, _, _ in }, humanActivity: { _, _ in }
        )
        for version in ["0.1.0+20261228", nil] {
            try NativeCore(
                configDir: "/nowhere", capabilities: .currentMacOS(), version: version, host: NoHost(), interface: interface
            ).shutdown()
        }
        XCTAssertEqual(Told.shared.versions, ["0.1.0+20261228", nil])
    }
}
