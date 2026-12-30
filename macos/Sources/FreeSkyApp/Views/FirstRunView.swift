import FreeSkyKit
import SwiftUI

public enum FirstRunStep: Int, CaseIterable, Sendable {
    case ai
    case permissions
    case task
}

public struct FirstRunView: View {
    public static let size = CGSize(width: 620, height: 640)

    @Bindable var viewModel: AppViewModel
    @State private var step: FirstRunStep
    @State private var asking: ConnectRequest?
    @State private var draft = ""
    let onFinish: (String?) -> Void

    public init(
        viewModel: AppViewModel,
        initialStep: FirstRunStep = .ai,
        onFinish: @escaping (String?) -> Void = { _ in }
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
                case .task: task
                }
            }
            .formStyle(.grouped)
            .scrollContentBackground(.hidden)
            buttons.padding(.horizontal, 24).padding(.top, 16)
            // Its place stays on the other pages, so that the button to go on is always where it was.
            VStack { if step == .ai { terms } }.frame(height: 14).padding(.vertical, 10)
        }
        .frame(width: Self.size.width, height: Self.size.height)
        .sheet(item: $asking) { ConnectSheet(viewModel: viewModel, request: $0) }
        .onAppear { viewModel.loadModels() }
        .onChange(of: viewModel.config.providers) { viewModel.loadModels() }
        .task(id: step) {
            while step == .permissions, !Task.isCancelled {
                await viewModel.onPollPermissions?()
                try? await Task.sleep(for: .seconds(1))
            }
        }
    }

    private var header: some View {
        let (title, subtitle) = switch step {
        case .ai: (Strings.FirstRun.aiHeading, Strings.FirstRun.aiSubtitle)
        case .permissions: (Strings.FirstRun.permissionsHeading, Strings.FirstRun.permissionsSubtitle)
        case .task: (
            Strings.FirstRun.taskHeading,
            Self.hasModel(viewModel.config)
                ? Strings.FirstRun.taskSubtitle(ShortcutSpec.parse(viewModel.config.general.shortcut)?.displaySymbols)
                : Strings.FirstRun.notConnected
        )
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
        Section {
            PermissionRow(viewModel: viewModel, permission: .screenCapture)
            PermissionRow(viewModel: viewModel, permission: .accessibility)
            PermissionRow(viewModel: viewModel, permission: .microphone)
        }
    }

    @ViewBuilder
    private var task: some View {
        Section {
            TextField(Strings.FirstRun.taskPlaceholder, text: $draft, prompt: Text(Strings.FirstRun.taskPlaceholder))
                .labelsHidden()
                .textFieldStyle(.roundedBorder)
                .onSubmit(run)
            ForEach(Strings.FirstRun.examples, id: \.self) { example in
                Button { draft = example } label: {
                    Label(example, systemImage: "arrow.up.left")
                        .foregroundStyle(.explanation)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .buttonStyle(.area)
            }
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
                next(.task)
            case .task:
                Button(Strings.FirstRun.finish) { finish(nil) }.quietButton()
                Button(Strings.FirstRun.run, action: run).leadingButton()
                    .keyboardShortcut(.defaultAction)
                    .disabled(wanted == nil || !Self.hasModel(viewModel.config))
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

    private var wanted: String? {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        return text.isEmpty ? nil : text
    }

    private func run() {
        if let wanted, Self.hasModel(viewModel.config) { finish(wanted) }
    }

    private func finish(_ task: String?) {
        viewModel.updateConfig { $0.general.onboarded = true }
        onFinish(task)
    }
}
