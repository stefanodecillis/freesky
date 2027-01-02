import FreeSkyKit
import SwiftUI

public struct SettingsView: View {
    public static let size = CGSize(width: 820, height: 640)

    @Bindable var viewModel: AppViewModel
    @State private var search = ""
    @Environment(\.undoManager) private var undoManager

    public init(viewModel: AppViewModel) {
        self.viewModel = viewModel
    }

    public var body: some View {
        NavigationSplitView {
            let found = SettingsSection.allCases.filter { $0.has(search) }
            List(found, selection: section) { section in
                Label {
                    SectionTitle(title: section.title)
                } icon: {
                    IconTile(look: section.look, size: 24)
                }
                .tag(section)
            }
            .overlay {
                if found.isEmpty { Text(Strings.Settings.nothingFound).foregroundStyle(.explanation) }
            }
            .searchable(text: $search, placement: .sidebar, prompt: Strings.Settings.search)
            .onChange(of: search) {
                if !found.contains(viewModel.selectedSettingsSection), let first = SettingsSection.found(search), !search.isEmpty {
                    viewModel.selectedSettingsSection = first
                }
            }
            .navigationSplitViewColumnWidth(min: 180, ideal: 200, max: 240)
            .toolbar(removing: .sidebarToggle)
        } detail: {
            page
                .formStyle(.grouped)
                .labeledContentStyle(.halfway)
                .navigationTitle(viewModel.selectedSettingsSection.title)
        }
        .frame(minWidth: 700, idealWidth: Self.size.width, minHeight: 460, idealHeight: Self.size.height)
        // The window stays when it is closed. Nobody expects Command Z to reach back to the last time.
        .onChange(of: viewModel.areSettingsOpen) {
            if !viewModel.areSettingsOpen { undoManager?.removeAllActions(withTarget: viewModel) }
        }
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
        // Not the blue-green of Memory.
        case .lab: .init(icon: .lab, top: Color(hex: 0xB98A5E), bottom: Color(hex: 0x8A5A32))
        }
    }
}

extension SettingsSection {
    /// Whether there is something of that name on the page.
    func has(_ words: String) -> Bool {
        let wanted = words.trimmingCharacters(in: .whitespacesAndNewlines)
        return wanted.isEmpty || ([title] + content).contains { $0.localizedCaseInsensitiveContains(wanted) }
    }

    /// Where a search leads: a page of that name comes before one that only has it somewhere.
    static func found(_ words: String) -> SettingsSection? {
        let wanted = words.trimmingCharacters(in: .whitespacesAndNewlines)
        let all = allCases.filter { $0.has(wanted) }
        return all.first { $0.title.localizedCaseInsensitiveContains(wanted) } ?? all.first
    }

