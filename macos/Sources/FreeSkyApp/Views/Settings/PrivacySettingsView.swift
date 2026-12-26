import AppKit
import FreeSkyKit
import SwiftUI

struct PrivacySettingsView: View {
    @Bindable var viewModel: AppViewModel
    @State private var isChoosing = false
    @State private var isResetting = false

    var body: some View {
        Form {
            LockedNotice(viewModel: viewModel)
            Section(Strings.Permissions.heading) {
                ForEach([Permission.screenCapture, .accessibility, .microphone], id: \.self) {
                    PermissionRow(viewModel: viewModel, permission: $0)
                }
            }
            Section {
                ForEach(viewModel.config.privacy.excludedApps, id: \.self) { id in
                    let app = AppCatalog.entry(for: id)
                    LabeledContent {
                        Button(role: .destructive) {
                            viewModel.updateConfig { $0.privacy.excludedApps.removeAll { $0 == id } }
                        } label: {
                            Image(systemName: "minus.circle.fill").frame(width: 24, height: 24)
                        }
                        .buttonStyle(.area)
                        .foregroundStyle(.secondary)
                        .help(Strings.Privacy.remove)
                        .accessibilityLabel("\(Strings.Privacy.remove) \(app.displayName)")
                    } label: {
                        AppLabel(app: app)
                    }
                }
                Button(Strings.Privacy.add) { isChoosing = true }
                    .popover(isPresented: $isChoosing, arrowEdge: .bottom) { AppChooser(viewModel: viewModel) }
            } header: {
                Text(Strings.Privacy.excluded)
            } footer: {
                Text(Strings.Privacy.excludedDetail).foregroundStyle(.secondary)
            }
            Section(Strings.Privacy.memory) {
                Toggle(isOn: viewModel.binding(\.privacy.remember)) {
                    RowLabel(Strings.Privacy.remember, Strings.Privacy.rememberDetail)
                }
                LabeledContent {
                    Button(Strings.Privacy.forget) { isResetting = true }
                } label: {
                    RowLabel(
                        Strings.Privacy.forgetTitle,
                        viewModel.memoryResetNoticeVisible ? Strings.Privacy.forgotten : nil
                    )
                }
            }
            Section {} footer: {
                Text(Strings.Privacy.staysHere).foregroundStyle(.secondary)
            }
        }
        .disabled(viewModel.areProtectedSettingsLocked)
        .confirmationDialog(Strings.Privacy.forgetQuestion, isPresented: $isResetting) {
            Button(Strings.Privacy.forget, role: .destructive) { viewModel.resetMemory() }
        }
        .task {
            // The owner may be granting them in System Settings meanwhile.
            while !Task.isCancelled {
                await viewModel.onPollPermissions?()
                try? await Task.sleep(for: .seconds(2))
            }
        }
    }
}

struct PermissionRow: View {
    let viewModel: AppViewModel
    let permission: Permission

    var body: some View {
        let status = viewModel.permissions[permission] ?? .notDetermined
        LabeledContent {
            switch status {
            case .granted:
                Label(Strings.Permissions.granted, systemImage: "checkmark.circle.fill").foregroundStyle(.green)
            case .denied:
                Button(Strings.Permissions.openSettings) { viewModel.openPermissionSettings(permission) }
            case .notDetermined:
                Button(Strings.Permissions.allow) { viewModel.requestPermission(permission) }.leadingButton()
            case .unavailable:
                Text(Strings.Permissions.unavailable).foregroundStyle(.secondary)
            }
        } label: {
            RowLabel(Strings.Permissions.title(permission), Strings.Permissions.detail(permission))
        }
    }
}

private struct AppLabel: View {
    let app: AppCatalogEntry

    var body: some View {
        HStack(spacing: 10) {
            if let icon = AppCatalog.icon(for: app) {
                Image(nsImage: icon).resizable().interpolation(.high).frame(width: 26, height: 26)
                    .accessibilityHidden(true)
            } else {
                IconTile(symbol: app.fallbackSymbol, tint: .gray, size: 24).frame(width: 26, height: 26)
            }
            Text(app.displayName)
        }
        .help(app.bundleID)
    }
}

private struct AppChooser: View {
    let viewModel: AppViewModel
    @State private var apps: [AppCatalogEntry] = []
    @State private var search = ""

    var body: some View {
        let wanted = search.trimmingCharacters(in: .whitespacesAndNewlines)
        let found = apps.filter { app in
            !viewModel.config.privacy.excludedApps.contains(app.bundleID) && (wanted.isEmpty
                || app.displayName.localizedCaseInsensitiveContains(wanted)
                || app.bundleID.localizedCaseInsensitiveContains(wanted))
        }
        VStack(spacing: 0) {
            TextField(Strings.Privacy.search, text: $search)
                .textFieldStyle(.roundedBorder)
                .padding(12)
            List {
                ForEach(found) { app in
                    Button { add(app.bundleID) } label: {
                        AppLabel(app: app).frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 2)
                    }
                    .buttonStyle(.area)
                }
                // An application that is not installed here yet, or not found.
                if found.isEmpty, wanted.contains(".") {
                    Button { add(wanted) } label: {
                        Text(Strings.Privacy.addIdentifier(wanted)).frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .buttonStyle(.area)
                } else if found.isEmpty {
                    Text(Strings.Privacy.nothingFound).foregroundStyle(.secondary)
                }
            }
            .listStyle(.inset)
        }
        .frame(width: 320, height: 360)
        .onAppear { apps = AppCatalog.discoverApplications(excluding: []) }
    }

    private func add(_ id: String) {
        viewModel.updateConfig { config in
            if !config.privacy.excludedApps.contains(id) { config.privacy.excludedApps.append(id) }
        }
        search = ""
    }
}
