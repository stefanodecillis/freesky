import FreeSkyKit
import SwiftUI

/// What FreeSky costs the Mac, where its time goes and what went wrong. Each section reads the report by
/// itself, so that a new one every two seconds does not touch the fields at the end.
struct DiagnosticsSettingsView: View {
    let viewModel: AppViewModel

    var body: some View {
        Form {
            NowSection(viewModel: viewModel)
            LastHourSection(viewModel: viewModel)
            TimingsSection(viewModel: viewModel)
            IncidentsSection(viewModel: viewModel)
            LockedNotice(viewModel: viewModel)
            OwnMeasurementsSection(viewModel: viewModel)
        }
    }
}

private struct NowSection: View {
    let viewModel: AppViewModel

    var body: some View {
        let processes = viewModel.diagnostics?.processes ?? []
        Section {
            if processes.isEmpty {
                Text(Strings.Diagnostics.measuring).foregroundStyle(.explanation)
            }
            ForEach(processes, id: \.who) { process in
                LabeledContent {
                    HStack(spacing: 0) {
                        // Only once there are two measurements to compare.
                        if let now = process.now {
                            Text(Strings.Diagnostics.share(now)).foregroundStyle(.primary)
                        }
                        Text(Strings.Diagnostics.memory(process.memory)).foregroundStyle(.explanation)
                            .frame(width: 76, alignment: .trailing)
                    }
                    .monospacedDigit()
                } label: {
                    RowLabel(Strings.Diagnostics.name(process.who), Strings.Diagnostics.detail(process))
                }
            }
        } header: {
            Text(Strings.Diagnostics.now)
        } footer: {
            Text(Strings.Diagnostics.nowAbout).foregroundStyle(.explanation)
        }
    }
}

private struct LastHourSection: View {
    let viewModel: AppViewModel

    var body: some View {
        let hour = LastHour(viewModel.diagnostics?.minutes ?? [])
        Section {
            if hour.isEmpty {
                Text(Strings.Diagnostics.noMinuteYet).foregroundStyle(.explanation)
            } else {
                LastHourChart(hour: hour).padding(.vertical, 4)
            }
        } header: {
            Text(Strings.Diagnostics.lastHour)
        } footer: {
            Text(viewModel.isLastHourKept ? Strings.Diagnostics.lastHourAbout : Strings.Diagnostics.onlyWhileOpen)
                .foregroundStyle(.explanation)
        }
    }
}

private struct TimingsSection: View {
    let viewModel: AppViewModel

    var body: some View {
        let timings = viewModel.diagnostics?.timings ?? []
        Section(Strings.Diagnostics.timings) {
            if timings.isEmpty {
                Text(Strings.Diagnostics.noTimings).foregroundStyle(.explanation)
            }
            ForEach(timings, id: \.what) { timing in
                LabeledContent {
                    VStack(alignment: .trailing, spacing: 2) {
                        Text(Strings.Diagnostics.time(ms: timing.averageMs)).foregroundStyle(.primary)
                        if let longest = Strings.Diagnostics.longest(timing) {
                            Text(longest).font(.callout).foregroundStyle(.explanation)
                        }
                    }
                    .monospacedDigit()
                } label: {
                    RowLabel(Strings.Diagnostics.name(timing.what), Strings.Diagnostics.detail(timing))
                }
            }
        }
    }
}

private struct IncidentsSection: View {
    let viewModel: AppViewModel
    private static let most = 5

    var body: some View {
        let incidents = (viewModel.diagnostics?.incidents ?? []).prefix(Self.most)
        Section(Strings.Diagnostics.incidents) {
            if incidents.isEmpty {
                Text(Strings.Diagnostics.noIncidents).foregroundStyle(.explanation)
            }
            ForEach(Array(incidents.enumerated()), id: \.offset) { _, incident in
                RowLabel(Strings.Diagnostics.title(incident), Strings.Diagnostics.detail(incident))
            }
        }
    }
}
