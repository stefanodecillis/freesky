import FreeSkyKit
import SwiftUI

/// Whether the bar is out. The controller changes it with an animation when the window is there.
@MainActor
@Observable
final class BarPresentation {
    var isOpen: Bool

    init(isOpen: Bool = true) {
        self.isOpen = isOpen
    }
}

/// The bar: one dark pill to type or speak to, with a small label below it when there is something to
/// say. While the agent works it is only a small sign with two buttons, one for the microphone and one that
/// stops, until somebody comes to it.
struct FloatingPanelView: View {
    nonisolated static let pillWidth: CGFloat = 300
    nonisolated static let pillHeight: CGFloat = 40

    private struct Measures: Equatable {
        let width, height, button: CGFloat

        static let full = Measures(
            width: FloatingPanelView.pillWidth, height: FloatingPanelView.pillHeight, button: 28
        )
        static let small = Measures(width: 134, height: 30, button: 24)
        /// With the meter in it.
        static let smallListening = Measures(width: 168, height: 30, button: 24)

        /// The small bar is as wide as its one word needs. Inside an application it says more than
        /// "Working", but never more than the open bar has room for.
        func with(sign: String) -> Measures {
            guard sign != Strings.Bar.working else { return self }
            let font = NSFont.systemFont(ofSize: 12.5, weight: .semibold)
            let longer = (sign as NSString).size(withAttributes: [.font: font]).width
                - (Strings.Bar.working as NSString).size(withAttributes: [.font: font]).width
            return Measures(
                width: min(FloatingPanelView.pillWidth, width + max(0, longer.rounded(.up))), height: height, button: button
            )
        }

        /// The round button has the same centre as the end of the pill.
        var inset: CGFloat { (height - button) / 2 }
    }

    /// Around the pill, for its shadow and for the small button at its corner.
    static let margin: CGFloat = 14
    static let width = pillWidth + 2 * margin
    private static let reach: CGFloat = 8

    @Bindable var viewModel: AppViewModel
    let presentation: BarPresentation
    let onDragChanged: (() -> Void)?
    let onDragEnded: (() -> Void)?

    @Environment(\.controlActiveState) private var activeState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender
    @State private var isHovered = false
    /// The pointer rests on the word of the small bar, or did, and is still at the bar.
    @State private var isOpened = false
    /// A file is about to be dropped on it.
    @State private var isFileOver = false
    @State private var resting: Task<Void, Never>?

    init(
        viewModel: AppViewModel,
        presentation: BarPresentation = BarPresentation(),
        onDragChanged: (() -> Void)? = nil,
        onDragEnded: (() -> Void)? = nil
    ) {
        self.viewModel = viewModel
        self.presentation = presentation
        self.onDragChanged = onDragChanged
        self.onDragEnded = onDragEnded
    }

