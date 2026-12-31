import FreeSkyKit
import SwiftUI

struct InstructionsSettingsView: View {
    @Bindable var viewModel: AppViewModel
    @State private var draft = ""
    @FocusState private var isWriting: Bool

    var body: some View {
        let saved = viewModel.config.general.customInstructions
        Form {
            LockedNotice(viewModel: viewModel)
            Section {
                TextEditor(text: $draft)
                    .font(.body)
                    .scrollContentBackground(.hidden)
                    .frame(minHeight: 260)
                    .focused($isWriting)
                    .overlay(alignment: .topLeading) {
                        if draft.isEmpty {
                            Text(Strings.Settings.instructionsExample)
                                .foregroundStyle(.explanation)
                                // Where the first letter will stand.
                                .padding(.leading, 5)
                                .allowsHitTesting(false)
                                .accessibilityHidden(true)
                        }
                    }
                    .accessibilityLabel(Strings.Settings.Tabs.instructions)
            } footer: {
                Text(Strings.Settings.instructionsDetail).foregroundStyle(.explanation)
            }
        }
        .disabled(viewModel.areProtectedSettingsLocked)
        .onAppear { draft = saved }
        // Not with every letter: the answer to the last one would overwrite the next.
        .task(id: draft) {
            try? await Task.sleep(for: .milliseconds(600))
            if !Task.isCancelled { save() }
        }
        .onDisappear(perform: save)
        // The window stays when it is closed, and nothing in it disappears.
        .onChange(of: viewModel.areSettingsOpen) { if !viewModel.areSettingsOpen { save() } }
        .onChange(of: saved) { if !isWriting { draft = saved } }
    }

    private func save() {
        guard draft != viewModel.config.general.customInstructions, !viewModel.areProtectedSettingsLocked else { return }
        let draft = draft
        viewModel.updateConfig { $0.general.customInstructions = draft }
    }
}
