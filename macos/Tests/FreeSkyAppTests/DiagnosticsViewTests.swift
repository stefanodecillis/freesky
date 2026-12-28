import AppKit
import SwiftUI
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

/// The page that shows what FreeSky costs the Mac, and what went wrong.
@MainActor
final class DiagnosticsViewTests: XCTestCase {
    private func watching(_ core: TelemetryViewTests.RecordingCore) -> [Bool] {
        core.commands.compactMap { if case .watchDiagnostics(let on) = $0 { on } else { nil } }
    }

    // MARK: - Looking

    func testTheCoreMeasuresOnlyWhileThePageIsChosen() throws {
        let core = TelemetryViewTests.RecordingCore()
        let vm = AppViewModel(core: core)
        vm.selectedSettingsSection = .diagnostics
        XCTAssertEqual(watching(core), [], "Nobody sees it yet")
        let (_, window) = try open(vm)
        defer { window().orderOut(nil) }
        XCTAssertEqual(watching(core), [true])
        vm.selectedSettingsSection = .diagnostics
        XCTAssertEqual(watching(core), [true], "Once is enough")
        vm.selectedSettingsSection = .lab
        XCTAssertEqual(watching(core), [true, false])
        vm.selectedSettingsSection = .diagnostics
        XCTAssertEqual(watching(core), [true, false, true])
    }

    /// The window is kept when it is closed, so its views do not tell.
    func testClosingTheWindowEndsTheMeasuringAndOpeningItAgainBeginsIt() throws {
        let core = TelemetryViewTests.RecordingCore()
        let vm = AppViewModel(core: core)
        vm.selectedSettingsSection = .diagnostics
        let (controller, window) = try open(vm)
        window().close()
        XCTAssertEqual(watching(core), [true, false])
        settle()
        controller.show()
        XCTAssertEqual(watching(core), [true, false, true])
        // In the Dock nobody sees it either.
        for name in [NSWindow.didMiniaturizeNotification, NSWindow.didDeminiaturizeNotification] {
            NotificationCenter.default.post(name: name, object: window())
        }
        XCTAssertEqual(watching(core), [true, false, true, false, true])
        window().close()
        XCTAssertEqual(watching(core).last, false)
    }

    // MARK: - Addresses

    func testAnAddressCountsWhenTheOwnerGoesOnOrClosesTheWindow() throws {
        let core = TelemetryViewTests.RecordingCore()
        let vm = AppViewModel(core: core)
        vm.selectedSettingsSection = .diagnostics
        let (_, window) = try open(vm)
        window().setContentSize(CGSize(width: SettingsView.size.width, height: 1450))
        settle()
        try write(" http://a/v1/traces ", into: field(.traces, in: window()), of: window())
        XCTAssertEqual(vm.config.telemetry.receivers, Receivers(), "They are still writing")
        try write("http://a/v1/logs", into: field(.logs, in: window()), of: window())
        XCTAssertEqual(vm.config.telemetry.receivers, Receivers(traces: "http://a/v1/traces"))
        window().close()
        settle()
        XCTAssertEqual(vm.config.telemetry.receivers, Receivers(traces: "http://a/v1/traces", logs: "http://a/v1/logs"))
    }

    /// The core refuses it, so nothing may look as if it could be changed.
    func testWhileATaskRunsTheAddressesAreLocked() throws {
        let vm = AppViewModel(core: TelemetryViewTests.RecordingCore())
        vm.selectedSettingsSection = .diagnostics
        let (_, window) = try open(vm)
        defer { window().orderOut(nil) }
        window().setContentSize(CGSize(width: SettingsView.size.width, height: 1450))
        settle()
        XCTAssertTrue(try field(.traces, in: window()).isEnabled)
        vm.apply(.state(state: .executing))
        settle()
        XCTAssertFalse(try field(.traces, in: window()).isEnabled)
    }

    // MARK: - The access token

    /// The page at the row for the token, with the place of the last button in it.
    private func openToken(_ vm: AppViewModel) throws -> (window: NSWindow, field: NSTextField, button: NSPoint) {
        try openToken(vm, open(vm).1())
    }

