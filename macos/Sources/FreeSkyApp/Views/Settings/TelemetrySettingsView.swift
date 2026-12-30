import FreeSkyKit
import SwiftUI

/// Off, Minimal or Full. On the page about privacy, and at the end of the setup.
struct UsageLevelPicker: View {
    let viewModel: AppViewModel

    var body: some View {
        let overruled = viewModel.usageOverruled
        let level = overruled ?? viewModel.config.telemetry.usage
        let levels = overruled.map { [$0] } ?? viewModel.usageLevelsToChoose
        Picker(selection: Binding(
            get: { level },
            set: { new in viewModel.updateConfig { $0.telemetry.usage = new } }
        )) {
            ForEach(levels, id: \.self) { Text(Strings.Telemetry.name($0)).tag($0) }
        } label: {
            RowLabel(
                Strings.Telemetry.usage,
                overruled == nil ? Strings.Telemetry.detail(level) : Strings.Telemetry.setByEnvironment
            )
        }
        .disabled(levels.count < 2)
    }
}

/// What the owner keeps for themselves.
struct OwnMeasurementsSection: View {
    let viewModel: AppViewModel

    var body: some View {
        Section {
            Toggle(isOn: viewModel.binding(\.telemetry.keep)) {
                RowLabel(Strings.Telemetry.keep, Strings.Telemetry.keepDetail)
            }
            Text(Strings.Telemetry.receivers)
            ForEach(Signal.allCases, id: \.self) { ReceiverRow(viewModel: viewModel, signal: $0) }
            // The core says "Enter it below" about an address.
            TokenRow(viewModel: viewModel)
        } header: {
            Text(Strings.Telemetry.ownHeading)
        } footer: {
            Text(Strings.Telemetry.ownAbout).foregroundStyle(.explanation)
        }
        .disabled(viewModel.areProtectedSettingsLocked)
    }
}

/// As wide as the longest word on a button there, so that all fields begin at the same place.
private let besideField: CGFloat = 32

/// Where one signal goes, and whether somebody takes it there.
private struct ReceiverRow: View {
    let viewModel: AppViewModel
    let signal: Signal
    @State private var address = ""
    @FocusState private var isWriting: Bool

    var body: some View {
        let state = viewModel.receiverState(of: signal, address: written)
        LabeledContent {
            HStack(spacing: 8) {
                TextField(Strings.Telemetry.name(signal), text: $address, prompt: prompt)
                    .labelsHidden()
                    .textFieldStyle(.roundedBorder)
                    // On the right of a row it would be written from the right.
                    .multilineTextAlignment(.leading)
                    .frame(width: 250)
                    .focused($isWriting)
                    .disabled(isOverruled)
                    .onSubmit(save)
                Button {
                    save()
                    viewModel.testTelemetry(signal, endpoint: written)
                } label: {
                    Text(Strings.Telemetry.test).frame(minWidth: besideField)
                }
                .accessibilityLabel("\(Strings.Telemetry.test): \(Strings.Telemetry.name(signal))")
                .disabled(written.isEmpty || state == .testing)
            }
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(Strings.Telemetry.name(signal))
                StateLine(state: state)
            }
        }
        .onAppear { address = saved }
        .onChange(of: saved) { _, new in address = new }
        // As everywhere on the Mac, what was written counts when the owner goes on to something else.
        .onChange(of: isWriting) { if !isWriting { save() } }
        .onChange(of: viewModel.areSettingsOpen) { if !viewModel.areSettingsOpen { save() } }
        .onDisappear(perform: save)
    }

    private var isOverruled: Bool { viewModel.receiversOverruled[signal] != nil }
    private var saved: String { viewModel.receiver(of: signal) }
    private var written: String { address.trimmingCharacters(in: .whitespacesAndNewlines) }
    /// An example would look like an address where none can be written.
    private var prompt: Text? { isOverruled ? nil : Text(verbatim: Strings.Telemetry.example(signal)) }

    private func save() {
        let new = written
        guard !isOverruled, !viewModel.areProtectedSettingsLocked, new != saved else { return }
        viewModel.updateConfig { $0.telemetry.receivers[signal] = new }
    }
}

/// What the receivers want to see. It is written here, and never shown again.
private struct TokenRow: View {
    let viewModel: AppViewModel
    @State private var entered = ""
    @State private var isReplacing = false
    @FocusState private var isWriting: Bool

    var body: some View {
        LabeledContent {
            HStack(spacing: 8) {
                if viewModel.isTokenOverruled {
                    EmptyView()
                } else if isKept && !isReplacing {
                    Button(Strings.Telemetry.replace) { isReplacing = true }
                        .accessibilityLabel("\(Strings.Telemetry.replace): \(Strings.Telemetry.token)")
                    Button(Strings.Telemetry.remove) { viewModel.setTelemetryToken(nil) }
                        .accessibilityLabel("\(Strings.Telemetry.remove): \(Strings.Telemetry.token)")
                } else {
                    SecureField(Strings.Telemetry.token, text: $entered, prompt: Text(verbatim: prompt))
                        .labelsHidden()
                        .textFieldStyle(.roundedBorder)
                        .multilineTextAlignment(.leading)
                        // The second button takes its room from the field, so that nothing moves.
                        .frame(width: isKept ? 176 : 250)
                        .focused($isWriting)
                        .onAppear { isWriting = isReplacing }
                        .onSubmit(save)
                    if isKept { Button(Strings.Connect.cancel, action: giveUp) }
                    Button(action: save) { Text(Strings.Telemetry.save).frame(minWidth: besideField) }
                        .accessibilityLabel("\(Strings.Telemetry.save): \(Strings.Telemetry.token)")
                        .disabled(written.isEmpty)
                }
            }
        } label: {
            VStack(alignment: .leading, spacing: 2) {
                Text(Strings.Telemetry.token)
                if viewModel.isTokenOverruled {
                    StateLine(state: .setByEnvironment(isOff: false))
                } else if let refusal = viewModel.tokenRefusal {
                    StateLine(state: .failed(refusal))
                } else {
                    Text(isKept ? Strings.Telemetry.tokenKept : Strings.Telemetry.tokenAbout)
                        .font(.callout)
                        .foregroundStyle(.explanation)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        // It was about what stood there before.
        .onChange(of: entered) { viewModel.dismissTokenRefusal() }
        .onChange(of: viewModel.tokenRevision, giveUp)
        // Nobody has said that it counts, so it does not wait in a window nobody sees.
        .onChange(of: viewModel.areSettingsOpen) { if !viewModel.areSettingsOpen { giveUp() } }
        .onDisappear(perform: giveUp)
    }

    private var isKept: Bool { viewModel.config.telemetry.hasToken }
    private var prompt: String { isKept ? Strings.Telemetry.tokenOrHeader : Strings.Telemetry.tokenExample }
    private var written: String { entered.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func save() {
        if !written.isEmpty { viewModel.setTelemetryToken(written) }
    }

    private func giveUp() {
        entered = ""
        isReplacing = false
        viewModel.dismissTokenRefusal()
    }
}

private struct StateLine: View {
    let state: ReceiverState

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 4) {
            switch state {
            case .connected: Image(systemName: "checkmark.circle.fill").foregroundStyle(.green).accessibilityHidden(true)
            case .failed: Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange).accessibilityHidden(true)
            default: EmptyView()
            }
            Text(Strings.Telemetry.state(state))
                .foregroundStyle(.explanation)
                .fixedSize(horizontal: false, vertical: true)
        }
        .font(.callout)
    }
}
