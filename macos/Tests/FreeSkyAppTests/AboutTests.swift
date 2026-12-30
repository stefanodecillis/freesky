import AppKit
import SwiftUI
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

/// The terms, the privacy policy and the source code, where somebody looks for them.
@MainActor
final class AboutTests: XCTestCase {
    private let terms = "https://freesky.dev/terms/"
    private let privacy = "https://freesky.dev/privacy/"

    func testTheFirstPageOfTheSetupLeadsToTheTerms() throws {
        let vm = AppViewModel(core: DemoCore())
        let sentence = "By using FreeSky you accept the terms of use. The privacy policy says what leaves your computer."
        try withVoiceOver {
            let (window, opened) = open(FirstRunView(viewModel: vm))
            defer { window.orderOut(nil) }
            // As one sentence, and not in the pieces that it has because of its links.
            XCTAssertTrue(told(.staticText, "accessibilityValue", in: window).contains(sentence))
            try press("Terms of Use", in: window)
            try press("Privacy Policy", in: window)
            XCTAssertEqual(opened(), [terms, privacy])

            for step in [FirstRunStep.permissions, .task] {
                let (window, _) = open(FirstRunView(viewModel: vm, initialStep: step))
                XCTAssertEqual(told(.link, "accessibilityLabel", in: window), [], "\(step)")
                window.orderOut(nil)
            }
        }
    }

    func testTheSettingsLeadToTheTermsAndTheSource() throws {
        try withVoiceOver {
            let vm = AppViewModel(core: DemoCore())
            let (window, opened) = open(GeneralSettingsView(viewModel: vm).formStyle(.grouped).frame(width: 600, height: 1400))
            defer { window.orderOut(nil) }
            for link in ["Terms of Use", "Privacy Policy", "Source Code on GitHub (MIT Licence)"] { try press(link, in: window) }
            XCTAssertEqual(opened(), [terms, privacy, "https://github.com/stefanodecillis/freesky"])
        }
    }

    func testASearchLeadsToThePageOfThatName() {
        XCTAssertTrue(SettingsSection.general.has("terms") && SettingsSection.general.has("source code"))
        XCTAssertEqual(SettingsSection.found("privacy"), .privacy, "General has only a link of that name")
        XCTAssertEqual(SettingsSection.found("terms"), .general)
        XCTAssertNil(SettingsSection.found("no such thing"))
    }

    private final class Opened { var pages: [String] = [] }

    private func open(_ view: some View) -> (NSWindow, () -> [String]) {
        let opened = Opened()
        let window = show(view.environment(\.openURL, OpenURLAction { opened.pages.append($0.absoluteString); return .handled }))
        return (window, { opened.pages })
    }

    private func press(_ link: String, in window: NSWindow) throws {
        let found = elements(.link, in: window.contentView).filter { $0.value(forKey: "accessibilityLabel") as? String == link }
        XCTAssertEqual(found.count, 1, link)
        _ = try XCTUnwrap(found.first).perform(NSSelectorFromString("accessibilityPerformPress"))
    }
}
