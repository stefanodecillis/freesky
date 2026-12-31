import FreeSkyKit
import SwiftUI

/// What the owner is about to connect.
struct ConnectRequest: Identifiable, Equatable {
    let service: AIService
    var address = ""
    var id: String { service.id }

    init(_ service: AIService) {
        self.service = service
    }

    /// To enter the key or to sign in again.
    init(_ provider: Provider) {
        service = AIService.of(provider)
        if service == .server { address = provider.baseUrl }
    }
}

/// Everything that can be connected, each with one button. Later on it is one menu: whoever has an AI
/// comes to choose models, not to read this again.
struct ServicesSection: View {
    let viewModel: AppViewModel
    @Binding var asking: ConnectRequest?
    /// Not where the page itself is called like that.
    var isFirstNamed = true

    var body: some View {
        let services = AIService.offered(besides: viewModel.config.providers)
        if viewModel.config.providers.isEmpty {
            Section {
                ForEach(services) { service in
                    ServiceRow(look: service.look, title: service.name, detail: Strings.Connect.detail(service)) {
                        if service == .chatGPT {
                            button(service).leadingButton()
                        } else {
                            button(service)
                        }
                    }
                }
            } header: {
                if isFirstNamed { Text(Strings.Connect.first) }
            }
        } else {
            Section {
                HStack {
                    RowLabel(Strings.Connect.another, Strings.Connect.anotherDetail)
                    Spacer(minLength: 8)
                    Menu(Strings.Connect.connect) {
                        ForEach(services) { service in
                            Button { asking = ConnectRequest(service) } label: {
                                Label { Text(service.name) } icon: { Image(nsImage: service.look.icon.image(size: 16)) }
                            }
                        }
                    }
                    .fixedSize()
                    .accessibilityLabel(Strings.Connect.another)
                }
            }
        }
    }

    private func button(_ service: AIService) -> some View {
        Button(Strings.Connect.button(service)) { asking = ConnectRequest(service) }
            .accessibilityLabel(Strings.Connect.button(service) + (service == .chatGPT ? "" : " " + service.name))
    }
}

/// With a sign before it, and the buttons halfway up.
struct ServiceRow<Buttons: View>: View {
    let look: IconTile.Look
    let title: String
    let detail: String
    var isTrouble = false
    @ViewBuilder let buttons: Buttons

    var body: some View {
        HStack(spacing: 10) {
            IconTile(look: look, size: 30)
            RowLabel(title, detail, isTrouble: isTrouble)
            Spacer(minLength: 8)
            buttons
        }
    }
}

/// Asks for what is needed, at most a key and an address, and shows how it goes.
struct ConnectSheet: View {
    let viewModel: AppViewModel
    let request: ConnectRequest
    @Environment(\.dismiss) private var dismiss
    @State private var key = ""
    @State private var address = ""
    @State private var isKeyShown = false
    /// The link that is in the browser now.
    @State private var hasCopied = false
    /// Here, and not some time before. The sheet goes on telling how it goes.
    @State private var hasSetUpListening = false
    @FocusState private var focus: Field?

    private enum Field { case key, address }

    private var service: AIService { request.service }

    var body: some View {
        VStack(spacing: 14) {
            IconTile(look: service.look, size: 52)
            Text(isDone ? Strings.Connect.planInUse : Strings.Connect.title(service))
                .font(.title2.weight(.semibold))
            explanation
            fields
            progress
            buttons.padding(.top, 6)
        }
        .padding(24)
        .frame(width: 400)
        .onAppear {
            address = request.address
            switch service.way {
            // Not again if it is under way or done. Only the owner's click opens another page.
            case .signIn, .local: if viewModel.connectStep == nil { start() }
            case .key: focus = .key
            case .address: focus = address.isEmpty ? .address : .key
            }
        }
        .onChange(of: viewModel.connectStep) {
            // The first time with a plan there is something to know.
            if isDone && service != .chatGPT { dismiss() }
            hasCopied = false
            // What has to be corrected has the keyboard. Until now the fields could not have it.
            if hasFailed {
                // As when it was opened: an address that was known already is not what is wrong.
                let first: Field? = switch service.way {
                case .address: request.address.isEmpty ? .address : .key
                case .key: .key
                case .signIn, .local: nil
                }
                Task { focus = first }
            }
        }
        .onDisappear { viewModel.endConnecting() }
    }

    private var isDone: Bool {
        if case .done = viewModel.connectStep { true } else { false }
    }

