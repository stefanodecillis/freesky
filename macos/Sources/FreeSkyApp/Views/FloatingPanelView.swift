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

/// The bar: one dark pill, with a small label below it when there is something to say.
struct FloatingPanelView: View {
    static let pillWidth: CGFloat = 300
    static let pillHeight: CGFloat = 40
    private static let buttonSize: CGFloat = 28
    /// Around the pill, for its glow and for the small buttons at its corners.
    static let margin: CGFloat = 14
    static let width = pillWidth + 2 * margin

    @Bindable var viewModel: AppViewModel
    let presentation: BarPresentation
    let onDragChanged: (() -> Void)?
    let onDragEnded: (() -> Void)?

    @Environment(\.controlActiveState) private var activeState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender
    @State private var isHovered = false
    @State private var menuAnchor = MenuAnchor()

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
                .overlay(alignment: .topLeading) { closeButton.offset(x: -7, y: -7) }
                .overlay(alignment: .topTrailing) { menuButton.offset(x: 7, y: -7) }
                .opacity(isOpen ? 1 : 0)
            if let caption = bar.caption, isOpen {
                captionLabel(caption)
                    .id(caption.text)
                    .transition(.swap(from: -6, isAnimated: isAnimated))
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(Self.margin)
        .frame(width: Self.width, alignment: .top)
        .contentShape(Rectangle())
        .onHover { isHovered = $0 }
        .animation(motion(.easeOut(duration: 0.18)), value: bar.caption)
        .environment(\.colorScheme, .dark)
        // The window may be higher than this for a moment. The pill stays at the top of it.
        .frame(maxHeight: .infinity, alignment: .top)
    }

    private var isAnimated: Bool { !reduceMotion && !isStaticPreviewRender }

    private func motion(_ animation: Animation) -> Animation? {
        isAnimated ? animation : nil
    }

    // MARK: - Pill

