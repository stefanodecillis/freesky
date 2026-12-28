import FreeSkyKit
import SwiftUI

/// Off, Minimal or Full. On the page about privacy, and at the end of the setup.
struct UsageLevelPicker: View {
    let viewModel: AppViewModel

    var body: some View {
        let overruled = viewModel.usageOverruled
        let level = overruled ?? viewModel.config.telemetry.usage
        Picker(selection: Binding(
            get: { level },
            set: { new in viewModel.updateConfig { $0.telemetry.usage = new } }
        )) {
            ForEach(UsageLevel.allCases, id: \.self) { Text(Strings.Telemetry.name($0)).tag($0) }
        } label: {
            RowLabel(
                Strings.Telemetry.usage,
                overruled == nil ? Strings.Telemetry.detail(level) : Strings.Telemetry.setByEnvironment
            )
        }
        .disabled(overruled != nil)
    }
}

/// What FreeSky's makers get, and what the owner keeps for themselves.
struct TelemetrySections: View {
    let viewModel: AppViewModel
    @State private var address = ""

    var body: some View {
        Section {
            UsageLevelPicker(viewModel: viewModel)
        } header: {
            Text(Strings.Telemetry.usageHeading)
        } footer: {
            Text(Strings.Telemetry.usageAbout).foregroundStyle(.secondary)
        }
        Section {
            Toggle(isOn: viewModel.binding(\.telemetry.keep)) {
                RowLabel(Strings.Telemetry.keep, Strings.Telemetry.keepDetail)
            }
            receiver
        } header: {
            Text(Strings.Telemetry.ownHeading)
        } footer: {
            Text(Strings.Telemetry.ownAbout).foregroundStyle(.secondary)
        }
    }

    private var receiver: some View {
        LabeledContent {
            HStack(spacing: 8) {
                TextField(Strings.Telemetry.receiver, text: $address, prompt: Text(verbatim: "http://localhost:4318"))
                    .labelsHidden()
                    .textFieldStyle(.roundedBorder)
                    .frame(width: 210)
                    .disabled(viewModel.endpointOverruled != nil)
                    .onSubmit(save)
                Button(Strings.Telemetry.test) {
                    save()
                    viewModel.testTelemetry(endpoint: written)
                }
                .disabled(written.isEmpty || viewModel.telemetryTest == .running(endpoint: written))
            }
        } label: {
            RowLabel(Strings.Telemetry.receiver, detail)
        }
        .onAppear { address = saved }
        .onChange(of: saved) { _, new in address = new }
        // Whoever closes the page has meant what they wrote.
        .onDisappear(perform: save)
    }

    private var saved: String { viewModel.endpointOverruled ?? viewModel.config.telemetry.endpoint }
    private var written: String { address.trimmingCharacters(in: .whitespacesAndNewlines) }

    private var detail: String {
        if viewModel.endpointOverruled != nil { return Strings.Telemetry.setByEnvironment }
        return switch viewModel.telemetryTest {
        case .running(written): Strings.Telemetry.testing
        case .done(written, nil): Strings.Telemetry.testFine
        case .done(written, .some(let why)): why
        default: Strings.Telemetry.receiverDetail
        }
    }

    private func save() {
        let new = written
        guard viewModel.endpointOverruled == nil, new != viewModel.config.telemetry.endpoint else { return }
        viewModel.updateConfig { $0.telemetry.endpoint = new }
    }
}
