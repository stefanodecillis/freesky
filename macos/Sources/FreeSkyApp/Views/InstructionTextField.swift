import AppKit
import SwiftUI

/// Multi-line instruction composer:
/// - Return sends
/// - Shift+Return inserts a newline
/// - Escape minimises when idle
/// - Command+D toggles voice and typing
public struct InstructionTextField: View {
    @Binding var text: String
    let placeholder: String
    let canEscapeMinimise: Bool
    let isFocusAllowed: Bool
    let onSend: () -> Void
    let onMinimise: () -> Void
    let onToggleVoice: () -> Void

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    public init(
        text: Binding<String>,
        placeholder: String,
        canEscapeMinimise: Bool,
        isFocusAllowed: Bool,
        onSend: @escaping () -> Void,
        onMinimise: @escaping () -> Void,
        onToggleVoice: @escaping () -> Void
    ) {
        self._text = text
        self.placeholder = placeholder
        self.canEscapeMinimise = canEscapeMinimise
        self.isFocusAllowed = isFocusAllowed
        self.onSend = onSend
        self.onMinimise = onMinimise
        self.onToggleVoice = onToggleVoice
    }

    public var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)
        Group {
            if isStaticPreviewRender {
                staticPreviewBody(palette: palette)
            } else {
                ZStack(alignment: .topLeading) {
                    if text.isEmpty {
                        Text(placeholder)
                            .font(.system(size: 13))
                            .foregroundStyle(palette.secondaryText)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 7)
                            .allowsHitTesting(false)
                    }
                    LiveInstructionTextView(
                        text: $text,
                        canEscapeMinimise: canEscapeMinimise,
                        isFocusAllowed: isFocusAllowed,
                        onSend: onSend,
                        onMinimise: onMinimise,
                        onToggleVoice: onToggleVoice
                    )
                    .frame(minHeight: 30, maxHeight: 82)
                }
            }
        }
        .background(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(palette.inputSurface)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(palette.border, lineWidth: palette.borderWidth)
        )
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Strings.Panel.inputPlaceholder)
    }

    @ViewBuilder
    private func staticPreviewBody(palette: SurfacePalette) -> some View {
        HStack(alignment: .top, spacing: 0) {
            if text.isEmpty {
                Text(placeholder)
                    .font(.system(size: 13))
                    .foregroundStyle(palette.secondaryText)
            } else {
                Text(text)
                    .font(.system(size: 13))
                    .foregroundStyle(palette.primaryText)
                    .fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 7)
        .frame(minHeight: 32, alignment: .topLeading)
    }
}

private struct LiveInstructionTextView: NSViewRepresentable {
    @Binding var text: String
    let canEscapeMinimise: Bool
    let isFocusAllowed: Bool
    let onSend: () -> Void
    let onMinimise: () -> Void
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
        textView.font = NSFont.systemFont(ofSize: 13)
        textView.textColor = .labelColor
        textView.insertionPointColor = .controlAccentColor
        textView.textContainerInset = NSSize(width: 4, height: 6)
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = false
        textView.autoresizingMask = [.width]
        textView.textContainer?.widthTracksTextView = true
        textView.setAccessibilityLabel(Strings.Panel.inputPlaceholder)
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

    private func applyCallbacks(to textView: FreeSkyNSTextView, coordinator: Coordinator) {
        textView.onSend = { coordinator.parent.onSend() }
        textView.onEscape = {
            if coordinator.parent.canEscapeMinimise {
                coordinator.parent.onMinimise()
            }
        }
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
