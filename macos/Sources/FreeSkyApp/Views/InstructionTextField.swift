import AppKit
import SwiftUI

/// Multi-line instruction composer:
/// - Return sends
/// - Shift+Return inserts a newline
/// - Escape clears what is written on the desktop, then minimises when idle
/// - Command+D toggles voice and typing
struct InstructionTextField: View {
    @Binding var text: String
    /// What one can do here, or what is going on.
    let hint: String
    /// While there are no words. Spaces alone are none.
    let showsHint: Bool
    let isFocusAllowed: Bool
    /// It was clicked.
    let onPress: () -> Void
    let onSend: () -> Void
    let onEscape: () -> Void
    /// An answer on the screen gets the keyboard.
    let onRead: () -> Void
    let onFiles: ([URL]) -> Void
    let onFilesOver: (Bool) -> Void
    let onToggleVoice: () -> Void
    let onDragChanged: () -> Void
    let onDragEnded: () -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    var body: some View {
        ZStack(alignment: .leading) {
            ZStack(alignment: .leading) {
                Text(hint)
                    .font(.system(size: 14))
                    .foregroundStyle(Color.white.opacity(0.62))
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .help(hint)
                    .id(hint)
                    .transition(.swap(from: 5, isAnimated: !reduceMotion && !isStaticPreviewRender))
            }
            .allowsHitTesting(false)
            // Gone with the first letter, not after it.
            .opacity(showsHint ? 1 : 0)
            .animation(nil, value: showsHint)
            if isStaticPreviewRender {
                Text(text).font(.system(size: 14)).foregroundStyle(Color.white).fixedSize(horizontal: false, vertical: true)
            } else {
                LiveInstructionTextView(
                    text: $text,
                    isFocusAllowed: isFocusAllowed,
                    onPress: onPress,
                    onSend: onSend,
                    onEscape: onEscape,
                    onRead: onRead,
                    onFiles: onFiles,
                    onFilesOver: onFilesOver,
                    onToggleVoice: onToggleVoice,
                    onDragChanged: onDragChanged,
                    onDragEnded: onDragEnded
                )
                .fixedSize(horizontal: false, vertical: true)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .clipped()
        .animation(reduceMotion || isStaticPreviewRender ? nil : .easeOut(duration: 0.2), value: hint)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Strings.Panel.inputLabel)
        .accessibilityValue(showsHint ? hint : text)
    }
}

private struct LiveInstructionTextView: NSViewRepresentable {
    @Binding var text: String
    let isFocusAllowed: Bool
    let onPress: () -> Void
    let onSend: () -> Void
    let onEscape: () -> Void
    /// An answer on the screen gets the keyboard.
    let onRead: () -> Void
    let onFiles: ([URL]) -> Void
    let onFilesOver: (Bool) -> Void
    let onToggleVoice: () -> Void
    let onDragChanged: () -> Void
    let onDragEnded: () -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator(parent: self)
    }

    func makeNSView(context: Context) -> NSScrollView {
        let scrollView = NSScrollView()
        scrollView.hasVerticalScroller = false
        scrollView.hasHorizontalScroller = false
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder

        let textView = FreeSkyNSTextView()
        textView.delegate = context.coordinator
        textView.isRichText = false
        textView.importsGraphics = false
        textView.allowsUndo = true
        textView.drawsBackground = false
        textView.font = NSFont.systemFont(ofSize: 14)
        textView.textColor = .white
        textView.insertionPointColor = NSColor(BarStyle.lightViolet)
        textView.textContainerInset = NSSize(width: 0, height: 2)
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = false
        textView.autoresizingMask = [.width]
        textView.textContainer?.widthTracksTextView = true
        // The hint begins where the text will.
        textView.textContainer?.lineFragmentPadding = 0
        textView.setAccessibilityLabel(Strings.Panel.inputLabel)
        textView.string = text
        applyCallbacks(to: textView, coordinator: context.coordinator)

        scrollView.documentView = textView
        return scrollView
    }

    func updateNSView(_ scrollView: NSScrollView, context: Context) {
        context.coordinator.parent = self
        guard let textView = scrollView.documentView as? FreeSkyNSTextView else { return }
        if textView.string != text {
            textView.string = text
        }
        applyCallbacks(to: textView, coordinator: context.coordinator)
        if !isFocusAllowed, textView.window?.firstResponder === textView {
            textView.window?.makeFirstResponder(nil)
        }
    }

