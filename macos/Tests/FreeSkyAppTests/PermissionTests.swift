import AppKit
import SwiftUI
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

@MainActor
final class PermissionTests: XCTestCase {
    private let asked: [Permission] = [.screenCapture, .accessibility, .microphone]

    /// They were beside the first line, and so above the middle.
    func testWhatIsOnTheRightIsHalfwayUp() throws {
        for status in [PermissionStatus.notDetermined, .denied, .granted] {
            let vm = AppViewModel(core: DemoCore())
            for permission in asked { vm.apply(.permission(permission: permission, status: status)) }
            try withVoiceOver {
                let window = show(Form {
                    ForEach(asked, id: \.self) { PermissionRow(viewModel: vm, permission: $0) }
                }.formStyle(.grouped).frame(width: 600, height: 260))
                defer { window.orderOut(nil) }
                let texts = elements(.staticText, in: window.contentView)
                func text(_ words: String) -> [CGRect] {
                    texts.filter { $0.value(forKey: "accessibilityValue") as? String == words }.map(frame(of:))
                }
                let right = status == .granted
                    ? text(Strings.Permissions.granted) : elements(.button, in: window.contentView).map(frame(of:))
                XCTAssertEqual(right.count, asked.count, "\(status)")
                for (permission, control) in zip(asked, right.sorted { $0.midY > $1.midY }) {
                    let title = try XCTUnwrap(text(Strings.Permissions.title(permission)).first)
                    let detail = try XCTUnwrap(text(Strings.Permissions.detail(permission)).first)
                    XCTAssertEqual(control.midY, title.union(detail).midY, accuracy: 1.5, "\(status), \(permission)")
                }
            }
        }
    }

    /// Three times "Allow" would say nothing to somebody who does not see the row.
    func testEveryButtonSaysWhatItAllows() {
        let vm = AppViewModel(core: DemoCore())
        for permission in asked { vm.apply(.permission(permission: permission, status: .notDetermined)) }
        withVoiceOver {
            let window = show(VStack { ForEach(asked, id: \.self) { PermissionRow(viewModel: vm, permission: $0) } })
            defer { window.orderOut(nil) }
            XCTAssertEqual(
                told(.button, "accessibilityLabel", in: window),
                ["Allow: Screen Recording", "Allow: Accessibility", "Allow: Microphone"]
            )
        }
    }
}

private func frame(of element: NSObject) -> CGRect {
    (element.value(forKey: "accessibilityFrame") as? NSValue)?.rectValue ?? .null
}