    private func pill(_ bar: BarState) -> some View {
        let shape = RoundedRectangle(cornerRadius: Self.pillHeight / 2, style: .continuous)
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
                    .frame(height: Self.buttonSize)
                    .transition(.scale.combined(with: .opacity))
            }
            InstructionTextField(
                text: $viewModel.draftText,
                hint: bar.hint,
                isHintStrong: bar.mode != .idle && bar.mode != .listening,
                isFocusAllowed: viewModel.canPanelKeepFocus,
                onSend: { viewModel.submitDraft() },
                onEscape: { viewModel.escape() },
                onToggleVoice: { viewModel.toggleMicrophone() },
                onDragChanged: { onDragChanged?() },
                onDragEnded: { onDragEnded?() }
            )
            .frame(minHeight: Self.buttonSize)
            if bar.mode == .listening || bar.mode == .working {
                BarDots(viewModel: viewModel, mode: bar.mode)
                    .frame(height: Self.buttonSize)
                    .transition(.swap(isAnimated: isAnimated))
            }
            if bar.mode == .paused {
                roundButton("stop.fill", label: Strings.Panel.stop, isFilled: false) { viewModel.stopTask() }
                    .transition(.swap(isAnimated: isAnimated))
            }
            mainButton(bar.action(hasText: hasText))
        }
        .padding(.leading, 14)
        // The round button has the same centre as the end of the pill.
        .padding(.trailing, (Self.pillHeight - Self.buttonSize) / 2)
        .padding(.vertical, (Self.pillHeight - Self.buttonSize) / 2)
        .frame(width: Self.pillWidth)
        // It opens out of a dot and closes into one. What is in it is uncovered, not squeezed.
        .frame(width: presentation.isOpen ? Self.pillWidth : 56)
        .clipShape(shape)
        .background(shape.fill(BarStyle.surface).shadow(color: .black.opacity(0.35), radius: 6, y: 2))
        .overlay(shape.strokeBorder(BarStyle.border(bar.mode, isKey: isKey), lineWidth: 1.25))
        .background(BarGlow(isOn: bar.mode == .listening))
        .contentShape(shape)
        .gesture(
            DragGesture(minimumDistance: 4)
                .onChanged { _ in onDragChanged?() }
                .onEnded { _ in onDragEnded?() }
        )
        .animation(motion(.easeOut(duration: 0.22)), value: bar.mode)
        .animation(motion(.easeOut(duration: 0.22)), value: isRecording)
        .animation(motion(.easeOut(duration: 0.16)), value: hasText)
    }

    private var recorded: String {
        switch (viewModel.capturingScreen, viewModel.capturingMicrophone) {
        case (true, true): Strings.MenuBar.capturingBoth
        case (false, true): Strings.MenuBar.capturingMic
        case (true, false): Strings.MenuBar.capturingScreen
        case (false, false): Strings.MenuBar.idleStatus
        }
    }

    private func mainButton(_ action: BarState.Action) -> some View {
        let (symbol, label): (String, String) = switch action {
        case .startMicrophone: ("mic", Strings.Panel.microphoneOff)
        case .stopMicrophone: ("stop.fill", Strings.Panel.microphoneOn)
        case .send: ("arrow.up", Strings.Panel.send)
        case .stop: ("stop.fill", Strings.Panel.stop)
        case .resume: ("play.fill", Strings.Panel.resume)
        }
        return roundButton(symbol, label: label, isFilled: action != .startMicrophone) {
            switch action {
            case .startMicrophone, .stopMicrophone: viewModel.toggleMicrophone()
            case .send: viewModel.submitDraft()
            case .stop: viewModel.stopTask()
            case .resume: viewModel.resumeTask()
            }
        }
    }

    private func roundButton(
        _ symbol: String, label: String, isFilled: Bool, action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: symbol == "stop.fill" ? 11 : 14, weight: .semibold))
                .contentTransition(.symbolEffect(.replace))
                .foregroundStyle(isFilled ? BarStyle.ink : Color.white)
                .frame(width: Self.buttonSize, height: Self.buttonSize)
                .background(Circle().fill(Color.white.opacity(isFilled ? 1 : 0)))
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .help(label)
        .accessibilityLabel(label)
    }

    // MARK: - Corners

    private var showsCorners: Bool {
        presentation.isOpen && (isHovered || (activeState == .key && !viewModel.isTaskRunning))
    }

    private var closeButton: some View {
        Button { viewModel.minimisePanel() } label: { cornerLabel("xmark") }
            .buttonStyle(.plain)
            .help(Strings.Panel.minimise)
            .accessibilityLabel(Strings.Panel.minimise)
            .cornerVisibility(showsCorners, motion(.easeOut(duration: 0.16)))
    }

    private var menuButton: some View {
        Button { menuAnchor.open(PanelMenu.make(for: viewModel)) } label: { cornerLabel("ellipsis") }
            .buttonStyle(.plain)
            .background { if !isStaticPreviewRender { MenuAnchorView(anchor: menuAnchor) } }
            .help(Strings.Panel.menu)
            .accessibilityLabel(Strings.Panel.menu)
            .cornerVisibility(showsCorners, motion(.easeOut(duration: 0.16)))
    }

    private func cornerLabel(_ symbol: String) -> some View {
        Image(systemName: symbol)
            .font(.system(size: 8.5, weight: .bold))
            .foregroundStyle(Color.white)
            .frame(width: 19, height: 19)
            .background(Circle().fill(Color(white: 0.27)))
            .overlay(Circle().strokeBorder(Color.white.opacity(0.22), lineWidth: 1))
            .contentShape(Circle())
    }

    // MARK: - Label

    private func captionLabel(_ caption: BarState.Caption) -> some View {
        HStack(alignment: .top, spacing: 6) {
            VStack(alignment: .leading, spacing: 2) {
                Text(caption.text)
                    .font(.system(size: caption.kind == .request ? 11.5 : 12.5))
                    .foregroundStyle(Color.white.opacity(caption.kind == .request ? 0.74 : 1))
                    // One line is enough to see that it was understood.
                    .lineLimit(caption.kind == .request ? 1 : 5)
                if let detail = caption.detail {
                    Text(detail)
                        .font(.system(size: 11.5))
                        .foregroundStyle(Color.white.opacity(0.72))
                        .lineLimit(5)
                }
            }
            .fixedSize(horizontal: false, vertical: true)
            if caption.canBeDismissed {
                Button {
                    viewModel.dismissProblem()
                    viewModel.hotKeyWarning = nil
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 8.5, weight: .bold))
                        .foregroundStyle(Color.white)
                        .frame(width: 16, height: 16)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Strings.Panel.dismissProblem)
            }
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

private extension View {
    /// Out of sight, but still there for VoiceOver. They come when the bar is there, not on its way.
    func cornerVisibility(_ isShown: Bool, _ animation: Animation?) -> some View {
        opacity(isShown ? 1 : 0).allowsHitTesting(isShown)
            .animation(animation?.delay(isShown ? 0.14 : 0), value: isShown)
    }
}
