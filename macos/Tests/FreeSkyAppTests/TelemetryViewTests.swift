import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

/// What the owner sees and decides about what FreeSky measures.
@MainActor
final class TelemetryViewTests: XCTestCase {
    final class RecordingCore: FreeSkyCore, @unchecked Sendable {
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
        XCTAssertEqual(telemetry, Telemetry(usage: .minimal, keep: true, receivers: Receivers()))
        XCTAssertEqual(try FreeSkyJSON.decode(Config.self, from: "{}").telemetry, telemetry)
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

    func testTheAnswerIsAboutTheSignalAndTheAddressThatWereTestedLast() {
        let core = RecordingCore()
        let vm = AppViewModel(core: core)
        XCTAssertEqual(vm.receiverState(of: .logs, address: ""), .off)
        XCTAssertEqual(vm.receiverState(of: .logs, address: "http://a"), .untested)
        vm.testTelemetry(.logs, endpoint: "http://a")
        vm.testTelemetry(.logs, endpoint: "http://b")
        vm.testTelemetry(.traces, endpoint: "http://b")
        XCTAssertEqual(core.commands, [
            .testTelemetry(signal: .logs, endpoint: "http://a"), .testTelemetry(signal: .logs, endpoint: "http://b"),
            .testTelemetry(signal: .traces, endpoint: "http://b"),
        ])
        vm.apply(.telemetryTested(signal: .logs, endpoint: "http://a", error: "Nobody answers at this address."))
        XCTAssertEqual(vm.receiverState(of: .logs, address: "http://b"), .testing)
        vm.apply(.telemetryTested(signal: .logs, endpoint: "http://b", error: nil))
        XCTAssertEqual(vm.receiverState(of: .logs, address: "http://b"), .connected)
        XCTAssertEqual(vm.receiverState(of: .traces, address: "http://b"), .testing, "Another signal has answered")
        vm.apply(.telemetryTested(signal: .traces, endpoint: "http://b", error: "No."))
        XCTAssertEqual(vm.receiverState(of: .traces, address: "http://b"), .failed("No."))
        XCTAssertEqual(vm.receiverState(of: .traces, address: "http://b/v1"), .untested, "This one was never tested")
    }

    func testWhatTheEnvironmentDecidesIsShown() {
        let vm = AppViewModel(core: RecordingCore())
        vm.updateConfig { $0.telemetry.receivers = Receivers(traces: "http://mine", metrics: "http://mine", logs: "http://mine") }
        XCTAssertNil(vm.usageOverruled)
        vm.apply(.telemetryOverruled(usage: .off, receivers: [.logs: "http://theirs", .metrics: ""]))
        XCTAssertEqual(vm.usageOverruled, .off)
        XCTAssertEqual(Signal.allCases.map(vm.receiver(of:)), ["http://mine", "", "http://theirs"])
        XCTAssertEqual(vm.receiverState(of: .logs, address: "http://theirs"), .setByEnvironment(isOff: false))
        XCTAssertEqual(vm.receiverState(of: .metrics, address: ""), .setByEnvironment(isOff: true))
    }

    /// Whoever wants to send less need not stop a task for it. The core refuses a higher level.
    func testWhileATaskRunsThereAreOnlyLowerLevelsToChoose() {
        let vm = AppViewModel(core: RecordingCore())
        for (level, lower) in [(UsageLevel.off, [UsageLevel.off]), (.minimal, [.off, .minimal]), (.full, [.off, .minimal, .full])] {
            vm.config.telemetry.usage = level
            vm.apply(.state(state: .idle))
            XCTAssertEqual(vm.usageLevelsToChoose, [.off, .minimal, .full])
            vm.apply(.state(state: .executing))
            XCTAssertEqual(vm.usageLevelsToChoose, lower)
        }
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
