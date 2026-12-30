import FreeSkyKit
import SwiftUI

struct LabSettingsView: View {
    @Bindable var viewModel: AppViewModel

    var body: some View {
        Form {
            LockedNotice(viewModel: viewModel)
            Section {
                Text(Strings.Lab.intro)
                    .foregroundStyle(.explanation)
            }
            Section {
                Toggle(isOn: viewModel.binding(\.lab.insideApps)) {
                    RowLabel(
                        Strings.Lab.insideApps,
                        viewModel.canWorkInsideApps ? Strings.Lab.insideAppsDetail : Strings.Lab.insideAppsUnavailable
                    )
                }
                // The model is told at the beginning of a task what it can do.
                .disabled(!viewModel.canWorkInsideApps || viewModel.areProtectedSettingsLocked)
            }
        }
    }
}
