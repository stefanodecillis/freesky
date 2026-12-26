import IOKit.pwr_mgt
import XCTest

@testable import FreeSkyApp

@MainActor
final class WakefulnessTests: XCTestCase {
    /// What the system itself says this process keeps on.
    private func held() -> [String] {
        var all: Unmanaged<CFDictionary>?
        guard IOPMCopyAssertionsByProcess(&all) == kIOReturnSuccess else { return [] }
        let byProcess = all?.takeRetainedValue() as? [NSNumber: [[String: Any]]] ?? [:]
        let own = byProcess[NSNumber(value: ProcessInfo.processInfo.processIdentifier)] ?? []
        return own.compactMap { $0[kIOPMAssertionTypeKey] as? String }
    }

    func testTheDisplayStaysOnOnlyDuringALongTask() {
        let before = held()
        let wakefulness = Wakefulness()
        wakefulness.keep(true)
        wakefulness.keep(true)
        XCTAssertTrue(held().contains(kIOPMAssertPreventUserIdleDisplaySleep as String), "\(held())")
        wakefulness.keep(false)
        XCTAssertEqual(held().sorted(), before.sorted())
    }
}
