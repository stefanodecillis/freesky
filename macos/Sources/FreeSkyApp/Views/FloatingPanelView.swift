import FreeSkyKit
import SwiftUI

public struct FloatingPanelView: View {
    public static let width: CGFloat = 420

    @Bindable var viewModel: AppViewModel
    let onDragHeaderChanged: ((CGSize) -> Void)?
    let onDragHeaderEnded: (() -> Void)?

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    public init(
        viewModel: AppViewModel,
        onDragHeaderChanged: ((CGSize) -> Void)? = nil,
        onDragHeaderEnded: (() -> Void)? = nil
    ) {
        self.viewModel = viewModel
        self.onDragHeaderChanged = onDragHeaderChanged
        self.onDragHeaderEnded = onDragHeaderEnded
    }

    public var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)

        VStack(alignment: .leading, spacing: 0) {
            headerBar(palette: palette)

            if let problem = viewModel.problem {
                Divider().overlay(palette.separator)
                problemRow(problem, palette: palette)
            } else if let warning = viewModel.hotKeyWarning {
                Divider().overlay(palette.separator)
                problemRow(ProblemBanner(message: warning, hint: nil), palette: palette)
            }

            if hasActivityContent {
                Divider().overlay(palette.separator)
                activitySection(palette: palette)
            }

            Divider().overlay(palette.separator)
            composerBar(palette: palette)
        }
        .frame(width: Self.width)
        .background(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .fill(palette.panelSurface)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(palette.border, lineWidth: palette.borderWidth)
        )
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .shadow(color: Color.black.opacity(colorScheme == .dark ? 0.45 : 0.16), radius: 16, y: 6)
    }

    private var hasActivityContent: Bool {
        viewModel.latestUserRequest != nil
            || viewModel.latestAgentReply != nil
            || viewModel.refusedNotice != nil
            || !viewModel.earlierMessages.isEmpty
    }

    // MARK: - Header (Status line never truncates, one Stop button)

    @ViewBuilder
    private func headerBar(palette: SurfacePalette) -> some View {
        HStack(alignment: .top, spacing: 8) {
            statusIndicator(palette: palette)
                .padding(.top, 5)

            VStack(alignment: .leading, spacing: 3) {
                Text(viewModel.statusLine)
                    .font(.system(size: 12.5, weight: .medium))
                    .monospacedDigit()
                    .foregroundStyle(palette.primaryText)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityIdentifier("panel-status-line")

                if let reason = viewModel.takeoverReasonLine {
                    Text(reason)
                        .font(.system(size: 11.5))
                        .foregroundStyle(palette.secondaryText)
                        .fixedSize(horizontal: false, vertical: true)
                }

                if let heldLine = viewModel.heldActionLine {
                    Text(heldLine)
                        .font(.system(size: 11.5))
                        .foregroundStyle(palette.secondaryText)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(.top, 2)

            if viewModel.capturingMicrophone {
                micLevelBars(level: viewModel.microphoneLevel, palette: palette)
                    .padding(.top, 3)
                    .accessibilityHidden(true)
            }

            HStack(spacing: 6) {
                if viewModel.sessionState == .humanControl {
                    Button {
                        viewModel.resumeTask()
                    } label: {
                        Text(Strings.Panel.resume)
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(palette.primaryText)
                            .padding(.horizontal, 9)
                            .frame(height: 24)
                            .background(
                                RoundedRectangle(cornerRadius: 6, style: .continuous)
                                    .fill(palette.subtleFill)
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 6, style: .continuous)
                                    .strokeBorder(palette.border, lineWidth: palette.borderWidth)
                            )
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(Strings.Panel.resume)
                }

                if viewModel.isTaskRunning {
                    Button {
                        viewModel.stopTask()
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: "stop.fill")
                                .font(.system(size: 9, weight: .bold))
                            Text(Strings.Panel.stop)
                                .font(.system(size: 12, weight: .semibold))
                        }
                        .foregroundStyle(Color.white)
                        .padding(.horizontal, 9)
                        .frame(height: 24)
                        .background(
                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .fill(palette.danger)
                        )
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(Strings.Panel.stop)
                }

                Button {
                    viewModel.minimisePanel()
                } label: {
                    Image(systemName: "minus")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(palette.secondaryText)
                        .frame(width: 24, height: 24)
                        .background(
                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .fill(palette.subtleFill)
                        )
                }
                .buttonStyle(.plain)
                .help(Strings.Panel.minimise)
                .accessibilityLabel(Strings.Panel.minimise)

                menuControl(palette: palette)
            }
            .fixedSize(horizontal: true, vertical: false)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .contentShape(Rectangle())
        .gesture(
            DragGesture(minimumDistance: 4)
                .onChanged { value in
                    onDragHeaderChanged?(value.translation)
                }
                .onEnded { _ in
                    onDragHeaderEnded?()
                }
        )
    }

    @ViewBuilder
    private func menuControl(palette: SurfacePalette) -> some View {
        let icon = Image(systemName: "ellipsis")
            .font(.system(size: 11, weight: .semibold))
            .foregroundStyle(palette.secondaryText)
            .frame(width: 24, height: 24)
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(palette.subtleFill)
            )

        if isStaticPreviewRender {
            icon
                .accessibilityLabel(Strings.Panel.menu)
        } else {
            Menu {
                if viewModel.sessionState == .executing {
                    Button(Strings.Panel.pause) { viewModel.pauseTask() }
                } else if viewModel.sessionState == .humanControl {
                    Button(Strings.Panel.resume) { viewModel.resumeTask() }
                }

                if viewModel.panelCorner == .topRight {
                    Button(Strings.Panel.moveToTopLeft) { viewModel.setCorner(.topLeft) }
                } else {
                    Button(Strings.Panel.moveToTopRight) { viewModel.setCorner(.topRight) }
                }

                Divider()
                Button(Strings.Panel.openSettings) { viewModel.onShowSettings?() }
                Button(Strings.Panel.openFirstRun) { viewModel.onShowFirstRun?() }
                Divider()
                Button(Strings.Panel.quit) { viewModel.onQuit?() }
            } label: {
                icon
            }
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .fixedSize()
            .help(Strings.Panel.menu)
            .accessibilityLabel(Strings.Panel.menu)
        }
    }

    @ViewBuilder
    private func statusIndicator(palette: SurfacePalette) -> some View {
        let dotColor: Color = {
            switch viewModel.sessionState {
            case .idle:
                return palette.secondaryText.opacity(0.6)
            case .listening:
                return palette.success
            case .executing:
                return Color.accentColor
            case .humanControl, .awaitingConfirmation:
                return palette.warning
            }
        }()

        Circle()
            .fill(dotColor)
            .frame(width: 8, height: 8)
            .accessibilityHidden(true)
    }

    @ViewBuilder
    private func micLevelBars(level: Float, palette: SurfacePalette) -> some View {
        let clamped = CGFloat(max(0.08, min(1.0, level)))
        HStack(spacing: 2) {
            ForEach(0..<3, id: \.self) { index in
                let scale: CGFloat = index == 1 ? 1.0 : 0.65
                Capsule()
                    .fill(Color.accentColor)
                    .frame(width: 2.5, height: max(4, 13 * clamped * scale))
                    .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: level)
            }
        }
        .frame(height: 14)
    }

    // MARK: - Activity (Not a chat window: dimmed latest request, plain latest reply, Earlier disclosure)

    @ViewBuilder
    private func activitySection(palette: SurfacePalette) -> some View {
        let earlier = viewModel.earlierMessages

        VStack(alignment: .leading, spacing: 6) {
            if !earlier.isEmpty {
                Button {
                    viewModel.isEarlierExpanded.toggle()
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: viewModel.isEarlierExpanded ? "chevron.down" : "chevron.right")
                            .font(.system(size: 9.5, weight: .semibold))
                        Text(Strings.Panel.earlierCount(earlier.count))
                            .font(.system(size: 11.5, weight: .medium))
                    }
                    .foregroundStyle(palette.secondaryText)
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Strings.Panel.earlierCount(earlier.count))

                if viewModel.isEarlierExpanded {
                    VStack(alignment: .leading, spacing: 4) {
                        ForEach(earlier.suffix(6)) { item in
                            Text(item.text)
                                .font(.system(size: 11.5))
                                .foregroundStyle(item.speaker == .user ? palette.secondaryText : palette.primaryText.opacity(0.85))
                                .lineLimit(2)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }
                    .padding(.leading, 10)
                    .padding(.vertical, 4)
                    .overlay(alignment: .leading) {
                        Rectangle()
                            .fill(palette.separator)
                            .frame(width: 2)
                    }
                }
            }

            if let request = viewModel.latestUserRequest {
                Text(request.text)
                    .font(.system(size: 12))
                    .foregroundStyle(palette.secondaryText)
                    .lineLimit(1)
                    .truncationMode(.tail)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }

            if let reply = viewModel.latestAgentReply {
                Text(reply.text)
                    .font(.system(size: 13))
                    .foregroundStyle(palette.primaryText)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }

            if let refused = viewModel.refusedNotice, !refused.isEmpty {
                HStack(alignment: .top, spacing: 7) {
                    Image(systemName: "hand.raised.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(palette.secondaryText)
                        .padding(.top, 2)
                        .accessibilityHidden(true)
                    Text(refused)
                        .font(.system(size: 12))
                        .foregroundStyle(palette.secondaryText)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .padding(.horizontal, 9)
                .padding(.vertical, 6)
                .background(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .fill(palette.subtleFill)
                )
                .accessibilityIdentifier("panel-refused-notice")
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
    }

    @ViewBuilder
    private func problemRow(_ banner: ProblemBanner, palette: SurfacePalette) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.system(size: 12))
                .foregroundStyle(palette.warning)
                .padding(.top, 1)
                .accessibilityHidden(true)

            VStack(alignment: .leading, spacing: 2) {
                Text(banner.message)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(palette.primaryText)
                    .fixedSize(horizontal: false, vertical: true)
                if let hint = banner.hint, !hint.isEmpty {
                    Text(hint)
                        .font(.system(size: 11.5))
                        .foregroundStyle(palette.secondaryText)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            Button {
                viewModel.dismissProblem()
                viewModel.hotKeyWarning = nil
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(palette.secondaryText)
                    .frame(width: 20, height: 20)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Strings.Panel.dismissProblem)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(palette.warning.opacity(colorScheme == .dark ? 0.14 : 0.10))
    }

    // MARK: - Composer

    @ViewBuilder
    private func composerBar(palette: SurfacePalette) -> some View {
        let canSend = !viewModel.draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty

        HStack(alignment: .bottom, spacing: 8) {
            InstructionTextField(
                text: $viewModel.draftText,
                placeholder: Strings.Panel.inputPlaceholder,
                canEscapeMinimise: viewModel.canEscapeMinimise(),
                isFocusAllowed: viewModel.canPanelKeepFocus,
                onSend: { viewModel.submitDraft() },
                onMinimise: { viewModel.minimisePanel() },
                onToggleVoice: { viewModel.toggleMicrophone() }
            )

            Button {
                viewModel.toggleMicrophone()
            } label: {
                Image(systemName: viewModel.capturingMicrophone ? "mic.fill" : "mic")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(viewModel.capturingMicrophone ? Color.white : palette.primaryText)
                    .frame(width: 32, height: 32)
                    .background(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .fill(viewModel.capturingMicrophone ? Color.accentColor : palette.subtleFill)
                    )
            }
            .buttonStyle(.plain)
            .help(viewModel.capturingMicrophone ? Strings.Panel.microphoneOn : Strings.Panel.microphoneOff)
            .accessibilityLabel(viewModel.capturingMicrophone ? Strings.Panel.microphoneOn : Strings.Panel.microphoneOff)

            Button {
                viewModel.submitDraft()
            } label: {
                Image(systemName: "arrow.up")
                    .font(.system(size: 13, weight: .bold))
                    .foregroundStyle(canSend ? Color.white : palette.secondaryText)
                    .frame(width: 32, height: 32)
                    .background(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .fill(canSend ? Color.accentColor : palette.subtleFill)
                    )
            }
            .buttonStyle(.plain)
            .disabled(!canSend)
            .help(Strings.Panel.send)
            .accessibilityLabel(Strings.Panel.send)
        }
        .padding(10)
    }
}
