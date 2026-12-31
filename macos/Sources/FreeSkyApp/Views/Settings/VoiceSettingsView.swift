import FreeSkyKit
import SwiftUI

struct VoiceSettingsView: View {
    @Bindable var viewModel: AppViewModel

    var body: some View {
        Form {
            // Of all this, only the model is locked.
            if viewModel.config.voice.repliesAloud { LockedNotice(viewModel: viewModel) }
            Section {
                Toggle(isOn: viewModel.binding(\.voice.listenOnOpen)) {
                    RowLabel(Strings.Voice.listenOnOpen, Strings.Voice.listenOnOpenDetail)
                }
            }
            Section {
                Toggle(isOn: viewModel.binding(\.voice.repliesAloud)) {
                    RowLabel(Strings.Voice.repliesAloud, Strings.Voice.repliesAloudDetail)
                }
                if viewModel.config.voice.repliesAloud {
                    ModelRow(viewModel: viewModel, purpose: .voice).disabled(viewModel.areProtectedSettingsLocked)
                    Picker(Strings.Voice.voice, selection: viewModel.binding(\.voice.voice)) {
                        Text(Strings.Voice.usual).tag(String?.none)
                        Divider()
                        ForEach(voices, id: \.self) { Text($0.capitalized).tag(String?.some($0)) }
                    }
                }
            }
            Section {
                PermissionRow(viewModel: viewModel, permission: .microphone)
            }
        }
        .onAppear { viewModel.loadModels() }
    }

    /// The names the makers give them. One that was typed into the settings file stays.
    private var voices: [String] {
        let model = viewModel.config.live?.model.lowercased() ?? ""
        let known = model.contains("gemini")
            ? ["Puck", "Charon", "Kore", "Fenrir", "Aoede", "Leda", "Orus", "Zephyr"]
            : ["marin", "cedar", "alloy", "ash", "ballad", "coral", "echo", "sage", "shimmer", "verse"]
        guard let own = viewModel.config.voice.voice, !known.contains(own) else { return known }
        return known + [own]
    }
}
