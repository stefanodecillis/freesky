import AppKit
import FreeSkyKit
import SwiftUI

/// What to do in System Settings, then that it is done and the way back: FreeSky is not in the Dock, and its window
/// may be covered.
struct PermissionGuideView: View {
    static let size = CGSize(width: 420, height: 88)

    let viewModel: AppViewModel
    let permission: Permission
    let app: URL
    let icon: NSImage
    let onBack: () -> Void
    let onClose: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        let isAllowed = viewModel.permissions[permission] == .granted
        let shape = RoundedRectangle(cornerRadius: 16, style: .continuous)
        HStack(spacing: 14) {
            if isAllowed {
                Image(systemName: "checkmark.circle.fill")
                    .font(.system(size: 34))
                    .foregroundStyle(.green)
                    .frame(width: 60, height: 60)
                    .accessibilityHidden(true)
                Text(Strings.Permissions.allowed(permission)).font(.headline)
                Spacer(minLength: 8)
                Button(Strings.Permissions.back, action: onBack).leadingButton().controlSize(.large)
            } else {
                AppTile(app: app, icon: icon)
                RowLabel(Strings.Permissions.guide, Strings.Permissions.guideDetail(permission))
                Spacer(minLength: 8)
                Button(action: onClose) {
                    Image(systemName: "xmark")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(.explanation)
                        .frame(width: 24, height: 24)
                }
                .buttonStyle(.round)
                .help(Strings.Permissions.closeGuide)
                .accessibilityLabel(Strings.Permissions.closeGuide)
            }
        }
        .padding(14)
        .frame(width: Self.size.width, height: Self.size.height)
        .background(shape.fill(Color(nsColor: .windowBackgroundColor)))
        .overlay(shape.strokeBorder(Color.primary.opacity(0.12), lineWidth: 1))
        .animation(reduceMotion ? nil : .easeOut(duration: 0.2), value: isAllowed)
    }
}

/// FreeSky, to be taken hold of.
private struct AppTile: View {
    let app: URL
    let icon: NSImage
    /// A picture would show that something of AppKit is missing.
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    var body: some View {
        Image(nsImage: icon)
            .resizable()
            .interpolation(.high)
            .frame(width: 48, height: 48)
            .frame(width: 60, height: 60)
            .background(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .strokeBorder(Color.primary.opacity(0.35), style: StrokeStyle(lineWidth: 1.5, dash: [4, 3]))
            )
            .overlay { if !isStaticPreviewRender { DragHandle(app: app, icon: icon) } }
            .accessibilityElement()
            .accessibilityLabel(Strings.Permissions.tile)
            .accessibilityHint(Strings.Permissions.guideWithoutPointer)
    }
}

private struct DragHandle: NSViewRepresentable {
    let app: URL
    let icon: NSImage

    func makeNSView(context: Context) -> DragHandleView { DragHandleView(app: app, icon: icon) }
    func updateNSView(_ view: DragHandleView, context: Context) {}
}

/// Gives the application away as Finder does. SwiftUI would begin no drag in a window that is not active.
final class DragHandleView: NSView, NSDraggingSource {
    private let app: URL
    private let icon: NSImage

    init(app: URL, icon: NSImage) {
        self.app = app
        self.icon = icon
        super.init(frame: .zero)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    var item: NSDraggingItem {
        let item = NSDraggingItem(pasteboardWriter: app as NSURL)
        item.setDraggingFrame(bounds.insetBy(dx: 6, dy: 6), contents: icon)
        return item
    }

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func resetCursorRects() { addCursorRect(bounds, cursor: .openHand) }
    /// Else the drag would not be reported to this view.
    override func mouseDown(with event: NSEvent) {}

    override func mouseDragged(with event: NSEvent) {
        beginDraggingSession(with: [item], event: event, source: self)
    }

    func draggingSession(
        _ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext
    ) -> NSDragOperation {
        operations(outside: context == .outsideApplication)
    }

    /// The list in System Settings takes nothing but a copy, though it copies nothing.
    func operations(outside: Bool) -> NSDragOperation { outside ? .copy : [] }
}
