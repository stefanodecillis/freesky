import AppKit
import FreeSkyKit
import SwiftUI

struct PrivacySettingsView: View {
    @Bindable var viewModel: AppViewModel
    @State private var isChoosing = false
    @Environment(\.undoManager) private var undoManager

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
                        Button(role: .destructive) { remove(id) } label: {
                            Image(systemName: "minus.circle.fill").frame(width: 24, height: 24)
                        }
                        .buttonStyle(.round)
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

extension PrivacySettingsView {
    /// It may have been a password manager, and one click is easily made: Command Z brings it back.
    private func remove(_ id: String) {
        let place = viewModel.config.privacy.excludedApps.firstIndex(of: id) ?? 0
        viewModel.updateConfig { $0.privacy.excludedApps.removeAll { $0 == id } }
        undoManager?.registerUndo(withTarget: viewModel) { viewModel in
            MainActor.assumeIsolated {
                guard !viewModel.areProtectedSettingsLocked else { return NSSound.beep() }
                viewModel.updateConfig { config in
                    guard !config.privacy.excludedApps.contains(id) else { return }
                    config.privacy.excludedApps.insert(id, at: min(place, config.privacy.excludedApps.count))
                }
            }
        }
    }
}

struct PermissionRow: View {
    let viewModel: AppViewModel
    let permission: Permission
    /// Of several buttons only one stands out.
    var isLeading = false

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
                let allow = Button(Strings.Permissions.allow) { viewModel.requestPermission(permission) }
                    .accessibilityLabel("\(Strings.Permissions.allow): \(title)")
                if isLeading { allow.leadingButton() } else { allow }
            case .unavailable:
                Text(Strings.Permissions.unavailable).foregroundStyle(.explanation)
            }
        } label: {
            RowLabel(title, Strings.Permissions.detail(permission))
        }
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
    @FocusState private var isSearching: Bool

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
                .focused($isSearching)
                // Return takes the first, so that nobody has to go for the pointer after typing a name.
                .onSubmit {
                    guard !wanted.isEmpty else { return }
                    if let first = found.first { add(first.bundleID) } else if wanted.contains(".") { add(wanted) }
                }
                .padding(12)
            List {
                ForEach(found) { app in
                    RowButton { add(app.bundleID) } label: { AppLabel(app: app) }
                }
                // An application that is not installed here yet, or not found.
                if found.isEmpty, wanted.contains(".") {
                    RowButton { add(wanted) } label: { Text(Strings.Privacy.addIdentifier(wanted)) }
                } else if found.isEmpty {
                    Text(Strings.Privacy.nothingFound).foregroundStyle(.explanation)
                }
            }
            .listStyle(.inset)
        }
        .frame(width: 320, height: 360)
        .onAppear {
            apps = AppCatalog.discoverApplications(excluding: [])
            isSearching = true
        }
    }

    private func add(_ id: String) {
        viewModel.updateConfig { config in
            if !config.privacy.excludedApps.contains(id) { config.privacy.excludedApps.append(id) }
        }
        search = ""
    }
}
