import FreeSkyKit
import SwiftUI

struct SafetySettingsView: View {
    @Bindable var viewModel: AppViewModel

    var body: some View {
        Form {
            LockedNotice(viewModel: viewModel)
            Section {
                row(\.safety.communicate, Strings.Safety.communicate, Strings.Safety.communicateDetail)
                row(\.safety.agree, Strings.Safety.agree, Strings.Safety.agreeDetail)
                row(\.safety.delete, Strings.Safety.delete, Strings.Safety.deleteDetail)
                row(\.safety.purchase, Strings.Safety.purchase, Strings.Safety.purchaseDetail)
            } header: {
                Text(Strings.Safety.heading)
            } footer: {
                Text(Strings.Safety.intro).foregroundStyle(.explanation)
            }
            Section(Strings.Safety.sensitive) {
                row(\.safety.credential, Strings.Safety.credential, Strings.Safety.credentialDetail)
                row(\.safety.security, Strings.Safety.security, Strings.Safety.securityDetail)
                row(\.safety.privileged, Strings.Safety.privileged, Strings.Safety.privilegedDetail)
            }
            Section {
                Toggle(isOn: viewModel.binding(\.safety.confirmUnknownTargets)) {
                    RowLabel(Strings.Safety.unknown, Strings.Safety.unknownDetail)
                }
            }
        }
        .disabled(viewModel.areProtectedSettingsLocked)
    }

    private func row(
        _ setting: WritableKeyPath<Config, Decision> & Sendable, _ title: String, _ detail: String
    ) -> some View {
        Picker(selection: viewModel.binding(setting)) {
            // From careful to free, as on Linux.
            ForEach([Decision.deny, .confirm, .automatic, .allow], id: \.self) {
                Text(Strings.Safety.name($0)).tag($0)
            }
        } label: {
            RowLabel(title, detail)
        }
    }
}
