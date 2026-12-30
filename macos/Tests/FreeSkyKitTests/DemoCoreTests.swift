import XCTest
@testable import FreeSkyKit

final class DemoCoreTests: XCTestCase {
    private let absent = OnDeviceSetup.absent(bytes: DemoCore.download)
    private let ready = OnDeviceSetup.ready(bytes: DemoCore.download)
    private let chosen = Config(transcriber: .onDevice)

    func testTheDemoGetsReadyOrGivesUp() async throws {
        let core = DemoCore(initialConfig: Config(), stepDelayNanoseconds: 2_000_000)
        var events = core.events.makeAsyncIterator()
        func next(_ isIt: (Event) -> Bool) async -> [Event] {
            var seen: [Event] = []
            while let event = await events.next() {
                seen.append(event)
                if isIt(event) { break }
            }
            return seen
        }
        core.send(.activate)
        core.send(.setMicrophone(on: true))
        _ = await next { $0 == .onDeviceNeeded }
        core.send(.listenOnDevice)
        let run = await next { $0 == .onDevice(setup: ready) }
        XCTAssertTrue(run.contains(.configChanged(config: chosen)))
        XCTAssertGreaterThan(run.filter { if case .onDevice(.downloading) = $0 { true } else { false } }.count, 5)
        core.send(.setMicrophone(on: true))
        _ = await next { $0 == .capturing(screen: true, microphone: true) }
        core.send(.removeOnDevice)
        let end = await next { $0 == .onDevice(setup: absent) }
        XCTAssertTrue(end.contains(.configChanged(config: Config())))

        // Cancelled on the way.
        core.send(.setConfig(config: chosen))
        _ = await next { if case .onDevice(.downloading) = $0 { true } else { false } }
        core.send(.setConfig(config: Config()))
        let given = await next { $0 == .onDevice(setup: absent) }
        XCTAssertFalse(given.contains(.onDevice(setup: ready)))
        core.shutdown()
        let rest = await next { _ in false }
        XCTAssertFalse(rest.contains { if case .onDevice = $0 { true } else { false } }, "Nothing comes after it")
    }
}
