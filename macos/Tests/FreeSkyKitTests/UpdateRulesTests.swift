import XCTest
@testable import FreeSkyKit

final class UpdateRulesTests: XCTestCase {
    func testNothingTheUserDoesIsInterruptedByARestart() {
        XCTAssertTrue(UpdateRules.mayRestart(AppUse(), unusedFor: 300))
        XCTAssertEqual(AppUse().reasons, [])
        XCTAssertFalse(UpdateRules.mayRestart(AppUse(), unusedFor: 299), "They have only just left")
        var uses = [SessionState.listening, .executing, .humanControl, .awaitingConfirmation].map { state in
            var use = AppUse()
            use.session = state
            return use
        }
        for reason in [
            \AppUse.isAsking, \.isCapturing, \.isBarOpen, \.hasDraft, \.isMenuOpen, \.isSettingsOpen, \.isSetupOpen,
            \.isConnecting, \.isDownloading,
        ] {
            var use = AppUse()
            use[keyPath: reason] = true
            uses.append(use)
        }
        for use in uses {
            XCTAssertFalse(UpdateRules.mayRestart(use, unusedFor: 100_000), "\(use)")
            XCTAssertFalse(use.reasons.isEmpty, "\(use)")
        }
    }

    func testItLooksSoonAfterTheStartAndThenFourTimesADay() {
        let start = Date(timeIntervalSince1970: 1_800_000_000)
        func isDue(_ after: TimeInterval, last: TimeInterval? = nil, offline: Bool = false) -> Bool {
            UpdateRules.isCheckDue(now: start + after, started: start, last: last.map { (start + $0, offline) })
        }
        XCTAssertFalse(isDue(59))
        XCTAssertTrue(isDue(60))
        XCTAssertFalse(isDue(60 + 6 * 3600 - 1, last: 60))
        XCTAssertTrue(isDue(60 + 6 * 3600, last: 60))
        XCTAssertFalse(isDue(60 + 3599, last: 60, offline: true))
        XCTAssertTrue(isDue(60 + 3600, last: 60, offline: true))
        XCTAssertTrue(isDue(-100, last: 60) && isDue(-100), "The clock was put back")
    }

    /// Whoever has a version finds the next one only there, for good.
    func testTheFeedsAreWhereTheReleasesPutThem() {
        XCTAssertEqual(UpdateChannel.stable.feed.absoluteString,
                       "https://github.com/stefanodecillis/freesky/releases/latest/download/appcast.xml")
        XCTAssertEqual(UpdateChannel.nightly.feed.absoluteString,
                       "https://github.com/stefanodecillis/freesky/releases/download/nightly/appcast.xml")
    }

    /// The tests themselves are such a build.
    func testABuildOfOnesOwnIsKnown() {
        XCTAssertFalse(BuildSignature.isForThePublic)
    }

    func testAPlaceIsGoodOnlyIfNobodyHasToBeAskedForAPassword() throws {
        let app = try folder("App/FreeSky.app")
        XCTAssertEqual(UpdatePlace.of(app), .good)
        // macOS and its applications belong to the system.
        XCTAssertNotEqual(UpdatePlace.of(URL(fileURLWithPath: "/System/Applications/Calculator.app")), .good)
        let parent = app.deletingLastPathComponent()
        try FileManager.default.setAttributes([.posixPermissions: 0o555], ofItemAtPath: parent.path)
        defer { try? FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: parent.path) }
        XCTAssertEqual(UpdatePlace.of(app), .locked, "The new one could not be put beside it")
        XCTAssertEqual(UpdatePlace.of(try folder("AppTranslocation/1/d/FreeSky.app")), .passing)
    }

    func testOnlyAPassingPlaceIsWorthLeaving() throws {
        let downloads = try folder("Downloads")
        XCTAssertTrue(UpdatePlace.isWorthMoving(try folder("Downloads/FreeSky.app"), downloads: downloads))
        XCTAssertTrue(UpdatePlace.isWorthMoving(try folder("AppTranslocation/1/d/FreeSky.app"), downloads: downloads))
        XCTAssertFalse(UpdatePlace.isWorthMoving(try folder("Downloads2/FreeSky.app"), downloads: downloads))
    }

    func testMovingTakesTheWholeApplicationAndTheMarkOfTheDownloadOff() throws {
        let app = try folder("Downloads/Any Name.app")
        let inside = app.appendingPathComponent("Contents")
        try FileManager.default.createDirectory(at: inside, withIntermediateDirectories: true)
        let file = inside.appendingPathComponent("Info.plist")
        try Data("new".utf8).write(to: file)
        for url in [app, file] { XCTAssertEqual(setxattr(url.path, "com.apple.quarantine", "0081", 4, 0, 0), 0) }

        let moved = try UpdatePlace.move(app, to: try folder("Applications"))
        XCTAssertEqual(moved.lastPathComponent, "FreeSky.app")
        let new = moved.appendingPathComponent("Contents/Info.plist")
        XCTAssertEqual(try String(contentsOf: new, encoding: .utf8), "new")
        for url in [moved, new] { XCTAssertEqual(getxattr(url.path, "com.apple.quarantine", nil, 0, 0, 0), -1) }
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: moved.deletingLastPathComponent().path),
                       ["FreeSky.app"])
        XCTAssertThrowsError(try UpdatePlace.move(app, to: URL(fileURLWithPath: "/System")))
    }

    private lazy var root: URL = {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("freesky-tests-\(UUID().uuidString)")
        addTeardownBlock { try? FileManager.default.removeItem(at: root) }
        return root
    }()

    private func folder(_ path: String) throws -> URL {
        let url = root.appendingPathComponent(path, isDirectory: true)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }
}
