import FreeSkyKit
import SwiftUI

struct LabSettingsView: View {
    @Bindable var viewModel: AppViewModel

    var body: some View {
        Form {
            LockedNotice(viewModel: viewModel)
            Section {
                Text(Strings.Lab.intro)
                    .foregroundStyle(.secondary)
            }
            Section {
                Toggle(isOn: viewModel.binding(\.lab.ownDesktop)) {
                    RowLabel(
                        Strings.Lab.ownDesktop,
                        viewModel.canHaveOwnDesktop ? Strings.Lab.ownDesktopDetail : Strings.Lab.ownDesktopUnavailable
                    )
                }
                // The model is told at the beginning of a task which desktops there are.
                .disabled(!viewModel.canHaveOwnDesktop || viewModel.areProtectedSettingsLocked)
            }
        }
    }
}
