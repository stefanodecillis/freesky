import FreeSkyKit
import SwiftUI

struct AISettingsView: View {
    @Bindable var viewModel: AppViewModel
    @State private var asking: ConnectRequest?
    @State private var leaving: Provider?

    var body: some View {
        let providers = viewModel.config.providers
        Form {
            LockedNotice(viewModel: viewModel)
            if !providers.isEmpty {
                Section {
                    ModelRow(viewModel: viewModel, purpose: .tasks)
                    ModelRow(viewModel: viewModel, purpose: .listening)
                    if viewModel.config.voice.repliesAloud {
                        ModelRow(viewModel: viewModel, purpose: .voice)
                    }
                } header: {
                    HStack {
                        Text(Strings.Models.heading)
                        Spacer()
                        Button(Strings.Models.test) { viewModel.testChosenModels() }
                            .controlSize(.small)
                            .help(Strings.Models.testHelp)
                    }
                }
                Section(Strings.Connect.connected) {
                    ForEach(providers) { provider in
                        ConnectedRow(
                            viewModel: viewModel, provider: provider,
                            onRepair: { asking = ConnectRequest(provider) }, onLeave: { leaving = provider }
                        )
                    }
                }
            }
            ServicesSection(viewModel: viewModel, asking: $asking)
        }
        .disabled(viewModel.areProtectedSettingsLocked)
        .sheet(item: $asking) { ConnectSheet(viewModel: viewModel, request: $0) }
        .confirmationDialog(
            Strings.Connect.leaveTitle(leaving?.displayName ?? ""),
            isPresented: Binding(get: { leaving != nil }, set: { if !$0 { leaving = nil } }),
            presenting: leaving
        ) { provider in
            Button(Strings.Connect.disconnect, role: .destructive) { viewModel.disconnect(provider) }
        } message: { _ in
            Text(Strings.Connect.leaveDetail)
        }
        .onAppear { viewModel.loadModels() }
        .onChange(of: providers) { viewModel.loadModels() }
    }
}

extension AppViewModel {
    var chosenModels: [ModelRef] {
        let voice = config.voice.repliesAloud ? config.live : nil
        return [config.agent, config.transcriber, voice].compactMap { $0 }.filter { !$0.model.isEmpty }
    }

    func testChosenModels() {
        for model in chosenModels { testProvider(provider: model.provider, model: model.model) }
    }

    func chosenModel(for purpose: Purpose) -> ModelRef? {
        switch purpose {
        case .tasks: config.agent
        case .voice: config.live
        case .listening: config.transcriber
        }
    }
}

/// What a model is for, and the menu to choose it.
struct ModelRow: View {
    let viewModel: AppViewModel
    let purpose: Purpose
    @State private var isTyping = false

    var body: some View {
        let menu = ModelMenu(purpose, config: viewModel.config, lists: viewModel.modelLists)
        LabeledContent {
            HStack(spacing: 8) {
                testMark
                picker(menu)
            }
        } label: {
            RowLabel(Strings.Models.title(purpose), test?.error ?? Strings.Models.detail(purpose))
                .foregroundStyle(test?.error == nil ? AnyShapeStyle(.primary) : AnyShapeStyle(.red))
        }
        .sheet(isPresented: $isTyping) {
            OtherModelSheet(viewModel: viewModel, purpose: purpose)
        }
    }

    private var test: ProviderTestState? {
        viewModel.chosenModel(for: purpose).flatMap { viewModel.testResult(provider: $0.provider, model: $0.model) }
    }

    @ViewBuilder
    private var testMark: some View {
        if let test {
            if test.isTesting {
                ProgressView().controlSize(.small)
            } else if let latency = test.latencyMs {
                Image(systemName: "checkmark.circle.fill")
                    .foregroundStyle(.green)
                    .help(Strings.Models.answered(latencyMs: latency))
                    .accessibilityLabel(Strings.Models.answered(latencyMs: latency))
            }
        }
    }

    private func picker(_ menu: ModelMenu) -> some View {
        Menu {
            if !menu.recommended.isEmpty {
                Section(Strings.Models.recommended) { items(menu.recommended, menu) }
            }
            if !menu.groups.isEmpty {
                Section(Strings.Models.all) {
                    ForEach(menu.groups) { group in
                        Menu(group.title) { items(group.choices, menu) }
                    }
                }
            } else {
                Text(menu.isLoading ? Strings.Models.loading : Strings.Models.nothing(purpose))
            }
            Divider()
            if purpose != .tasks {
                item(Strings.Models.none, isOn: menu.chosen == nil) { viewModel.choose(nil, for: purpose) }
            }
            Button(Strings.Models.other) { isTyping = true }
        } label: {
            Text(menu.chosen?.name ?? (purpose == .tasks ? Strings.Models.choose : Strings.Models.none))
        }
        .fixedSize()
        .accessibilityLabel(Strings.Models.title(purpose))
        .accessibilityValue(menu.chosen?.name ?? Strings.Models.none)
    }

