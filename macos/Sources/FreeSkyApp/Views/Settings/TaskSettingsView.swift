import FreeSkyKit
import SwiftUI

struct TaskSettingsView: View {
    @Bindable var viewModel: AppViewModel

    private static let pauses: [UInt32?] = [2, 3, 5, 10, nil]
    static let steps: ClosedRange<UInt32> = 5...500

    var body: some View {
        let control = viewModel.config.control
        Form {
            LockedNotice(viewModel: viewModel)
            Section(Strings.Tasks.speed) {
                Picker(selection: viewModel.binding(\.control.actionSpeed)) {
                    ForEach([ActionSpeed.deliberate, .balanced, .fast], id: \.self) {
                        Text(Strings.Tasks.name($0)).tag($0)
                    }
                } label: {
                    RowLabel(Strings.Tasks.steps, Strings.Tasks.detail(control.actionSpeed))
                }
                Toggle(isOn: Binding(
                    get: { control.modelSpeed == .fastest },
                    set: { on in viewModel.updateConfig { $0.control.modelSpeed = on ? .fastest : .default } }
                )) {
                    RowLabel(Strings.Tasks.fastModel, Strings.Tasks.fastModelDetail)
                }
            }
            Section(Strings.Tasks.length) {
                Toggle(isOn: viewModel.binding(\.control.longTasks)) {
                    RowLabel(Strings.Tasks.long, Strings.Tasks.longDetail)
                }
                if !control.longTasks {
                    LabeledContent {
                        StepsField(viewModel: viewModel, steps: viewModel.binding(\.control.maxTurns))
                    } label: {
                        RowLabel(Strings.Tasks.most, Strings.Tasks.mostDetail(Self.steps))
                    }
                }
            }
            .disabled(viewModel.areProtectedSettingsLocked)
            Section(Strings.Tasks.together) {
                if viewModel.pausesForTheOwner {
                    Picker(selection: viewModel.binding(\.control.resumeAfterSecs)) {
                        ForEach(Self.pauses, id: \.self) { Text(Strings.Tasks.goesOn(after: $0)).tag($0) }
                    } label: {
                        RowLabel(Strings.Tasks.takeover, Strings.Tasks.takeoverDetail)
                    }
                }
                Toggle(isOn: viewModel.binding(\.control.keepFocus)) {
                    RowLabel(Strings.Tasks.keepFocus, Strings.Tasks.keepFocusDetail)
                }
            }
        }
    }
}

/// The bounds hold for the whole number. While it is being written, the 2 of 250 is not too small.
private struct StepsField: View {
    let viewModel: AppViewModel
    @Binding var steps: UInt32
    @State private var draft: UInt32
    @FocusState private var isWriting: Bool

    init(viewModel: AppViewModel, steps: Binding<UInt32>) {
        self.viewModel = viewModel
        _steps = steps
        _draft = State(initialValue: steps.wrappedValue)
    }

    var body: some View {
        HStack(spacing: 6) {
            // From 100 to 500 it would be eighty clicks.
            TextField(Strings.Tasks.most, value: $draft, format: .number)
                .labelsHidden()
                .textFieldStyle(.roundedBorder)
                .multilineTextAlignment(.trailing)
                .monospacedDigit()
                .frame(minWidth: 56).fixedSize()
                .focused($isWriting)
                .onSubmit(save)
            // It goes on from what is written.
            Stepper(Strings.Tasks.most, value: Binding { draft } set: { draft = $0; save() }, in: TaskSettingsView.steps, step: 5)
                .labelsHidden()
        }
        .onChange(of: isWriting) { if !isWriting { save() } }
        .onDisappear(perform: save)
        .onChange(of: steps) { draft = steps }
        // A task that begins disables the field, and that alone does not end the writing.
        .onChange(of: viewModel.areProtectedSettingsLocked) {
            isWriting = false
            draft = steps
        }
    }

    private func save() {
        guard !viewModel.areProtectedSettingsLocked else { return draft = steps }
        let kept = min(max(draft, TaskSettingsView.steps.lowerBound), TaskSettingsView.steps.upperBound)
        draft = kept
        if kept != steps { steps = kept }
    }
}
