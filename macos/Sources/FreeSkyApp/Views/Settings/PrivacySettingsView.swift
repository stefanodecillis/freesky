import AppKit
import FreeSkyKit
import SwiftUI

struct PrivacySettingsView: View {
    @Bindable var viewModel: AppViewModel
    @State private var isChoosing = false

    var body: some View {
        Form {
            LockedNotice(viewModel: viewModel)
            Section(Strings.Permissions.heading) {
                ForEach([Permission.screenCapture, .accessibility, .microphone], id: \.self) {
                    PermissionRow(viewModel: viewModel, permission: $0)
                }
            }
            .disabled(viewModel.areProtectedSettingsLocked)
            // Whoever wants to send less can do so at any time.
            Section {
                UsageLevelPicker(viewModel: viewModel)
            } header: {
                Text(Strings.Telemetry.usageHeading)
            } footer: {
                Text(Strings.Telemetry.usageAbout).foregroundStyle(.explanation)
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
                        .foregroundStyle(.explanation)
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
                Text(Strings.Privacy.excludedDetail).foregroundStyle(.explanation)
            }
            .disabled(viewModel.areProtectedSettingsLocked)
            Section {} footer: {
                Text(Strings.Privacy.staysHere).foregroundStyle(.explanation)
            }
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
        let title = Strings.Permissions.title(permission)
        LabeledContent {
            switch status {
            case .granted:
                HStack(spacing: 5) {
                    Image(systemName: "checkmark.circle.fill").foregroundStyle(.green).accessibilityHidden(true)
                    Text(Strings.Permissions.granted)
                }
            case .denied:
                Button(Strings.Permissions.openSettings) { viewModel.openPermissionSettings(permission) }
                    .accessibilityLabel("\(Strings.Permissions.openSettings): \(title)")
            case .notDetermined:
                Button(Strings.Permissions.allow) { viewModel.requestPermission(permission) }
                    .leadingButton()
                    .accessibilityLabel("\(Strings.Permissions.allow): \(title)")
            case .unavailable:
                Text(Strings.Permissions.unavailable).foregroundStyle(.explanation)
            }
        } label: {
            RowLabel(title, Strings.Permissions.detail(permission))
        }
        .labeledContentStyle(.halfway)
    }
}

private struct AppLabel: View {
    let app: AppCatalogEntry
    @Environment(\.isStaticPreviewRender) private var isPicture

    var body: some View {
        HStack(spacing: 10) {
            icon.frame(width: 26, height: 26).accessibilityHidden(true)
            Text(app.displayName)
        }
        .help(app.bundleID)
    }

    @ViewBuilder
    private var icon: some View {
        if isPicture {
            // The real ones would tell what is installed where the picture is made.
            RoundedRectangle(cornerRadius: 6, style: .continuous).fill(Color.gray.gradient).padding(1)
                .overlay { Text(app.displayName.prefix(1)).font(.system(size: 14, weight: .semibold)).foregroundStyle(.white) }
        } else {
            Image(nsImage: AppCatalog.icon(for: app)).resizable().interpolation(.high)
        }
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
                    Text(Strings.Privacy.nothingFound).foregroundStyle(.explanation)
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