    private var content: [String] {
        switch self {
        case .ai:
            [Strings.Models.heading, Strings.Models.test, Strings.Connect.connected, Strings.Connect.another, Strings.Connect.disconnect, Strings.OnDevice.name, Strings.OnDevice.connected] + AIService.allCases.map(\.name)
                + Purpose.allCases.flatMap { [Strings.Models.title($0), Strings.Models.detail($0)] }
        case .general:
            [Strings.General.openAtLogin, Strings.General.shortcuts, Strings.General.toggleShortcut, Strings.General.stopShortcut,
             Strings.General.muteShortcut, Strings.General.animation] + Strings.General.barKeys.flatMap { [$0.does, $0.keys] } + [Strings.General.inTheBar, Strings.General.escapeTwice]
                + WorkingAnimation.allCases.map(Strings.General.name)
                + [Strings.Updates.heading, Strings.Updates.automatic, Strings.Updates.automaticDetail, Strings.Updates.versions,
                   Strings.Updates.whatsNew, Strings.About.heading, Strings.About.terms, Strings.About.privacy, Strings.About.source]
        case .tasks:
            [Strings.Tasks.speed, Strings.Tasks.fastModel, Strings.Tasks.length, Strings.Tasks.long, Strings.Tasks.longDetail,
             Strings.Tasks.most, Strings.Tasks.together, Strings.Tasks.takeover, Strings.Tasks.keepFocus,
             Strings.Tasks.steps]
        case .voice:
            [Strings.Voice.listenOnOpen, Strings.Voice.listenOnOpenDetail, Strings.Voice.repliesAloud, Strings.Voice.repliesAloudDetail,
             Strings.Voice.voice]
        case .memory:
            [Strings.Memory.enabled, Strings.Memory.enabledDetail, Strings.Memory.known, Strings.Memory.forgetTitle]
        case .safety:
            [Strings.Safety.heading, Strings.Safety.sensitive, Strings.Safety.communicate, Strings.Safety.communicateDetail, Strings.Safety.agree,
             Strings.Safety.agreeDetail, Strings.Safety.delete, Strings.Safety.purchase, Strings.Safety.purchaseDetail,
             Strings.Safety.credential, Strings.Safety.security, Strings.Safety.securityDetail, Strings.Safety.privileged,
             Strings.Safety.unknown]
        case .privacy:
            [Strings.Permissions.heading, Strings.Privacy.excluded, Strings.Privacy.excludedDetail, Strings.Privacy.add,
             Strings.Privacy.staysHere, Strings.Telemetry.usageHeading, Strings.Telemetry.usage]
                + [Permission.screenCapture, .accessibility, .microphone].map(Strings.Permissions.title)
        case .instructions: [Strings.Settings.instructionsDetail]
        case .diagnostics:
            [Strings.Diagnostics.now, Strings.Diagnostics.lastHour, Strings.Diagnostics.timings, Strings.Diagnostics.incidents,
             Strings.Telemetry.ownHeading, Strings.Telemetry.keep, Strings.Telemetry.receivers, Strings.Telemetry.token]
        case .lab: [Strings.Lab.insideApps, Strings.Lab.insideAppsDetail, Strings.Lab.textFirst, Strings.Lab.textFirstDetail]
        }
    }
}

/// What is wrong, everywhere in the same way. Only the sign has a colour: the words have to be read.
struct Trouble: View {
    let text: String

    init(_ text: String) {
        self.text = text
    }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 5) {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.red).accessibilityHidden(true)
            Text(text).fixedSize(horizontal: false, vertical: true)
        }
    }
}

/// A name with an explanation below it, for the left side of a row.
struct RowLabel: View {
    let title: String
    let detail: String?
    /// The second line says what is wrong.
    var isTrouble = false

    init(_ title: String, _ detail: String? = nil, isTrouble: Bool = false) {
        self.title = title
        self.detail = detail
        self.isTrouble = isTrouble
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
            if let detail, isTrouble {
                Trouble(detail).font(.callout)
            } else if let detail {
                Text(detail)
                    .font(.callout)
                    .foregroundStyle(.explanation)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
    }
}

/// With the button halfway up. By itself, macOS puts it beside the first line, too high for a name with an
/// explanation below it.
struct HalfwayRowStyle: LabeledContentStyle {
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 8) {
            configuration.label
            Spacer(minLength: 8)
            configuration.content
        }
    }
}

extension LabeledContentStyle where Self == HalfwayRowStyle {
    static var halfway: Self { Self() }
}

/// At the top of a page of which something cannot be changed just now.
struct LockedNotice: View {
    let viewModel: AppViewModel

    var body: some View {
        if viewModel.areProtectedSettingsLocked {
            Section {
                LabeledContent {
                    Button(Strings.Panel.stop) { viewModel.stopTask() }
                } label: {
                    Label(Strings.Settings.lockedWhileWorking, systemImage: "lock.fill")
                        .foregroundStyle(.explanation)
                }
                // The page around it is disabled, and this is the way out.
                .environment(\.isEnabled, true)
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
