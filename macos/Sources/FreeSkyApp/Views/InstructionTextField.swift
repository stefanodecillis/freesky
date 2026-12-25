import AppKit
import SwiftUI

/// Multi-line instruction composer:
/// - Return sends
/// - Shift+Return inserts a newline
/// - Escape clears what is written on the desktop, then minimises when idle
/// - Command+D toggles voice and typing
struct InstructionTextField: View {
    @Binding var text: String
    /// Shown while there is no text: what one can do here, or what is going on.
    let hint: String
    let isHintStrong: Bool
    let isFocusAllowed: Bool
    let onSend: () -> Void
    let onEscape: () -> Void
    let onToggleVoice: () -> Void

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    var body: some View {
        ZStack(alignment: .leading) {
            if text.isEmpty {
                Text(hint)
                    .font(.system(size: 14))
                    .foregroundStyle(Color.white.opacity(isHintStrong ? 1 : 0.62))
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .help(hint)
                    .allowsHitTesting(false)
                    .id(hint)
                    .transition(.asymmetric(insertion: .opacity.combined(with: .offset(y: 5)), removal: .opacity))
            }
            if isStaticPreviewRender {
                Text(text).font(.system(size: 14)).foregroundStyle(Color.white).fixedSize(horizontal: false, vertical: true)
            } else {
                LiveInstructionTextView(
                    text: $text,
                    isFocusAllowed: isFocusAllowed,
                    onSend: onSend,
                    onEscape: onEscape,
                    onToggleVoice: onToggleVoice
                )
                .fixedSize(horizontal: false, vertical: true)
                .frame(minHeight: 22, maxHeight: 90)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .clipped()
        .animation(reduceMotion || isStaticPreviewRender ? nil : .easeOut(duration: 0.2), value: hint)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Strings.Panel.inputLabel)
        .accessibilityValue(text.isEmpty ? hint : text)
    }
}

private struct LiveInstructionTextView: NSViewRepresentable {
    @Binding var text: String
    let isFocusAllowed: Bool
    let onSend: () -> Void
    let onEscape: () -> Void
    let onToggleVoice: () -> Void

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
        textView.onSend = { coordinator.parent.onSend() }
        textView.onEscape = { coordinator.parent.onEscape() }
        textView.onToggleVoice = { coordinator.parent.onToggleVoice() }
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
    var onSend: (() -> Void)?
    var onEscape: (() -> Void)?
    var onToggleVoice: (() -> Void)?

    override func keyDown(with event: NSEvent) {
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)

        if flags == .command, event.charactersIgnoringModifiers?.lowercased() == "d" {
            onToggleVoice?()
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

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let flags = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if flags == .command, event.charactersIgnoringModifiers?.lowercased() == "d" {
            onToggleVoice?()
            return true
        }
        return super.performKeyEquivalent(with: event)
    }
}