    /// As high as its text, up to the limit, and from there on it scrolls.
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSScrollView, context: Context) -> CGSize? {
        guard let width = proposal.width, width.isFinite, width > 0,
              let textView = nsView.documentView as? NSTextView,
              let container = textView.textContainer, let layout = textView.layoutManager
        else { return nil }
        container.size = NSSize(width: width, height: .greatestFiniteMagnitude)
        layout.ensureLayout(for: container)
        let height = layout.usedRect(for: container).height + 2 * textView.textContainerInset.height
        return CGSize(width: width, height: min(90, max(22, ceil(height))))
    }

    private func applyCallbacks(to textView: FreeSkyNSTextView, coordinator: Coordinator) {
        textView.onPress = { coordinator.parent.onPress() }
        textView.onSend = { coordinator.parent.onSend() }
        textView.onEscape = { coordinator.parent.onEscape() }
        textView.onRead = { coordinator.parent.onRead() }
        textView.onFiles = { coordinator.parent.onFiles($0) }
        textView.onFilesOver = { coordinator.parent.onFilesOver($0) }
        textView.onToggleVoice = { coordinator.parent.onToggleVoice() }
        textView.onDragChanged = { coordinator.parent.onDragChanged() }
        textView.onDragEnded = { coordinator.parent.onDragEnded() }
    }

    @MainActor
    final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: LiveInstructionTextView

        init(parent: LiveInstructionTextView) {
            self.parent = parent
        }

        func textDidChange(_ notification: Notification) {
            guard let textView = notification.object as? NSTextView else { return }
            if parent.text != textView.string {
                parent.text = textView.string
            }
        }
    }
}

private final class FreeSkyNSTextView: NSTextView {
    var onPress: (() -> Void)?
    var onSend: (() -> Void)?
    var onEscape: (() -> Void)?
    var onRead: (() -> Void)?
    var onFiles: (([URL]) -> Void)?
    var onFilesOver: ((Bool) -> Void)?
    var onToggleVoice: (() -> Void)?
    var onDragChanged: (() -> Void)?
    var onDragEnded: (() -> Void)?
    private var pressedAt: NSPoint?
    private var isDragging = false

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        (window as? FreeSkyNSPanel)?.field = self
    }

    /// The first click counts, also while another application has the keyboard.
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool {
        true
    }

    /// Without text there is nothing to select, and most of the bar is this field: it is moved here.
    override func mouseDown(with event: NSEvent) {
        onPress?()
        guard string.isEmpty else {
            super.mouseDown(with: event)
            return
        }
        window?.makeFirstResponder(self)
        pressedAt = NSEvent.mouseLocation
    }

    override func mouseDragged(with event: NSEvent) {
        guard let pressedAt else {
            super.mouseDragged(with: event)
            return
        }
        let now = NSEvent.mouseLocation
        if isDragging || hypot(now.x - pressedAt.x, now.y - pressedAt.y) >= 4 {
            isDragging = true
            onDragChanged?()
        }
    }

    override func mouseUp(with event: NSEvent) {
        guard pressedAt != nil else {
            super.mouseUp(with: event)
            return
        }
        pressedAt = nil
        if isDragging {
            isDragging = false
            onDragEnded?()
        }
    }

    override func keyDown(with event: NSEvent) {
        // Return and Escape belong to an input method while it proposes something, for instance for Japanese.
        if hasMarkedText() {
            super.keyDown(with: event)
            return
        }
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)

        if flags == .command, event.charactersIgnoringModifiers?.lowercased() == "d" {
            onToggleVoice?()
            return
        }

        if event.keyCode == 97 { // F6, as in other apps with several parts
            onRead?()
            return
        }

        if event.keyCode == 53 { // Escape
            onEscape?()
            return
        }

        if event.keyCode == 36 || event.keyCode == 76 { // Return / Keypad Enter
            if flags.contains(.shift) {
                insertNewline(nil)
            } else {
                onSend?()
            }
            return
        }

        super.keyDown(with: event)
    }

    private func files(_ sender: any NSDraggingInfo) -> [URL] {
        sender.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
    }

    override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation {
        guard !files(sender).isEmpty else { return super.draggingEntered(sender) }
        onFilesOver?(true)
        return .copy
    }

    override func draggingExited(_ sender: (any NSDraggingInfo)?) {
        onFilesOver?(false)
        super.draggingExited(sender)
    }

    override func draggingUpdated(_ sender: any NSDraggingInfo) -> NSDragOperation {
        files(sender).isEmpty ? super.draggingUpdated(sender) : .copy
    }

    override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
        let files = files(sender)
        guard !files.isEmpty else { return super.performDragOperation(sender) }
        onFilesOver?(false)
        onFiles?(files)
        return true
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if flags == .command, event.charactersIgnoringModifiers?.lowercased() == "d" {
            onToggleVoice?()
            return true
        }
        return super.performKeyEquivalent(with: event)
    }
}