    private func items(_ choices: [ModelMenu.Choice], _ menu: ModelMenu) -> some View {
        ForEach(choices) { choice in
            item(choice.name, isOn: choice.id == menu.chosen?.id) {
                viewModel.choose(ModelRef(provider: choice.provider, model: choice.model), for: purpose)
            }
        }
    }

    /// With the tick that menus have.
    private func item(_ name: String, isOn: Bool, choose: @escaping () -> Void) -> some View {
        Toggle(name, isOn: Binding(get: { isOn }, set: { _ in choose() }))
    }
}

/// For a model that the provider does not list.
private struct OtherModelSheet: View {
    let viewModel: AppViewModel
    let purpose: Purpose
    @Environment(\.dismiss) private var dismiss
    @State private var provider = ""
    @State private var model = ""

    var body: some View {
        let name = model.trimmingCharacters(in: .whitespacesAndNewlines)
        VStack(spacing: 0) {
            Form {
                Section {
                    if viewModel.config.providers.count > 1 {
                        Picker(Strings.Models.from, selection: $provider) {
                            ForEach(viewModel.config.providers) { Text($0.displayName).tag($0.id) }
                        }
                    }
                    TextField(Strings.Models.name, text: $model, prompt: Text(Strings.Models.namePrompt))
                } footer: {
                    Text(Strings.Models.otherDetail).foregroundStyle(.secondary)
                }
            }
            .formStyle(.grouped)
            HStack {
                Spacer()
                Button(Strings.Connect.cancel, role: .cancel) { dismiss() }.quietButton()
                    .keyboardShortcut(.cancelAction)
                Button(Strings.Models.use) {
                    viewModel.choose(ModelRef(provider: provider, model: name), for: purpose)
                    dismiss()
                }
                .leadingButton()
                .keyboardShortcut(.defaultAction)
                .disabled(name.isEmpty || provider.isEmpty)
            }
            .padding([.horizontal, .bottom], 20)
        }
        .frame(width: 420)
        .onAppear {
            let chosen = viewModel.chosenModel(for: purpose)
            model = chosen?.model ?? ""
            let known = viewModel.config.providers.contains { $0.id == chosen?.provider }
            provider = known ? chosen?.provider ?? "" : viewModel.config.providers.first?.id ?? ""
        }
    }
}

private struct ConnectedRow: View {
    let viewModel: AppViewModel
    let provider: Provider
    let onRepair: () -> Void
    let onLeave: () -> Void

    var body: some View {
        let service = AIService.of(provider)
        LabeledContent {
            HStack(spacing: 8) {
                if needsKey {
                    Button(service == .chatGPT ? Strings.Connect.signIn : Strings.Connect.enterKey, action: onRepair)
                } else if case .failed = list {
                    Button(Strings.Connect.tryAgain) { viewModel.loadModels(again: true) }
                } else if service == .chatGPT {
                    Link(Strings.Connect.manageUsage, destination: Strings.Connect.usagePage)
                }
                Button(Strings.Connect.disconnect, action: onLeave)
                    .accessibilityLabel("\(Strings.Connect.disconnect) \(provider.displayName)")
            }
        } label: {
            HStack(spacing: 10) {
                IconTile(symbol: service.symbol, tint: service.tint, size: 30)
                RowLabel(provider.displayName, detail(service))
            }
        }
    }

    private var list: ModelList? { viewModel.modelLists[provider.id] }

    private var needsKey: Bool {
        !provider.keyless && viewModel.keyPresence[provider.id] == false
    }

    private func detail(_ service: AIService) -> String {
        if needsKey { return service == .chatGPT ? Strings.Connect.signedOut : Strings.Connect.keyMissing }
        if case .failed(let reason) = list { return reason }
        let kind = switch service {
        case .chatGPT: Strings.Connect.plan
        case .ollama, .lmStudio: Strings.Connect.onThisMac
        case .server: provider.host
        case .claude, .gemini, .openAI, .openRouter: Strings.Connect.withKey
        }
        guard case .known(let models) = list else { return kind }
        return "\(kind), \(Strings.Connect.models(models.count))"
    }
}
