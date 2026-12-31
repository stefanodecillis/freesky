import AppKit
import FreeSkyKit
import SwiftUI

/// Stands beside System Settings while the owner allows something there, and has FreeSky itself to drag into the
/// list. For Screen Recording macOS leaves it to a process of its own to put an application there. That one can
/// still know the application by an identifier it had before, or put nothing there, and then it is missing.
@MainActor
final class PermissionGuideController {
    /// After so long without System Settings the owner is doing something else.
    static let patience: TimeInterval = 300
    /// Once it is allowed, only the question for the password may still be in front.
    static let patienceWhenAllowed: TimeInterval = 5

    /// Where System Settings is while it is in front.
    var settingsWindow: @MainActor () -> Rect? = SystemSettings.windowInFront
    var newWindow: () -> NSWindow = {
        // System Settings has to stay in front, also when the owner clicks here.
        NSPanel(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
    }
    var onBack: () -> Void = {}

    private let viewModel: AppViewModel
    private let tracker: OwnWindowTracker
    private let app: URL
    private var permission: Permission?
    private var window: NSWindow?
    private var following: Task<Void, Never>?
    private var lastSeen = Date.distantPast
    private var lastPolled = Date.distantPast

    init(viewModel: AppViewModel, tracker: OwnWindowTracker, app: URL) {
        self.viewModel = viewModel
        self.tracker = tracker
        self.app = app
    }

    var isShown: Bool { window?.isVisible == true }
    private var isAllowed: Bool { permission.map { viewModel.permissions[$0] == .granted } ?? false }

    func begin(_ permission: Permission) {
        end()
        // For the microphone macOS has no list to drag into, and what is no application cannot be on one.
        guard permission != .microphone, app.pathExtension == "app" else { return }
        self.permission = permission
        lastSeen = .now
        following = Task { [weak self] in
            while !Task.isCancelled, let pause = self?.follow() { try? await Task.sleep(for: pause) }
        }
    }

    func end() {
        following?.cancel()
        following = nil
        permission = nil
        guard let window else { return }
        self.window = nil
        window.orderOut(nil)
        tracker.unregister(window)
    }

    /// Says when to look again. Nil if there is nothing more to wait for.
    @discardableResult
    func follow(now: Date = .now) -> Duration? {
        guard let permission else { return nil }
        if now.timeIntervalSince(lastPolled) >= 1 {
            lastPolled = now
            Task { [viewModel] in await viewModel.onPollPermissions?() }
        }
        guard let settings = settingsWindow() else {
            if isShown {
                window?.orderOut(nil)
                tracker.publishCurrentFrames()
            }
            guard now.timeIntervalSince(lastSeen) <= (isAllowed ? Self.patienceWhenAllowed : Self.patience) else {
                end()
                return nil
            }
            return .milliseconds(250)
        }
        lastSeen = now
        show(permission, beside: CoordinateSpaceConverter.topLeftToAppKit(
            rect: settings, primaryDisplayHeight: OwnWindowTracker.primaryDisplayHeight()
        ))
        return .milliseconds(50)
    }

    private func show(_ permission: Permission, beside settings: CGRect) {
        let window = self.window ?? makeWindow(permission)
        let screen = NSScreen.screens.max { $0.frame.shared(with: settings) < $1.frame.shared(with: settings) }
        let place = Self.place(window.frame.size, beside: settings, in: screen?.visibleFrame ?? settings)
        if window.frame.origin != place { window.setFrameOrigin(place) }
        guard !window.isVisible else { return }
        window.orderFrontRegardless()
        tracker.publishCurrentFrames()
    }

    private func makeWindow(_ permission: Permission) -> NSWindow {
        let window = newWindow()
        let view = PermissionGuideView(
            viewModel: viewModel, permission: permission, app: app, icon: NSWorkspace.shared.icon(forFile: app.path),
            onBack: { [weak self] in
                self?.end()
                self?.onBack()
            },
            onClose: { [weak self] in self?.end() }
        )
        window.contentView = FirstClickHostingView(rootView: view)
        window.setContentSize(PermissionGuideView.size)
        window.level = .floating
        window.collectionBehavior = [.canJoinAllSpaces, .ignoresCycle]
        window.isOpaque = false
        window.backgroundColor = .clear
        window.hasShadow = true
        window.hidesOnDeactivate = false
        window.isReleasedWhenClosed = false
        tracker.register(window)
        self.window = window
        viewModel.onAnnounce?(
            [Strings.Permissions.guide, Strings.Permissions.guideDetail(permission), Strings.Permissions.guideWithoutPointer]
                .joined(separator: ". "), false
        )
        return window
    }

    /// Below it, from where the way into the list is short, else beside or above it. If there is no room at all,
    /// it covers the lower edge.
    static func place(_ size: CGSize, beside settings: CGRect, in screen: CGRect) -> CGPoint {
        let gap: CGFloat = 12
        func inside(_ value: CGFloat, _ low: CGFloat, _ high: CGFloat) -> CGFloat { max(low, min(value, high)) }
        let x = inside(settings.midX - size.width / 2, screen.minX, screen.maxX - size.width).rounded()
        let y = inside(settings.midY - size.height / 2, screen.minY, screen.maxY - size.height).rounded()
        let places = [
            CGPoint(x: x, y: settings.minY - gap - size.height),
            CGPoint(x: settings.maxX + gap, y: y),
            CGPoint(x: settings.minX - gap - size.width, y: y),
            CGPoint(x: x, y: settings.maxY + gap),
        ]
        return places.first { screen.contains(CGRect(origin: $0, size: size)) }
            ?? CGPoint(x: x, y: max(settings.minY, screen.minY) + gap)
    }
}

private extension CGRect {
    func shared(with other: CGRect) -> CGFloat {
        let both = intersection(other)
        return both.isNull ? 0 : both.width * both.height
    }
}

/// The first click counts, also while another application has the keyboard.
private final class FirstClickHostingView<Content: View>: NSHostingView<Content> {
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
}