    private var hasText: Bool {
        !viewModel.draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        let bar = viewModel.bar
        let isOpen = presentation.isOpen
        VStack(spacing: 7) {
            pill(bar)
                .overlay(alignment: .topLeading) {
                    CornerButton(label: Strings.Panel.minimise, isShown: isHovered && isOpen) { viewModel.minimisePanel() }
                        .offset(x: -7, y: -7)
                }
                .opacity(isOpen ? 1 : 0)
                // With the button at its corner, but not with the empty room beside the small one.
                .padding(Self.reach)
                .onPointer { isInside in
                    isHovered = isInside
                    if !isInside { close() }
                }
                .padding(-Self.reach)
            if let caption = bar.caption, isOpen {
                captionLabel(caption)
                    .id(caption.id)
                    .transition(.swap(from: -6, isAnimated: isAnimated))
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(Self.margin)
        .frame(width: Self.width, alignment: .top)
        .onChange(of: isOpen) { if !isOpen { isHovered = false; close() } }
        .animation(motion(.easeOut(duration: 0.18)), value: bar.caption?.id)
        .environment(\.colorScheme, .dark)
        // The window may be higher than this for a moment. The pill stays at the top of it.
        .frame(maxHeight: .infinity, alignment: .top)
    }

    /// Whoever comes to its word needs all of it. Not whoever is on the way to its buttons, which would move
    /// away from under the pointer.
    private func rest(isInside: Bool) {
        resting?.cancel()
        guard isInside else { return }
        resting = Task {
            try? await Task.sleep(for: .seconds(0.22))
            if !Task.isCancelled { isOpened = true }
        }
    }

    private func close() {
        resting?.cancel()
        isOpened = false
    }

    /// Whoever comes to it, or is typing, needs all of it.
    private var isSmall: Bool {
        viewModel.bar.mode == .working && !isOpened && viewModel.draftText.isEmpty && !viewModel.canPanelKeepFocus
    }

    private var isAnimated: Bool { !reduceMotion && !isStaticPreviewRender }

    private func motion(_ animation: Animation) -> Animation? {
        isAnimated ? animation : nil
    }

    // MARK: - Pill

    private func pill(_ bar: BarState) -> some View {
        let isSmall = self.isSmall
        let showsMeter = viewModel.showsMeter
        let measures = isSmall ? (showsMeter ? Measures.smallListening : .small).with(sign: viewModel.workingSign) : .full
        let shape = RoundedRectangle(cornerRadius: measures.height / 2, style: .continuous)
        let isKey = activeState == .key
        // With several lines of text the buttons stay in the lower corner.
        return HStack(alignment: .bottom, spacing: 8) {
            if isSmall {
                sign(height: measures.button)
            } else {
                InstructionTextField(
                    text: $viewModel.draftText,
                    hint: bar.hint,
                    isFocusAllowed: viewModel.canPanelKeepFocus,
                    onPress: { viewModel.startTyping() },
                    onSend: { viewModel.submitDraft() },
                    onEscape: { viewModel.escape() },
                    onRead: { viewModel.onReadAnswer?() },
                    onFiles: { viewModel.add(files: $0) },
                    onFilesOver: { isFileOver = $0 },
                    onToggleVoice: { viewModel.toggleMicrophone() },
                    onDragChanged: { onDragChanged?() },
                    onDragEnded: { onDragEnded?() }
                )
                .frame(minHeight: measures.button)
                .transition(.swap(isAnimated: isAnimated))
            }
            if showsMeter {
                ListeningMeter(viewModel: viewModel)
                    .frame(height: measures.button)
                    .transition(.swap(isAnimated: isAnimated))
            }
            if bar.mode == .working, hasText {
                // The button beside the microphone stops. This is how a correction is sent.
                // A key, and not one more button.
                Text("↩")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(Color.white.opacity(0.72))
                    .padding(.horizontal, 5)
                    .padding(.vertical, 1)
                    .overlay(RoundedRectangle(cornerRadius: 4, style: .continuous).strokeBorder(Color.white.opacity(0.4), lineWidth: 1))
                    .frame(height: measures.button)
                    .help(Strings.Bar.returnSends)
                    .accessibilityLabel(Strings.Bar.returnSends)
            }
            microphoneButton(size: measures.button)
            if let action = bar.action(hasText: hasText) {
                mainButton(action, size: measures.button).transition(.scale(scale: 0.6).combined(with: .opacity))
            }
        }
        .padding(.leading, isSmall ? 12 : 14)
        .padding(.trailing, measures.inset)
        .padding(.vertical, measures.inset)
        .frame(width: measures.width)
        // It opens out of a dot and closes into one. What is in it is uncovered, not squeezed.
        .frame(width: presentation.isOpen ? measures.width : 56)
        .clipShape(shape)
        .background(shape.fill(BarStyle.surface).shadow(color: .black.opacity(0.35), radius: 6, y: 2))
        .overlay(shape.strokeBorder(
            isFileOver ? BarStyle.lightViolet
                : BarStyle.border(bar.mode, isKey: isKey, isHighRisk: viewModel.pendingConfirmation?.risk.isHigh == true),
            lineWidth: isFileOver ? 3 : 1.25
        ))
        .contentShape(shape)
        .modifier(FileDrop(onFiles: { viewModel.add(files: $0) }, onHover: { isFileOver = $0 }))
        .gesture(
            DragGesture(minimumDistance: 4)
                .onChanged { _ in onDragChanged?() }
                .onEnded { _ in onDragEnded?() }
        )
        .animation(motion(.easeOut(duration: 0.22)), value: bar.mode)
        .animation(motion(.spring(duration: 0.28, bounce: 0.1)), value: isSmall)
        .animation(motion(.easeOut(duration: 0.16)), value: hasText)
        .animation(motion(.easeOut(duration: 0.2)), value: showsMeter)
    }

    /// All that the bar says of a task. What the agent does can be seen.
    private func sign(height: CGFloat) -> some View {
        Text(viewModel.workingSign)
            .font(.system(size: 12.5, weight: .semibold))
            .foregroundStyle(Color.white)
            .lineLimit(1)
            .truncationMode(.middle)
            .fixedSize(horizontal: viewModel.insideApp == nil, vertical: true)
            .frame(height: height)
            .overlay(PassingShade())
            .frame(maxWidth: .infinity, alignment: .leading)
            .onPointer(rest)
            .transition(.swap(isAnimated: isAnimated))
            // For whoever has no pointer to come with.
            .accessibilityAddTraits(.isButton)
            .accessibilityHint(Strings.Bar.talk)
            .accessibilityAction { viewModel.startTyping() }
    }

    /// Mutes and unmutes, whatever else is going on. Never filled like the main button: nobody has to press
    /// it to talk.
    private func microphoneButton(size: CGFloat) -> some View {
        let isOn = viewModel.capturingMicrophone
        return roundButton(
            isOn ? "mic.fill" : "mic.slash", label: isOn ? Strings.Panel.mute : Strings.Panel.unmute,
            isFilled: false, size: size
        ) {
            viewModel.toggleMicrophone()
        }
        .opacity(isOn ? 1 : 0.6)
    }

    private func mainButton(_ action: BarState.Action, size: CGFloat) -> some View {
        let (symbol, label): (String, String) = switch action {
        case .send: ("arrow.up", Strings.Panel.send)
        case .stop: ("stop.fill", Strings.Panel.stop)
        case .resume: ("play.fill", Strings.Panel.resume)
        }
        return roundButton(symbol, label: label, isFilled: true, size: size) {
            switch action {
            case .send: viewModel.submitDraft()
            case .stop: viewModel.stopTask()
            case .resume: viewModel.resumeTask()
            }
        }
    }

    private func roundButton(
        _ symbol: String, label: String, isFilled: Bool, size: CGFloat, action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: (size < 28 ? 20 : size) * (symbol == "stop.fill" ? 0.4 : 0.5), weight: .semibold))
                .contentTransition(.symbolEffect(.replace))
                .foregroundStyle(isFilled ? BarStyle.ink : Color.white)
                .frame(width: size, height: size)
                .background(Circle().fill(Color.white.opacity(isFilled ? 1 : 0)))
        }
        // Up to the edge of the small bar, because whoever wants to stop is in a hurry.
        .buttonStyle(.onDark(isFilled: isFilled, reach: size < 28 ? 3 : 0))
        .help(label)
        .accessibilityLabel(label)
    }

    // MARK: - Label

    private func captionLabel(_ caption: BarState.Caption) -> some View {
        HStack(alignment: .top, spacing: 6) {
            VStack(alignment: .leading, spacing: 2) {
                Text(caption.text)
                    .font(.system(size: 12.5))
                    .foregroundStyle(Color.white)
                    .lineLimit(8)
                if let detail = caption.detail {
                    Text(detail)
                        .font(.system(size: 11.5))
                        .foregroundStyle(Color.white.opacity(0.72))
                        .lineLimit(5)
                }
                if let button = caption.button { captionButton(button).padding(.vertical, 4) }
            }
            .fixedSize(horizontal: false, vertical: true)
            Button {
                switch caption.kind {
                case .word: viewModel.dismissWord()
                case .listening: viewModel.dismissListening()
                case .problem:
                    viewModel.dismissProblem()
                    viewModel.hotKeyWarning = nil
                }
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 8.5, weight: .bold))
                    .foregroundStyle(Color.white)
                    .frame(width: 20, height: 20)
            }
            .buttonStyle(.onDark(isFilled: false, reach: 3))
            .help(Strings.Panel.dismissProblem)
            .accessibilityLabel(Strings.Panel.dismissProblem)
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 5)
        .background(RoundedRectangle(cornerRadius: 13, style: .continuous).fill(BarStyle.surface))
        .overlay(
            RoundedRectangle(cornerRadius: 13, style: .continuous)
                .strokeBorder(caption.isProblem ? BarStyle.red.opacity(0.9) : Color.white.opacity(0.14), lineWidth: 1)
        )
        .frame(maxWidth: Self.pillWidth - 20)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("bar-caption")
    }

    private func captionButton(_ button: ListeningButton) -> some View {
        let title = Strings.OnDevice.title(button)
        return Button { viewModel.press(button) } label: {
            Text(title)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(BarStyle.ink)
                .padding(.horizontal, 11)
                .padding(.vertical, 4)
                .background(Capsule().fill(Color.white))
        }
        .buttonStyle(.onDark(isFilled: true, reach: 3))
        .accessibilityLabel(Strings.OnDevice.label(title))
    }
}

/// Not in a picture, which would show a yellow sign in its place.
private struct FileDrop: ViewModifier {
    let onFiles: ([URL]) -> Void
    let onHover: (Bool) -> Void
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    func body(content: Content) -> some View {
        if isStaticPreviewRender {
            content
        } else {
            content.dropDestination(for: URL.self) { files, _ in
                onFiles(files)
                return files.contains(where: \.isFileURL)
            } isTargeted: { onHover($0) }
        }
    }
}
