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
/// say. While the agent works it is only a small sign with a button that stops, until somebody comes to it.
struct FloatingPanelView: View {
    nonisolated static let pillWidth: CGFloat = 300
    nonisolated static let pillHeight: CGFloat = 40

    private struct Measures: Equatable {
        let width, height, button: CGFloat

        static let full = Measures(
            width: FloatingPanelView.pillWidth, height: FloatingPanelView.pillHeight, button: 28
        )
        static let small = Measures(width: 118, height: 30, button: 20)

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
                .onPointer { isHovered = $0 }
                .padding(-Self.reach)
            if let caption = bar.caption, isOpen {
                captionLabel(caption)
                    .id(caption.text)
                    .transition(.swap(from: -6, isAnimated: isAnimated))
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(Self.margin)
        .frame(width: Self.width, alignment: .top)
        .onChange(of: isOpen) { if !isOpen { isHovered = false } }
        .animation(motion(.easeOut(duration: 0.18)), value: bar.caption)
        .environment(\.colorScheme, .dark)
        // The window may be higher than this for a moment. The pill stays at the top of it.
        .frame(maxHeight: .infinity, alignment: .top)
    }

    /// Whoever comes to it, or is typing, needs all of it.
    private var isSmall: Bool {
        viewModel.bar.mode == .working && !isHovered && viewModel.draftText.isEmpty && !viewModel.canPanelKeepFocus
    }

    private var isAnimated: Bool { !reduceMotion && !isStaticPreviewRender }

    private func motion(_ animation: Animation) -> Animation? {
        isAnimated ? animation : nil
    }

    // MARK: - Pill

    private func pill(_ bar: BarState) -> some View {
        let isSmall = self.isSmall
        let measures = isSmall ? Measures.small : .full
        let shape = RoundedRectangle(cornerRadius: measures.height / 2, style: .continuous)
        let isKey = activeState == .key
        let isRecording = viewModel.capturingScreen || viewModel.capturingMicrophone
        // With several lines of text the buttons stay in the lower corner.
        return HStack(alignment: .bottom, spacing: 8) {
            // Lit whenever the screen or the microphone is being recorded. During a task that goes on
            // and off with every picture, so there it keeps its place, or the text would jump.
            if isRecording || viewModel.isTaskRunning {
                Circle()
                    .fill(isRecording ? BarStyle.red : Color.white.opacity(0.28))
                    .frame(width: 7, height: 7)
                    .help(recorded)
                    .accessibilityLabel(recorded)
                    .frame(height: measures.button)
                    .transition(.scale.combined(with: .opacity))
            }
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
                    onToggleVoice: { viewModel.toggleMicrophone() },
                    onDragChanged: { onDragChanged?() },
                    onDragEnded: { onDragEnded?() }
                )
                .frame(minHeight: measures.button)
                .transition(.swap(isAnimated: isAnimated))
            }
            if bar.mode == .paused {
                roundButton("stop.fill", label: Strings.Panel.stop, isFilled: false) { viewModel.stopTask() }
                    .transition(.swap(isAnimated: isAnimated))
            }
            let action = bar.action(hasText: hasText)
            if !isSmall {
                microphoneButton(isAlone: action == nil).transition(.swap(isAnimated: isAnimated))
            }
            if let action {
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
        .overlay(shape.strokeBorder(BarStyle.border(bar.mode, isKey: isKey), lineWidth: 1.25))
        .contentShape(shape)
        .gesture(
            DragGesture(minimumDistance: 4)
                .onChanged { _ in onDragChanged?() }
                .onEnded { _ in onDragEnded?() }
        )
        .animation(motion(.easeOut(duration: 0.22)), value: bar.mode)
        .animation(motion(.spring(duration: 0.28, bounce: 0.1)), value: isSmall)
        .animation(motion(.easeOut(duration: 0.22)), value: isRecording)
        .animation(motion(.easeOut(duration: 0.16)), value: hasText)
    }

    /// All that the bar says of a task. What the agent does can be seen.
    private func sign(height: CGFloat) -> some View {
        Text(Strings.Bar.working)
            .font(.system(size: 12.5, weight: .semibold))
            .foregroundStyle(Color.white)
            .fixedSize()
            .frame(height: height)
            .overlay(PassingShade())
            .frame(maxWidth: .infinity, alignment: .leading)
            .transition(.swap(isAnimated: isAnimated))
            // For whoever has no pointer to come with.
            .accessibilityAddTraits(.isButton)
            .accessibilityHint(Strings.Bar.talk)
            .accessibilityAction { viewModel.startTyping() }
    }

    private var recorded: String {
        switch (viewModel.capturingScreen, viewModel.capturingMicrophone) {
        case (true, true): Strings.MenuBar.capturingBoth
        case (false, true): Strings.MenuBar.capturingMic
        case (true, false): Strings.MenuBar.capturingScreen
        case (false, false): Strings.MenuBar.idleStatus
        }
    }

    /// Mutes and unmutes, whatever else is going on. Alone at the end of the pill it is what the bar is about.
    private func microphoneButton(isAlone: Bool) -> some View {
        let isOn = viewModel.capturingMicrophone
        return roundButton(
            isOn ? "mic.fill" : "mic.slash", label: isOn ? Strings.Panel.mute : Strings.Panel.unmute,
            isFilled: isAlone && isOn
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
        _ symbol: String, label: String, isFilled: Bool, size: CGFloat = Measures.full.button,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: size * (symbol == "stop.fill" ? 0.4 : 0.5), weight: .semibold))
                .contentTransition(.symbolEffect(.replace))
                .foregroundStyle(isFilled ? BarStyle.ink : Color.white)
                .frame(width: size, height: size)
                .background(Circle().fill(Color.white.opacity(isFilled ? 1 : 0)))
                .contentShape(Circle())
        }
        .buttonStyle(.area)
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
            }
            .fixedSize(horizontal: false, vertical: true)
            Button {
                if caption.kind == .word {
                    viewModel.dismissWord()
                } else {
                    viewModel.dismissProblem()
                    viewModel.hotKeyWarning = nil
                }
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 8.5, weight: .bold))
                    .foregroundStyle(Color.white)
                    .frame(width: 16, height: 16)
            }
            .buttonStyle(.area)
            .accessibilityLabel(Strings.Panel.dismissProblem)
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 5)
        .background(RoundedRectangle(cornerRadius: 13, style: .continuous).fill(BarStyle.surface))
        .overlay(
            RoundedRectangle(cornerRadius: 13, style: .continuous)
                .strokeBorder(caption.kind == .problem ? BarStyle.red.opacity(0.9) : Color.white.opacity(0.14), lineWidth: 1)
        )
        .frame(maxWidth: Self.pillWidth - 20)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("bar-caption")
    }
}
