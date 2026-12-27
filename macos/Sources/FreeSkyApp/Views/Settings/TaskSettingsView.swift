import FreeSkyKit
import SwiftUI

struct TaskSettingsView: View {
    @Bindable var viewModel: AppViewModel

    private static let pauses: [UInt32?] = [2, 3, 5, 10, nil]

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
                        HStack(spacing: 8) {
                            Text("\(control.maxTurns)").monospacedDigit()
                            Stepper(Strings.Tasks.most, value: viewModel.binding(\.control.maxTurns), in: 5...500, step: 5)
                                .labelsHidden()
                        }
                    } label: {
                        RowLabel(Strings.Tasks.most, Strings.Tasks.mostDetail)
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
