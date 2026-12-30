import AppKit
import SwiftUI
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

@MainActor
final class MoveOfferTests: XCTestCase {
    /// Nothing of a test stays in the settings of whoever runs it.
    private let file = NSTemporaryDirectory() + "freesky-tests-\(UUID().uuidString)"
    private lazy var memory = UpdateMemory(UserDefaults(suiteName: file)!)
    private var did: [String] = []
    private var isOtherRunning = false
    private var isObedient = true
    private var answer = true
    private var failure: (any Error)?

    override func tearDown() async throws { try? FileManager.default.removeItem(atPath: file + ".plist") }

    private func offer(isWanted: Bool = true) -> MoveOffer {
        did = []
        return MoveOffer(
            isWanted: { isWanted },
            isOtherRunning: { [unowned self] in isOtherRunning },
            quitOthers: { [unowned self] in
                if isOtherRunning { did.append("quit") }
                return !isOtherRunning || isObedient
            },
            ask: { [unowned self] in did.append("ask: \($0)"); return answer },
            move: { [unowned self] in
                did.append("move")
                if let failure { throw failure }
            },
            tell: { [unowned self] in did.append("tell: \($0)") }
        )
    }

    private let question = "ask: It can only update itself from there."
    private let questionWhileRunning =
        "ask: It can only update itself from there. The FreeSky that is running already is quit first."

    func testItIsOfferedOnceIfTheUserDoesNotWantIt() {
        XCTAssertFalse(offer(isWanted: false).make(memory))
        XCTAssertEqual(did, [], "It is where it should be")
        answer = false
        XCTAssertFalse(offer().make(memory))
        XCTAssertEqual(did, [question])
        XCTAssertFalse(offer().make(memory))
        XCTAssertEqual(did, [], "\"Not Now\" was the answer")
        XCTAssertTrue(offer().makeOnRequest(memory), "The button in the settings is there for good")
        XCTAssertEqual(did, ["move"], "and is the answer already")
    }

    func testWhatDidNotWorkIsOfferedAgain() {
        failure = CocoaError(.fileWriteNoPermission)
        let byHand = "tell: Drag it to the Applications folder in Finder, then open it from there."
        XCTAssertFalse(offer().make(memory))
        XCTAssertEqual(did, [question, "move", byHand])
        failure = nil
        XCTAssertTrue(offer().make(memory))
        XCTAssertEqual(did, [question, "move"])
        XCTAssertFalse(offer().make(memory))
        XCTAssertEqual(did, [], "It is done")
    }

    func testTheSettingsOfferItWhereItHelps() {
        for (place, isOffered) in [(UpdatePlace.passing, true), (.locked, false), (.good, false)] {
            let vm = AppViewModel(core: DemoCore(), updater: Updater(place: place, memory: memory))
            var moves = 0
            vm.onMove = { moves += 1 }
            withVoiceOver {
                let window = show(UpdateSettings(viewModel: vm).frame(width: 600))
                defer { window.orderOut(nil) }
                let buttons = move(in: window)
                XCTAssertEqual(buttons.count, isOffered ? 1 : 0, "\(place)")
                guard isOffered else { return }
                for (state, wanted) in [(SessionState.executing, 0), (.idle, 1)] {
                    vm.apply(.state(state: state))
                    settle()
                    _ = move(in: window).first?.perform(NSSelectorFromString("accessibilityPerformPress"))
                    XCTAssertEqual(moves, wanted, "It would end a task")
                }
            }
        }
    }

    /// FreeSky had another identifier before its first release.
    func testWhoeverRunsInThePlaceToBeReplacedCounts() throws {
        let others = NSWorkspace.shared.runningApplications.filter { $0 != .current && $0.bundleURL != nil }
        guard let other = others.first, let place = other.bundleURL else { throw XCTSkip("Nothing else runs here") }
        XCTAssertTrue(OtherCopies.running(at: place).contains(other))
        XCTAssertFalse(OtherCopies.running().contains(other), "It is no FreeSky")
        XCTAssertFalse(OtherCopies.running(at: place.appending(path: "Elsewhere.app")).contains(other))
    }

    private func move(in window: NSWindow) -> [NSObject] {
        elements(.button, in: window.contentView).filter { $0.value(forKey: "accessibilityLabel") as? String == "Move" }
    }

    /// It would go on from the Trash, and `open` would bring that one to the front instead of the new one.
    func testTheOneThatRunsIsQuitBeforeItIsReplaced() {
        isOtherRunning = true
        isObedient = false
        XCTAssertFalse(offer().make(memory))
        XCTAssertEqual(did, [
            questionWhileRunning, "quit",
            "tell: Another FreeSky is running and does not quit. Quit it, then open this one again.",
        ])
        isObedient = true
        XCTAssertTrue(offer().make(memory))
        XCTAssertEqual(did, [questionWhileRunning, "quit", "move"])
        XCTAssertTrue(offer().makeOnRequest(memory))
        XCTAssertEqual(did, [questionWhileRunning, "quit", "move"], "Not without a word, there may be a task in it")
        answer = false
        XCTAssertFalse(offer().makeOnRequest(memory))
        XCTAssertEqual(did, [questionWhileRunning])
    }
}