    private var canStart: Bool {
        let given = { (text: String) in !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        return switch service.way {
        case .signIn, .local: true
        case .key: given(key)
        case .address: given(address)
        }
    }

    private func start() {
        // A page that shows an error does not come back to us. The core gives the attempt before it up.
        guard canStart, !viewModel.isConnecting || isInBrowser else { return }
        let key = key.isEmpty ? nil : key
        viewModel.connect(service == .server ? .server(address: address, key: key) : .service(service.id, key: key))
    }

    private var explanation: some View {
        VStack(spacing: 6) {
            Text(isDone ? Strings.Connect.planInUseDetail : Strings.Connect.explanation(service))
                .foregroundStyle(.explanation)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
            if let page = service.keyPage {
                Link(Strings.Connect.getKey, destination: page)
            } else if isDone {
                Link(Strings.Connect.manageUsage, destination: Strings.Connect.usagePage)
            }
            if isDone && (!viewModel.config.somebodyListens || hasSetUpListening) {
                VStack(spacing: 8) { listening }.padding(.top, 10)
            }
        }
    }

    @ViewBuilder
    private var listening: some View {
        let here = viewModel.listeningRow
        Text(here?.line ?? viewModel.modelMenu(.listening).detail(.listening))
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
        if let progress = here?.progress { DownloadBar(progress: progress) }
        if let button = here?.button {
            ListeningSetupButton(viewModel: viewModel, button: button) { hasSetUpListening = true }
        }
    }

    @ViewBuilder
    private var fields: some View {
        VStack(alignment: .leading, spacing: 12) {
            if service.way == .address {
                named(Strings.Connect.address) {
                    TextField(Strings.Connect.address, text: $address, prompt: Text(Strings.Connect.addressPrompt))
                        .focused($focus, equals: .address)
                        .onSubmit(start)
                        // By itself, a field outside of a form tells VoiceOver only its example.
                        .accessibilityLabel(Strings.Connect.address)
                }
            }
            if service.way == .address || service.way == .key {
                named(Strings.Connect.key) {
                    HStack(spacing: 6) {
                        keyField.focused($focus, equals: .key).onSubmit(start).accessibilityLabel(Strings.Connect.key)
                        // It is pasted, and whoever did so may want to see what has come.
                        let does = isKeyShown ? Strings.Connect.hideKey : Strings.Connect.showKey
                        Button {
                            isKeyShown.toggle()
                            Task { focus = .key }
                        } label: {
                            Image(systemName: isKeyShown ? "eye.slash" : "eye").frame(width: 24, height: 24)
                        }
                        .buttonStyle(.round)
                        .foregroundStyle(.explanation)
                        .help(does)
                        .accessibilityLabel(does)
                        // Whoever has emptied it can still hide the next one.
                        .disabled(key.isEmpty && !isKeyShown)
                    }
                }
            }
        }
        .textFieldStyle(.roundedBorder)
        .controlSize(.large)
        .disabled(viewModel.isConnecting)
    }

    @ViewBuilder
    private var keyField: some View {
        let prompt = Text(service.way == .key ? Strings.Connect.keyPrompt : Strings.Connect.keyIfNeeded)
        if isKeyShown {
            TextField(Strings.Connect.key, text: $key, prompt: prompt)
        } else {
            SecureField(Strings.Connect.key, text: $key, prompt: prompt)
        }
    }

    /// The example in a field is gone with the first letter, and then two fields look the same.
    private func named(_ name: String, @ViewBuilder field: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(name).font(.callout.weight(.medium)).accessibilityHidden(true)
            field()
        }
    }

    @ViewBuilder
    private var progress: some View {
        switch viewModel.connectStep {
        case .browser(let page):
            waiting(Strings.Connect.inBrowser)
            Text(Strings.Connect.browserHelp(service))
                .foregroundStyle(.explanation)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
            // For another browser, or another profile of it.
            Button(hasCopied ? Strings.Connect.linkCopied : Strings.Connect.copyLink) {
                NSPasteboard.general.clearContents()
                hasCopied = NSPasteboard.general.setString(page, forType: .string)
                viewModel.onAnnounce?(Strings.Connect.linkCopied, true)
            }
            .buttonStyle(.link)
        case .checking:
            waiting(Strings.Connect.checking)
        case .failed(let message, let hint):
            VStack(spacing: 3) {
                // The sign is red. The words have to be read.
                Label {
                    Text(message).fontWeight(.semibold)
                } icon: {
                    Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.red)
                }
                if let hint { Text(hint).foregroundStyle(.explanation) }
            }
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
        case .done, .cancelled, nil:
            EmptyView()
        }
    }

    private func waiting(_ text: String) -> some View {
        HStack(spacing: 8) {
            ProgressView().controlSize(.small)
            Text(text)
        }
    }

    @ViewBuilder
    private var buttons: some View {
        if isDone {
            Button(Strings.Connect.gotIt) { dismiss() }
                .leadingButton()
                .keyboardShortcut(.defaultAction)
        } else {
            HStack {
                Button(Strings.Connect.cancel, role: .cancel) { dismiss() }
                    .quietButton()
                    .keyboardShortcut(.cancelAction)
                if service.way == .key || service.way == .address || hasFailed {
                    Button(hasFailed ? Strings.Connect.tryAgain : Strings.Connect.connect, action: start)
                        .leadingButton()
                        .keyboardShortcut(.defaultAction)
                        .disabled(!canStart || viewModel.isConnecting)
                } else if isInBrowser {
                    Button(Strings.Connect.tryAgain, action: start).quietButton()
                }
            }
        }
    }

    private var isInBrowser: Bool {
        if case .browser = viewModel.connectStep { true } else { false }
    }

    private var hasFailed: Bool {
        if case .failed = viewModel.connectStep { true } else { false }
    }
}