    private func openToken(
        _ vm: AppViewModel, _ window: NSWindow
    ) throws -> (window: NSWindow, field: NSTextField, button: NSPoint) {
        vm.selectedSettingsSection = .diagnostics
        window.setContentSize(CGSize(width: SettingsView.size.width, height: 1530))
        settle()
        let field = try XCTUnwrap(tokenField(in: window))
        let frame = field.convert(field.bounds, to: nil)
        return (window, field, NSPoint(x: frame.maxX + 30, y: frame.midY))
    }

    private func tokenField(in window: NSWindow) -> NSTextField? {
        anyField(Strings.Telemetry.tokenExample, in: window) ?? anyField(Strings.Telemetry.tokenOrHeader, in: window)
    }

    private func tokens(_ core: TelemetryViewTests.RecordingCore) -> [String?] {
        core.commands.compactMap { if case .setTelemetryToken(let token) = $0 { .some(token) } else { nil } }
    }

    private func keep(_ isThere: Bool, _ vm: AppViewModel) {
        var config = vm.config
        config.telemetry.hasToken = isThere
        vm.apply(.configChanged(config: config))
        vm.apply(.telemetryToken(error: nil))
        settle()
    }

    func testATokenCountsWhenItIsSavedAndStaysUntilItIsKept() throws {
        let core = TelemetryViewTests.RecordingCore()
        let vm = AppViewModel(core: core)
        let (window, field, save) = try openToken(vm)
        defer { window.orderOut(nil) }
        XCTAssertTrue(field is NSSecureTextField, "Nobody may read it over their shoulder")
        try click(window, at: save)
        try write(" X-Team ", into: field, of: window)
        XCTAssertTrue(window.makeFirstResponder(nil))
        settle()
        XCTAssertEqual(tokens(core), [], "They have not said that it counts")
        try click(window, at: save)
        XCTAssertEqual(tokens(core), ["X-Team"])

        vm.apply(.telemetryToken(error: "This is neither a token nor a header."))
        settle()
        XCTAssertEqual(tokenField(in: window)?.stringValue, " X-Team ")
        try write(" X-Team: 7", into: field, of: window)
        XCTAssertNil(vm.tokenRefusal, "It was about another one")
        window.firstResponder?.tryToPerform(#selector(NSResponder.insertNewline(_:)), with: nil)
        settle()
        XCTAssertEqual(tokens(core).count, 2, "Return saves it, too")

        vm.apply(.telemetryToken(error: nil))
        settle()
        XCTAssertEqual(tokenField(in: window)?.stringValue, "")
        keep(true, vm)
        XCTAssertNil(tokenField(in: window), "There is one now, and it is not shown")
        try click(window, at: save)
        XCTAssertEqual(tokens(core).last, .some(nil), "The button is for removing it now")
        keep(false, vm)
        XCTAssertNotNil(tokenField(in: window))
    }

    func testATokenIsReplacedOnlyByAnother() throws {
        let core = TelemetryViewTests.RecordingCore()
        let vm = AppViewModel(core: core)
        let (controller, made) = try open(vm)
        let (window, _, button) = try openToken(vm, made())
        defer { window.orderOut(nil) }
        keep(true, vm)
        let replace = NSPoint(x: button.x - 80, y: button.y)
        try click(window, at: replace)
        XCTAssertTrue(window.firstResponder === tokenField(in: window)?.currentEditor(), "It is what they want to write now")
        try write("abc", into: XCTUnwrap(tokenField(in: window)), of: window)
        // Closing the window is no way to save it.
        window.close()
        settle()
        XCTAssertNil(tokenField(in: window), "It would wait there unseen")
        controller.show()
        settle()
        try click(window, at: replace)
        XCTAssertEqual(tokenField(in: window)?.stringValue, "")
        try write("def", into: XCTUnwrap(tokenField(in: window)), of: window)
        try click(window, at: button)
        keep(true, vm)
        XCTAssertNil(tokenField(in: window))
        XCTAssertEqual(tokens(core), ["def"])
    }

    func testATokenCannotBeChangedWhileATaskRunsNorAgainstTheEnvironment() throws {
        let vm = AppViewModel(core: TelemetryViewTests.RecordingCore())
        let (window, field, _) = try openToken(vm)
        defer { window.orderOut(nil) }
        XCTAssertTrue(field.isEnabled)
        vm.apply(.state(state: .executing))
        settle()
        XCTAssertEqual(tokenField(in: window)?.isEnabled, false)
        vm.apply(.state(state: .idle))
        vm.apply(.telemetryOverruled(usage: nil, receivers: [:], token: true))
        settle()
        XCTAssertNil(tokenField(in: window))
        XCTAssertNotNil(try self.field(.logs, in: window), "Only the token is set there")
    }

    // MARK: - Words

    func testEverythingOnTheListsHasAnOwnName() {
        func check<Entry: CaseIterable & Hashable>(_: Entry.Type, _ text: (Entry) -> String, line: UInt = #line) {
            let texts = Entry.allCases.map(text)
            XCTAssertEqual(Set(texts).count, texts.count, "\(texts)", line: line)
            for text in texts { XCTAssertFalse(text.isEmpty || text.contains("_"), text, line: line) }
        }
        check(Signal.self) { Strings.Telemetry.name($0) }
        check(Who.self) { Strings.Diagnostics.name($0) }
        check(Timed.self) { Strings.Diagnostics.name($0) }
        check(IncidentKind.self) { Strings.Diagnostics.title(Incident(kind: $0)) }
        check(Held.self) { Strings.Diagnostics.title(Incident(kind: .heldWhileIdle, held: $0)) }
        check(Part.self) { Strings.Diagnostics.title(Incident(kind: .fault, part: $0, fault: .network)) }
        check(Fault.self) { Strings.Diagnostics.title(Incident(kind: .fault, part: .agent, fault: $0)) }
        check(ActionKind.self) { Strings.Diagnostics.detail(Incident(kind: .busyWhileIdle, lastAction: $0)) }
    }

    func testWhatWentWrongIsSaidInWords() {
        func check(_ incident: Incident, _ title: String, _ detail: String, line: UInt = #line) {
            XCTAssertEqual(Strings.Diagnostics.title(incident), title, line: line)
            XCTAssertEqual(Strings.Diagnostics.detail(incident), detail, line: line)
        }
        check(
            Incident(kind: .busyWhileIdle, lastAction: .drag, count: 3, minutesAgo: 5),
            "FreeSky was busy with nothing to do", "3 times, the last 5 minutes ago, after a drag"
        )
        check(Incident(kind: .busyWhileIdle), "FreeSky was busy with nothing to do", "Just now")
        check(Incident(kind: .heldWhileIdle, held: .microphone, minutesAgo: 1), "The microphone was still on", "1 minute ago")
        check(
            Incident(kind: .heldWhileIdle, held: .screen, lastAction: .drag, minutesAgo: 60),
            "The screen was still being recorded", "1 hour ago"
        )
        check(
            Incident(kind: .heldWhileIdle, held: .voiceProcessing, count: 2, minutesAgo: 179),
            "Voice processing was still on", "2 times, the last 2 hours ago. It makes other apps quiet."
        )
        check(
            Incident(kind: .fault, part: .agent, fault: .network, minutesAgo: 2880),
            "Task: the provider could not be reached", "2 days ago"
        )
        check(Incident(kind: .fault, part: .speech, fault: .rateLimited, minutesAgo: 59), "Speech: too many requests", "59 minutes ago")
    }

    func testTimingsAndSharesAreRoundedForReading() {
        func plain(_ text: String?) -> String? { text?.replacingOccurrences(of: "\u{A0}", with: " ") }
        for (ms, text) in [
            (0, "0 ms"), (999, "999 ms"), (1000, "1.0 s"), (1240, "1.2 s"), (9949, "9.9 s"), (9950, "10 s"), (59_400, "59 s"),
            (59_900, "1 min"), (74_300, "1 min 14 s"), (119_600, "2 min"),
        ] as [(UInt32, String)] {
            XCTAssertEqual(plain(Strings.Diagnostics.time(ms: ms)), text)
        }
        for (share, text) in [(0, "0.0 %"), (0.003, "0.3 %"), (0.0994, "9.9 %"), (0.0996, "10 %"), (0.52, "52 %"), (3.2, "320 %")] as [(Float, String)] {
            XCTAssertEqual(plain(Strings.Diagnostics.share(share)), text)
        }
        XCTAssertEqual(plain(Strings.Diagnostics.memory(280_000_000)), "267 MB")
        XCTAssertEqual(plain(Strings.Diagnostics.memory(1_290_000_000)), "1.2 GB")

        func timing(_ count: UInt32, _ failed: UInt32) -> Timing {
            Timing(what: .model, count: count, failed: failed, averageMs: 1200, longestMs: 9400)
        }
        XCTAssertEqual(Strings.Diagnostics.detail(timing(128, 0)), "128 times")
        XCTAssertEqual(Strings.Diagnostics.detail(timing(128, 2)), "128 times, 2 failed")
        XCTAssertEqual(Strings.Diagnostics.detail(timing(1, 0)), "Once")
        XCTAssertEqual(Strings.Diagnostics.detail(timing(1, 1)), "Once, and it failed")
        XCTAssertEqual(plain(Strings.Diagnostics.longest(timing(2, 0))), "9.4 s at most")
        XCTAssertNil(Strings.Diagnostics.longest(timing(1, 0)))

        XCTAssertEqual(
            plain(Strings.Diagnostics.detail(ProcessUse(who: .freesky, average: 0.004, peak: 0.52))),
            "0.4 % on average in the last hour, 52 % at most"
        )
        XCTAssertNil(Strings.Diagnostics.detail(ProcessUse(who: .freesky)), "There is no minute yet")
        XCTAssertEqual(Strings.Diagnostics.detail(ProcessUse(who: .windowServer, average: 0.1, peak: 0.2)), "Draws the screen")
    }

    // MARK: - The chart

    func testTheLatestMinuteIsAtTheRightAndNothingIsDrawnAcrossAGap() {
        let hour = LastHour([
            Minute(freesky: 0.01, windowServer: 0.05), Minute(freesky: 0.02), Minute(windowServer: 0.04), Minute(freesky: 0.03),
        ])
        let points = hour.points(of: .freesky)
        XCTAssertEqual(points.map(\.place), [56, 57, 59])
        XCTAssertEqual(points.map(\.run), [0, 0, 1])
        XCTAssertEqual(points[2].percent, 3, accuracy: 0.001)
        // A line of one point would not be seen.
        XCTAssertEqual(LastHour.alone(in: points).map(\.place), [59])
        XCTAssertEqual(LastHour.alone(in: hour.points(of: .windowServer)).map(\.place), [56, 58])

        XCTAssertEqual(hour.place(near: 57.6), 58)
        XCTAssertEqual(hour.place(near: 80), 59)
        XCTAssertNil(hour.place(near: 20), "Nothing was measured there")
        XCTAssertNil(LastHour([Minute(freesky: 1), Minute()]).place(near: 59))
        XCTAssertEqual(LastHour(Array(repeating: Minute(freesky: 0.1), count: 70)).points(of: .freesky).count, 60)
    }

    func testTheScaleIsRoundAndNeverMakesLittleLookLikeMuch() {
        func top(_ share: Float) -> Double { LastHour([Minute(freesky: 0.001, windowServer: share)]).top }
        XCTAssertEqual([0.002, 0.099, 0.11, 0.63, 1.7, 9].map(top), [10, 10, 20, 80, 200, 1200])
        XCTAssertEqual(LastHour([Minute()]).top, 10)
    }

    /// As `watches()` in `crates/freesky-telemetry/src/lib.rs`.
    func testItIsSaidWhenTheHourGrowsOnlyWhileThePageIsOpen() {
        let vm = AppViewModel(core: TelemetryViewTests.RecordingCore())
        XCTAssertTrue(vm.isLastHourKept)
        vm.config.telemetry.keep = false
        XCTAssertFalse(vm.isLastHourKept)
        vm.config.telemetry.receivers.metrics = "http://a"
        XCTAssertTrue(vm.isLastHourKept)
        vm.apply(.telemetryOverruled(usage: nil, receivers: [.metrics: ""]))
        XCTAssertFalse(vm.isLastHourKept, "The environment has turned it off")
        vm.config.telemetry.usage = .full
        XCTAssertTrue(vm.isLastHourKept)
        vm.apply(.telemetryOverruled(usage: .off, receivers: [.metrics: ""]))
        XCTAssertFalse(vm.isLastHourKept)
    }
}
