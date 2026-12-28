import FreeSkyKit
import SwiftUI

public struct SettingsView: View {
    public static let size = CGSize(width: 820, height: 640)

    @Bindable var viewModel: AppViewModel

    public init(viewModel: AppViewModel) {
        self.viewModel = viewModel
    }

    public var body: some View {
        NavigationSplitView {
            List(SettingsSection.allCases, selection: section) { section in
                Label {
                    SectionTitle(title: section.title)
                } icon: {
                    IconTile(look: section.look, size: 24)
                }
                .tag(section)
            }
            .navigationSplitViewColumnWidth(min: 180, ideal: 200, max: 240)
            .toolbar(removing: .sidebarToggle)
        } detail: {
            page
                .formStyle(.grouped)
                .navigationTitle(viewModel.selectedSettingsSection.title)
        }
        .frame(minWidth: 700, idealWidth: Self.size.width, minHeight: 460, idealHeight: Self.size.height)
    }

    /// One page is always open.
    private var section: Binding<SettingsSection?> {
        Binding(get: { viewModel.selectedSettingsSection }, set: { viewModel.selectedSettingsSection = $0 ?? viewModel.selectedSettingsSection })
    }

    @ViewBuilder
    private var page: some View {
        switch viewModel.selectedSettingsSection {
        case .ai: AISettingsView(viewModel: viewModel)
        case .general: GeneralSettingsView(viewModel: viewModel)
        case .tasks: TaskSettingsView(viewModel: viewModel)
        case .voice: VoiceSettingsView(viewModel: viewModel)
        case .memory: MemorySettingsView(viewModel: viewModel)
        case .safety: SafetySettingsView(viewModel: viewModel)
        case .privacy: PrivacySettingsView(viewModel: viewModel)
        case .instructions: InstructionsSettingsView(viewModel: viewModel)
        case .diagnostics: DiagnosticsSettingsView(viewModel: viewModel)
        case .lab: LabSettingsView(viewModel: viewModel)
        }
    }
}

/// Black where the system would write in white on an accent colour as light as orange.
private struct SectionTitle: View {
    let title: String
    /// Only while the chosen row has the accent colour. It turns grey when something else gets the keyboard.
    @Environment(\.backgroundProminence) private var prominence

    var body: some View {
        if prominence == .increased, Color.onAccent == .black {
            Text(title).foregroundStyle(Color.black)
        } else {
            Text(title)
        }
    }
}

private extension SettingsSection {
    var look: IconTile.Look {
        switch self {
        case .ai: .init(icon: .ai, top: Color(hex: 0x9B6BFF), bottom: Color(hex: 0x6A35E8))
        case .general: .init(icon: .general, top: Color(hex: 0x8E95A3), bottom: Color(hex: 0x626978))
        case .tasks: .init(icon: .tasks, top: Color(hex: 0x4AA3FF), bottom: Color(hex: 0x1569E6))
        case .voice: .init(icon: .voice, top: Color(hex: 0xFF6B8E), bottom: Color(hex: 0xE5305F))
        case .memory: .init(icon: .memory, top: Color(hex: 0x3CC8C8), bottom: Color(hex: 0x0E8C96))
        case .safety: .init(icon: .safety, top: Color(hex: 0x3CCB7F), bottom: Color(hex: 0x14995A))
        case .privacy: .init(icon: .privacy, top: Color(hex: 0x6E7BFF), bottom: Color(hex: 0x4338CA))
        case .instructions: .init(icon: .instructions, top: Color(hex: 0xFFB04A), bottom: Color(hex: 0xEE7F12))
        case .diagnostics: .init(icon: .diagnostics, top: Color(hex: 0xE070C8), bottom: Color(hex: 0xB03A98))
        case .lab: .init(icon: .lab, top: Color(hex: 0x3FC6D8), bottom: Color(hex: 0x1291A8))
        }
    }
}

/// A name with an explanation below it, for the left side of a row.
struct RowLabel: View {
    let title: String
    let detail: String?

    init(_ title: String, _ detail: String? = nil) {
        self.title = title
        self.detail = detail
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
            if let detail {
                Text(detail)
                    .font(.callout)
                    .foregroundStyle(.explanation)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

/// At the top of a page of which something cannot be changed just now.
struct LockedNotice: View {
    let viewModel: AppViewModel

    var body: some View {
        if viewModel.areProtectedSettingsLocked {
            Section {
                Label(Strings.Settings.lockedWhileWorking, systemImage: "lock.fill")
                    .foregroundStyle(.explanation)
            }
        }
    }
}

extension View {
    /// The button that leads on: of glass where macOS has it.
    func leadingButton() -> some View { modifier(GlassButton(isLeading: true)) }

    func quietButton() -> some View { modifier(GlassButton(isLeading: false)) }
}

private struct GlassButton: ViewModifier {
    let isLeading: Bool
    /// Glass is drawn by the window server alone, so a picture would show no button at all.
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    func body(content: Content) -> some View {
        #if compiler(>=6.2)
        if #available(macOS 26.0, *), !isStaticPreviewRender {
            if isLeading { content.buttonStyle(.glassProminent) } else { content.buttonStyle(.glass) }
        } else {
            older(content)
        }
        #else
        older(content)
        #endif
    }

    @ViewBuilder
    private func older(_ content: Content) -> some View {
        if isLeading { content.buttonStyle(.borderedProminent) } else { content.buttonStyle(.bordered) }
    }
}

extension AppViewModel {
    /// A switch or a menu that changes one setting.
    func binding<Value>(_ setting: WritableKeyPath<Config, Value> & Sendable) -> Binding<Value> {
        Binding(
            get: { self.config[keyPath: setting] },
            set: { value in self.updateConfig { $0[keyPath: setting] = value } }
        )
    }
}
