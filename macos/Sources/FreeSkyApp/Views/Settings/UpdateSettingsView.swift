import FreeSkyKit
import SwiftUI

/// The group "Updates" on the page General.
struct UpdateSettings: View {
    @Bindable var viewModel: AppViewModel

    private var updater: Updater { viewModel.updater }

    var body: some View {
        Section(Strings.Updates.heading) {
            LabeledContent {
                action
            } label: {
                // The time in it goes on while the page is open.
                TimelineView(.periodic(from: .now, by: 60)) { time in
                    RowLabel(
                        Strings.Updates.version(updater.version),
                        Strings.Updates.line(updater.state, isAutomatic: updater.isAutomatic, now: time.date)
                    )
                }
            }
            if updater.isAble {
                Group {
                    Toggle(isOn: viewModel.binding(\.updates.automatic)) {
                        RowLabel(Strings.Updates.automatic, Strings.Updates.automaticDetail)
                    }
                    Picker(Strings.Updates.versions, selection: viewModel.binding(\.updates.channel)) {
                        ForEach(UpdateChannel.allCases, id: \.self) { Text(Strings.Updates.name($0)).tag($0) }
                    }
                }
                .disabled(viewModel.areProtectedSettingsLocked)
            }
            if updater.isAhead {
                VStack(alignment: .leading, spacing: 2) {
                    Text(Strings.Updates.ahead)
                        .font(.callout)
                        .foregroundStyle(.explanation)
                        .fixedSize(horizontal: false, vertical: true)
                    Link(Strings.Updates.downloadStable, destination: Updater.stable)
                }
            }
            Link(Strings.Updates.whatsNew, destination: updater.notes)
        }
    }

    @ViewBuilder
    private var action: some View {
        switch updater.state {
        case .checking, .downloading:
            ProgressView().controlSize(.small)
        case .ready:
            Button(Strings.Updates.restartNow) { viewModel.restartToUpdate() }.disabled(viewModel.isTaskRunning)
        case .found:
            Button(Strings.Updates.download) { updater.get() }
        case .failed:
            Button(Strings.Connect.tryAgain) { updater.check() }
        case .current, .needsNewerSystem:
            Button(Strings.Updates.checkNow) { updater.check() }
        case .misplaced(.passing):
            // It starts again from there.
            Button(Strings.Updates.move) { viewModel.onMove?() }.disabled(viewModel.isTaskRunning)
        case .ownBuild, .misplaced:
            EmptyView()
        }
    }
}
