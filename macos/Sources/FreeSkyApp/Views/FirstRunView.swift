import FreeSkyKit
import SwiftUI

public enum FirstRunStep: Int, CaseIterable, Sendable {
    case ai
    case permissions
    case done
}

public struct FirstRunView: View {
    public static let size = CGSize(width: 620, height: 640)

    @Bindable var viewModel: AppViewModel
    @State private var step: FirstRunStep
    @State private var asking: ConnectRequest?
    let onFinish: () -> Void

    public init(
        viewModel: AppViewModel,
        initialStep: FirstRunStep = .ai,
        onFinish: @escaping () -> Void = {}
    ) {
        self.viewModel = viewModel
        _step = State(initialValue: initialStep)
        self.onFinish = onFinish
    }

    public var body: some View {
        VStack(spacing: 0) {
            header.padding(.top, 28).padding(.horizontal, 32)
            Form {
                switch step {
                case .ai: ai
                case .permissions: permissions
                case .done: done
                }
            }
            .formStyle(.grouped)
            .labeledContentStyle(.halfway)
            .scrollContentBackground(.hidden)
            buttons.padding(.horizontal, 24).padding(.top, 16)
            // Its place stays on the other pages, so that the button to go on is always where it was.
            VStack { if step == .ai { terms } }.frame(minHeight: 14).padding(.vertical, 10)
        }
        .frame(width: Self.size.width, height: Self.size.height)
        .sheet(item: $asking) { ConnectSheet(viewModel: viewModel, request: $0) }
        .onAppear { viewModel.loadModels() }
        .onChange(of: step, initial: true) { viewModel.isSetupAtItsEnd = step == .done }
        .onChange(of: viewModel.config.providers) { viewModel.loadModels() }
        .task(id: step) {
            // What is missing may be allowed while the last page says so.
            while step != .ai, !Task.isCancelled {
                await viewModel.onPollPermissions?()
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }

    private var header: some View {
        let (title, subtitle) = switch step {
        case .ai where Self.hasModel(viewModel.config):
            (Strings.FirstRun.aiDoneHeading, Strings.FirstRun.aiDoneSubtitle)
        case .ai: (Strings.FirstRun.aiHeading, Strings.FirstRun.aiSubtitle)
        case .permissions: (Strings.FirstRun.permissionsHeading, Strings.FirstRun.permissionsSubtitle)
        case .done where missing.isEmpty: (
            Strings.FirstRun.doneHeading,
            Strings.FirstRun.doneSubtitle(ShortcutSpec.parse(viewModel.config.general.shortcut)?.displaySymbols)
        )
        case .done: (Strings.FirstRun.almostHeading, Strings.FirstRun.almostSubtitle)
        }
        return VStack(spacing: 6) {
            HStack(spacing: 6) {
                ForEach(FirstRunStep.allCases, id: \.self) { one in
                    Capsule()
                        .fill(one.rawValue <= step.rawValue ? AnyShapeStyle(.tint) : AnyShapeStyle(.quaternary))
                        .frame(width: 26, height: 4)
                }
            }
            .padding(.bottom, 8)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Strings.FirstRun.step(step.rawValue + 1, of: FirstRunStep.allCases.count))
            Text(title).font(.title.weight(.semibold))
            Text(subtitle).foregroundStyle(.explanation)
        }
        .multilineTextAlignment(.center)
    }

    @ViewBuilder
    private var ai: some View {
        if viewModel.showsModels {
            Section(Strings.Models.heading) {
                ModelRow(viewModel: viewModel, purpose: .tasks)
                ModelRow(viewModel: viewModel, purpose: .listening)
            }
        }
        ServicesSection(viewModel: viewModel, asking: $asking, isFirstNamed: viewModel.showsModels)
    }

    private var permissions: some View {
        // One thing to do at a time, and the microphone is up to the owner.
        let next = Self.missingPermissions(viewModel.permissions).first
        return Section {
            ForEach([Permission.screenCapture, .accessibility, .microphone], id: \.self) {
                PermissionRow(viewModel: viewModel, permission: $0, isLeading: $0 == next)
            }
        }
    }

    @ViewBuilder
    private var done: some View {
        if !missing.isEmpty {
            Section {
                ForEach(missing, id: \.self) { one in
                    LabeledContent {
                        let button = Button(one.way) {
                            step = one.step
                            if case .permission(let permission) = one { viewModel.requestPermission(permission) }
                        }
                        .accessibilityLabel("\(one.way): \(one.words)")
                        // Return never passes over what is missing.
                        if one == missing.first { button.leadingButton().keyboardShortcut(.defaultAction) } else { button }
                    } label: {
                        Trouble(one.words)
                    }
                }
            }
        }
        // Only to read. Whoever has just begun says it to the bar, which is where they will do it from now on.
        Section(Strings.FirstRun.examplesHeading) {
            ForEach(Strings.FirstRun.examples, id: \.self) { Text("\u{201C}\($0)\u{201D}") }
        }
        Section {
            UsageLevelPicker(viewModel: viewModel)
        } footer: {
            Text(Strings.Telemetry.firstRun).foregroundStyle(.explanation)
        }
    }

    private var buttons: some View {
        HStack {
            if let back = FirstRunStep(rawValue: step.rawValue - 1) {
                Button(Strings.FirstRun.back) { step = back }.quietButton()
            }
            Spacer()
            switch step {
            case .ai:
                let hasModel = Self.hasModel(viewModel.config)
                if !hasModel {
                    Button(Strings.FirstRun.skip) { step = .permissions }.quietButton()
                }
                next(.permissions).disabled(!hasModel)
            case .permissions:
                let isAllowed = Self.missingPermissions(viewModel.permissions).isEmpty
                if !isAllowed {
                    Button(Strings.FirstRun.skip) { step = .done }.quietButton()
                }
                next(.done).disabled(!isAllowed)
            case .done:
                // Nobody is held here, but what is missing comes first.
                let start = Button(Strings.FirstRun.start, action: finish)
                if missing.isEmpty { start.leadingButton().keyboardShortcut(.defaultAction) } else { start.quietButton() }
            }
        }
        .controlSize(.large)
    }

    private var terms: some View {
        let words = Strings.FirstRun.terms
        return HStack(spacing: 0) {
            // VoiceOver reads it in one go, and then has the links by their names.
            Text(words.before).foregroundStyle(.explanation)
                .accessibilityLabel(words.before + words.terms + words.between + words.privacy + words.after)
            Link(words.terms, destination: Strings.About.termsPage).accessibilityLabel(Strings.About.terms)
            Text(words.between).foregroundStyle(.explanation).accessibilityHidden(true)
            Link(words.privacy, destination: Strings.About.privacyPage).accessibilityLabel(Strings.About.privacy)
            Text(words.after).foregroundStyle(.explanation).accessibilityHidden(true)
        }
        .font(.subheadline)
    }

    private func next(_ to: FirstRunStep) -> some View {
        Button(Strings.FirstRun.next) { step = to }
            .leadingButton()
            .keyboardShortcut(.defaultAction)
    }

    /// Whether a model was chosen before, so that setup can go on with the permissions.
    public static func hasModel(_ config: Config) -> Bool {
        !config.agent.model.isEmpty && config.providers.contains { $0.id == config.agent.provider }
    }

    /// FreeSky can do nothing without these.
    static func missingPermissions(_ known: [Permission: PermissionStatus]) -> [Permission] {
        [.screenCapture, .accessibility].filter { known[$0] != .granted }
    }

    /// What has to be there before a task can work, and where it is seen to.
    private enum Missing: Hashable {
        case ai
        case permission(Permission)

        var words: String {
            switch self {
            case .ai: Strings.FirstRun.noAI
            case .permission(let permission): Strings.FirstRun.notAllowed(Strings.Permissions.title(permission))
            }
        }
        var way: String { self == .ai ? Strings.Connect.connect : Strings.Permissions.allow }
        var step: FirstRunStep { self == .ai ? .ai : .permissions }
    }

    private var missing: [Missing] {
        (Self.hasModel(viewModel.config) ? [] : [.ai])
            + Self.missingPermissions(viewModel.permissions).map(Missing.permission)
    }

    private func finish() {
        viewModel.updateConfig { $0.general.onboarded = true }
        onFinish()
    }
}
