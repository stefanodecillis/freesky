import AppKit
import FreeSkyKit
import Observation

public enum TopCorner: String, Equatable, Hashable, Sendable {
    case topLeft
    case topCentre
    case topRight
}

/// Whether a receiver for the owner's own measurements answers.
public enum TelemetryTest: Equatable, Sendable {
    case running(endpoint: String)
    case done(endpoint: String, error: String?)
}

/// What there is to say about the receiver of one signal.
public enum ReceiverState: Equatable, Sendable {
    case off
    case untested
    case testing
    case connected
    case failed(String)
    /// The environment decides, and this may be that nothing is sent.
    case setByEnvironment(isOff: Bool)
}

public enum SettingsSection: String, CaseIterable, Identifiable, Sendable {
    case ai
    case general
    case tasks
    case voice
    case memory
    case safety
    case privacy
    case instructions
    case diagnostics
    /// What is still being tried out. Always the last one.
    case lab

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .ai: Strings.Settings.Tabs.ai
        case .general: Strings.Settings.Tabs.general
        case .tasks: Strings.Settings.Tabs.tasks
        case .voice: Strings.Settings.Tabs.voice
        case .memory: Strings.Settings.Tabs.memory
        case .safety: Strings.Settings.Tabs.safety
        case .privacy: Strings.Settings.Tabs.privacy
        case .instructions: Strings.Settings.Tabs.instructions
        case .diagnostics: Strings.Settings.Tabs.diagnostics
        case .lab: Strings.Settings.Tabs.lab
        }
    }
}

public struct TranscriptItem: Identifiable, Equatable, Sendable {
    public let id: UInt64
    public let speaker: Speaker
    public var text: String
    public var done: Bool

    public init(id: UInt64, speaker: Speaker, text: String, done: Bool) {
        self.id = id
        self.speaker = speaker
        self.text = text
        self.done = done
    }
}

public struct PendingConfirmation: Equatable, Sendable {
    public let id: UInt64
    public let message: String
    public let risk: Risk
    public let presentedAt: TimeInterval

    public init(id: UInt64, message: String, risk: Risk, presentedAt: TimeInterval) {
        self.id = id
        self.message = message
        self.risk = risk
        self.presentedAt = presentedAt
    }
}

/// What the agent has to say without having been asked. It must not cover what the owner is looking at,
/// so it stands in the label below the bar.
public struct AgentWord: Equatable, Sendable {
    /// It waits for the answer. Anything else goes by itself.
    public let isQuestion: Bool
    public let text: String
}

public struct ProviderTestState: Equatable, Sendable {
    public let provider: String
    public let model: String
    public let isTesting: Bool
    public let error: String?
    public let latencyMs: UInt32?

    public init(
        provider: String,
        model: String,
        isTesting: Bool,
        error: String? = nil,
        latencyMs: UInt32? = nil
    ) {
        self.provider = provider
        self.model = model
        self.isTesting = isTesting
        self.error = error
        self.latencyMs = latencyMs
    }
}

public struct ProblemBanner: Equatable, Sendable {
    public let message: String
    public let hint: String?

    public init(message: String, hint: String?) {
        self.message = message
        self.hint = hint
    }
}

/// Pure 400 ms input guard preventing stray key presses from accidentally answering a confirmation card.
public struct ConfirmationInputGuard: Sendable {
    public static let minimumDelay: TimeInterval = 0.400

    public static func isAllowed(presentedAt: TimeInterval, now: TimeInterval) -> Bool {
        (now - presentedAt) >= minimumDelay
    }

    public static func remainingDelay(presentedAt: TimeInterval, now: TimeInterval) -> TimeInterval {
        max(0, minimumDelay - (now - presentedAt))
    }
}

/// What Return does in a question that has the keyboard.
public enum ConfirmationChoice: Sendable {
    case dontAllow, allowOnce
}

public enum ConfirmationKey: Sendable {
    /// Tab and the arrows. There are only two buttons.
    case other
    /// Return and Space.
    case choose
    /// Escape.
    case refuse

    init?(keyCode: UInt16) {
        switch keyCode {
        case 48, 123, 124: self = .other
        case 36, 49, 76: self = .choose
        case 53: self = .refuse
        default: return nil
        }
    }
}

/// Pure policy determining whether the floating panel may keep keyboard focus.
public enum PanelFocusPolicy {
    public static func canKeepKeyboardFocus(sessionState: SessionState, keepFocusSetting: Bool) -> Bool {
        switch sessionState {
        case .executing:
            return keepFocusSetting
        case .idle, .listening, .humanControl, .awaitingConfirmation:
            return true
        }
    }
}

@MainActor
@Observable
public final class AppViewModel {
    public var sessionState: SessionState = .idle
    public var messages: [TranscriptItem] = []
    public var lastActionOutcome: ActionOutcome?
    public var lastTaskSummary: String?
    /// What it did in that task, for whoever looks for it.
    private var lastSteps: [(id: UInt64, text: String, outcome: ActionOutcome?)] = []
    /// The task has not done anything yet.
    private var isNewTask = false
    public private(set) var desktopText: DesktopText?
    /// The writing on the desktop goes with the panel, and comes back with it.
    public var visibleDesktopText: DesktopText? { isPanelVisible ? desktopText : nil }
    /// Drawings go with the panel too. The pointer of a working agent does not.
    public var visibleOverlays: [OverlayItem] { isPanelVisible ? overlays : [] }
    /// To show it again after it was closed.
    public private(set) var lastAnswer: String?
    public private(set) var word: AgentWord?
    private var wordTask: Task<Void, Never>?
    private var desktopTextTask: Task<Void, Never>?
    /// For the tests, which have no time to read.
    var hurry: Double = 1
    public var lastUsage: Usage?
    public var overlays: [OverlayItem] = [] {
        didSet {
            if overlays.isEmpty != oldValue.isEmpty { onDrawings?(!overlays.isEmpty) }
        }
    }
    public var agentCursor: Point? {
        didSet {
            if agentCursor != oldValue { onAgentCursor?(agentCursor) }
        }
    }
    public var pendingConfirmation: PendingConfirmation?
    public var confirmationInputUnlocked: Bool = false
    /// Refusing is what Return does until the owner has gone over to the other button.
    public private(set) var confirmationChoice = ConfirmationChoice.dontAllow
    public var confirmationHasKeyboard = false {
        didSet { if !confirmationHasKeyboard { confirmationChoice = .dontAllow } }
    }
    public var capturingScreen: Bool = false
    public var capturingMicrophone: Bool = false
    /// Whether the owner is heard, and heard out.
    public private(set) var hearing: Hearing = .nothing
    /// Changes many times a second. Only `ListeningMeter` may read it.
    public private(set) var microphoneLevel: Float = 0
    public var permissions: [Permission: PermissionStatus] = [
        .screenCapture: .notDetermined,
        .accessibility: .notDetermined,
        .inputControl: .notDetermined,
        .microphone: .notDetermined,
    ]
    public var capabilities: Capabilities?
    public var config: Config = Config()
    /// Incremented on every `config_changed` event, even when the incoming config equals the previous one,
    /// so Settings views always snap back to what the core last confirmed.
    public var configRevision: UInt64 = 0
    public var keyPresence: [String: Bool] = [:]
    public var providerTests: [String: ProviderTestState] = [:]
    /// What each provider offers.
    public private(set) var modelLists: [String: ModelList] = [:]
    /// How far the present attempt to connect a provider is, until it has succeeded or is given up.
    public private(set) var connectStep: ConnectStep?
    /// How far listening on this Mac itself is.
    public private(set) var onDevice: OnDeviceSetup = .unsupported
    /// The owner wanted the microphone when nobody could listen, and the bar tells them how that goes on.
    public private(set) var isListeningWanted = false
    /// What VoiceOver knows of it.
    private var toldStage: ListeningStage?
    public var problem: ProblemBanner?
    public var hotKeyWarning: String?
    /// The application the agent works inside, behind what the user does. `nil`: on the whole screen.
    public var insideApp: String?
    /// It is not there yet: somebody is being asked.
    public var isWaitingToGoInside = false
    /// The last picture it has taken there, for a question about a step that the user cannot see.
    public var insidePicture: FreeSkyKit.Picture?
    /// What FreeSky knows about the owner.
    public private(set) var memory: [MemoryEntry] = []
    /// What the environment decides over the settings: how much FreeSky's makers get, and where the owner's
    /// own measurements go. Empty for nowhere.
    public private(set) var usageOverruled: UsageLevel?
    public private(set) var receiversOverruled: [Signal: String] = [:]
    /// The last one of each signal.
    public private(set) var telemetryTests: [Signal: TelemetryTest] = [:]
    /// The environment says how to get into the receivers.
    public private(set) var isTokenOverruled = false
    /// Why the access token the owner has entered last was not taken.
    public private(set) var tokenRefusal: String?
    /// Incremented each time one is kept or removed.
    public private(set) var tokenRevision: UInt64 = 0
    /// Comes only while the page with it is open.
    public private(set) var diagnostics: Diagnostics?
    private var isWatchingDiagnostics = false
    /// Why the owner's last change to it was refused.
    public private(set) var memoryRefusal: String?
    /// Incremented each time the core tells it, also when nothing has changed because a change was refused.
    public private(set) var memoryRevision: UInt64 = 0
    public private(set) var loginItemStatus: LoginItemStatus = .off
    public private(set) var loginItemFailed: Bool = false

    /// Preserved across minimising the panel and stopping tasks.
    public var draftText: String = ""
    public var isPanelVisible: Bool = false
    public var panelCorner: TopCorner = .topCentre
    /// The owner has clicked into the bar while the agent works. The keys go there until they have sent
    /// something or given it up.
    public private(set) var isTyping = false
    public var selectedSettingsSection: SettingsSection = .ai {
        didSet { watchDiagnostics() }
    }
    /// The window with the settings can be seen.
    public var areSettingsOpen = false {
        didSet { watchDiagnostics() }
    }

    /// It may also wait in the Dock.
    public var isSettingsWindowThere = false
    /// The one of the icon in the menu bar.
    public var isMenuOpen = false

    /// The window of the first setup can be seen.
    public var isSetupOpen = false

    public var onShowSettings: (() -> Void)?
    public var onShowFirstRun: (() -> Void)?
    public var onInitialConfigReceived: ((Config) -> Void)?
    public var onRequestPanelVisibility: ((Bool) -> Void)?
    public var onRequestCornerChange: ((TopCorner) -> Void)?
    public var onShortcutsChanged: ((General) -> Void)?
    public var onExcludedAppsChanged: (([String]) -> Void)?
    public var onOpenPermissionSettings: ((Permission) -> Void)?
    /// The owner is about to give it, whichever way leads to System Settings.
    public var onPermissionWanted: ((Permission) -> Void)?
    public var onPollPermissions: (() async -> Void)?
    /// Asks whether the task may end, and calls this if so.
    public var onAskToRestart: ((@escaping @MainActor () -> Void) -> Void)?
    /// To the Applications folder.
    public var onMove: (() -> Void)?
    public var onQuit: (() -> Void)?
    public var onOpenPage: ((URL) -> Void)?
    /// While the owner presses the keys for a new shortcut, the old ones must not do anything.
    public var onRecordShortcut: ((Bool) -> Void)?
    public var onAgentCursor: ((Point?) -> Void)?
    /// The keys have to go to the bar now.
    public var onKeyboardWanted: (() -> Void)?
    /// The question has to get them.
    public var onKeyboardWantedForConfirmation: (() -> Void)?
    /// The keyboard has to go to the answer on the screen.
    public var onReadAnswer: (() -> Void)?
    /// For VoiceOver: what comes up outside of what it is reading, and whether it cannot wait.
    public var onAnnounce: ((String, Bool) -> Void)?
    /// The last page of the setup is seen, and with it what can be chosen about usage data.
    public var isSetupAtItsEnd = false
    /// Whether something is drawn on the screen.
    public var onDrawings: ((Bool) -> Void)?
    /// The owner has clicked where the agent asked them to.
    public var onFollowed: ((Point) -> Void)?
    /// The task ended, however it ended.
    public var onTaskOver: (() -> Void)?
    /// Whether the Mac must stay on although nobody touches it.
    public var onStayAwake: ((Bool) -> Void)?

    public let updater: Updater

    private let core: any FreeSkyCore
    private let takeover: (any TakeoverControlling)?
    private let loginItem: (any LoginItemControlling)?
    private let isInputControlPermitted: @Sendable () -> Bool
    private let clock: @Sendable () -> TimeInterval
    private var hasReceivedInitialConfig = false
    private var lastConfirmedConfig: Config?
    private var eventTask: Task<Void, Never>?
    private var confirmationUnlockTask: Task<Void, Never>?

    public init(
        core: any FreeSkyCore,
        takeover: (any TakeoverControlling)? = nil,
        loginItem: (any LoginItemControlling)? = nil,
        updater: Updater? = nil,
        isInputControlPermitted: @escaping @Sendable () -> Bool = { false },
        clock: @escaping @Sendable () -> TimeInterval = { ProcessInfo.processInfo.systemUptime }
    ) {
        self.core = core
        self.takeover = takeover
        self.loginItem = loginItem
        self.updater = updater ?? Updater()
        self.isInputControlPermitted = isInputControlPermitted
        self.clock = clock
        self.updater.use = { [weak self] in self?.use ?? AppUse() }
    }

    public func startListeningToCore() {
        guard eventTask == nil else { return }
        let stream = core.events
        eventTask = Task { [weak self] in
            for await event in stream {
                guard !Task.isCancelled else { break }
                self?.apply(event)
            }
        }
    }

    public func stopListeningToCore() {
        eventTask?.cancel()
        eventTask = nil
        confirmationUnlockTask?.cancel()
        confirmationUnlockTask = nil
    }

    // MARK: - Derived UI State

    public var isTaskRunning: Bool {
        switch sessionState {
        case .executing, .humanControl, .awaitingConfirmation:
            return true
        case .idle, .listening:
            return false
        }
    }

    /// With a pointer of its own, nothing the owner does with theirs pauses it.
    public var pausesForTheOwner: Bool { capabilities?.ownKeyboard == false }
    public var canWorkInsideApps: Bool { capabilities?.insideApps == true }

    /// What an update has to wait for.
    public var use: AppUse {
        var use = AppUse()
        use.session = sessionState
        // The second stays there after the task, also while the bar is only its edge.
        use.isAsking = pendingConfirmation != nil || word?.isQuestion == true
        use.isCapturing = isCapturingAnything
        use.isBarOpen = isPanelVisible
        use.hasDraft = hasDraft
        use.isMenuOpen = isMenuOpen
        use.isSettingsOpen = isSettingsWindowThere
        use.isSetupOpen = isSetupOpen
        use.isConnecting = isConnecting
        // One that waits for the connection goes on after a restart as well as before.
        if case .downloading(_, _, waiting: false) = onDevice { use.isDownloading = true }
        return use
    }

    public var isCapturingAnything: Bool {
        capturingScreen || capturingMicrophone
    }

    public var isOnHold: Bool {
        sessionState == .humanControl || sessionState == .awaitingConfirmation
    }

    /// True while the agent is actively executing and the core refuses edits to guarded settings
    /// (safety, privacy, models, keys, custom instructions, max_turns, long_tasks).
    public var areProtectedSettingsLocked: Bool {
        sessionState == .executing
    }

    /// Whether there is anything to send. A space that got into the bar by accident cannot be seen, so nothing
    /// may look different for it.
    public var hasDraft: Bool {
        !draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// While the agent works the bar says only that, unless somebody types or has begun to.
    public var isOnlyWorking: Bool {
        bar.mode == .working && !hasDraft && !canPanelKeepFocus
    }

    public var canPanelKeepFocus: Bool {
        PanelFocusPolicy.canKeepKeyboardFocus(
            sessionState: sessionState,
            keepFocusSetting: config.control.keepFocus || isTyping
        )
    }

    public func canEscapeMinimise() -> Bool {
        !isTaskRunning
    }

    public func isConfirmationReady(at now: TimeInterval? = nil) -> Bool {
        guard let pending = pendingConfirmation else { return false }
        return ConfirmationInputGuard.isAllowed(presentedAt: pending.presentedAt, now: now ?? clock())
    }

    // MARK: - Event Reduction

    public func apply(_ event: Event) {
        switch event {
        case .state(let newState):
            let previous = sessionState
            // What is known of the one before stays until this one has done something.
            if newState == .executing, !isTaskRunning {
                isNewTask = true
                isListeningWanted = false
            }
            sessionState = newState
            // Also catches an activate that finishes after the bar was already closed.
            if newState == .listening && !isPanelVisible {
                _ = core.send(.deactivate)
            }
            if newState != .executing { endTyping() }
            if newState == .executing {
                // About something earlier. What is still wrong will be said again.
                problem = nil
                dismissDesktopText()
                dismissWord()
            } else if previous == .executing && newState == .humanControl {
                onAnnounce?(Strings.Bar.paused, false)
            } else if previous == .listening && newState == .humanControl {
                // The owner has done what it asked for.
                dismissWord()
            }
            if newState == .idle || newState == .listening {
                agentCursor = nil
                onTaskOver?()
            }

        case .message(let id, let speaker, let text, let done):
            if let index = messages.firstIndex(where: { $0.id == id }) {
                messages[index].text = text
                messages[index].done = done
            } else {
                messages.append(TranscriptItem(id: id, speaker: speaker, text: text, done: done))
                if messages.count > 20 {
                    messages.removeFirst(messages.count - 20)
                }
            }

        // Its pointer shows what it does.
        case .actionStarted(let id, let action, let summary):
            lastActionOutcome = nil
            switch action {
            case .click, .drag, .type, .keypress, .openApp:
                beginRecord()
                lastSteps = (lastSteps + [(id, Self.shortened(summary, to: 60), nil)]).suffix(12)
            // Nothing has become of the others.
            case .move, .scroll, .wait, .highlight, .arrow, .annotate, .clearOverlays: break
            }

        case .actionFinished(let id, let outcome):
            lastActionOutcome = outcome
            if let step = lastSteps.firstIndex(where: { $0.id == id }) { lastSteps[step].outcome = outcome }

        case .overlays(let items):
            overlays = items

        case .agentCursor(let at):
            agentCursor = at

        case .confirmationNeeded(let id, let message, let risk):
            let now = clock()
            pendingConfirmation = PendingConfirmation(id: id, message: message, risk: risk, presentedAt: now)
            confirmationInputUnlocked = false
            confirmationChoice = .dontAllow
            scheduleConfirmationUnlock(presentedAt: now)
            let shortcut = ShortcutSpec.parse(config.general.shortcut)?.accessibleName
            onAnnounce?(Strings.Confirmation.announcement(message, shortcut: shortcut), true)

        case .confirmationClosed(let id):
            if pendingConfirmation?.id == id {
                pendingConfirmation = nil
                confirmationInputUnlocked = false
                confirmationUnlockTask?.cancel()
                confirmationUnlockTask = nil
            }

        case .capturing(let screen, let microphone):
            capturingScreen = screen
            capturingMicrophone = microphone
            if microphone { isListeningWanted = false }

        case .microphoneLevel(let level):
            microphoneLevel = level

        case .hearing(let hearing):
            self.hearing = hearing

        case .question(let text):
            dismissWord()
            word = AgentWord(isQuestion: true, text: text)
            onAnnounce?(text, true)

        case .taskFinished(let summary, let note, let answer, let usage):
            // Words that were not meant for FreeSky end here too, and leave nothing.
            if !isNewTask || !summary.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                beginRecord()
                lastTaskSummary = summary
            }
            let isSomething = { (text: String) in !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
            if let answer, isSomething(answer) {
                lastAnswer = answer
                write(DesktopText(answer))
                onAnnounce?(DesktopText(answer).spoken, false)
            } else if let note, isSomething(note) {
                dismissWord()
                word = AgentWord(isQuestion: false, text: note)
                wordTask = after(DesktopText.readingTime(note, notice: 8)) { $0.word = nil }
                onAnnounce?(note, true)
            } else {
                // Whoever sees the screen sees it, and is not told.
                onAnnounce?(Strings.Bar.finished, false)
            }
            lastUsage = usage

        case .permission(let permission, let status):
            let previous = permissions[permission]
            permissions[permission] = status
            if (permission == .accessibility || permission == .inputControl)
                && status == .granted
                && previous != .granted {
                _ = ensureTakeoverRunningForSession()
            }

        case .capabilities(let caps):
            capabilities = caps

        case .connecting(let step):
            connectStep = step == .cancelled ? nil : step
            if case .browser(let address) = step, let page = URL(string: address) { onOpenPage?(page) }

        case .models(let provider, let models, let error):
            modelLists[provider] = error.map(ModelList.failed) ?? .known(models)

        case .configChanged(let newConfig):
            updater.follow(newConfig.updates)
            // The same name may stand for something else now.
            for provider in lastConfirmedConfig?.providers ?? [] where !newConfig.providers.contains(provider) {
                modelLists[provider.id] = nil
            }
            if !hasReceivedInitialConfig {
                hasReceivedInitialConfig = true
                lastConfirmedConfig = newConfig
                config = newConfig
                configRevision &+= 1
                tellListening()
                onInitialConfigReceived?(newConfig)
            } else {
                let previousConfirmed = lastConfirmedConfig
                lastConfirmedConfig = newConfig
                config = newConfig
                configRevision &+= 1
                if previousConfirmed?.general.shortcut != newConfig.general.shortcut
                    || previousConfirmed?.general.stopShortcut != newConfig.general.stopShortcut
                    || previousConfirmed?.general.muteShortcut != newConfig.general.muteShortcut {
                    onShortcutsChanged?(newConfig.general)
                }
                if previousConfirmed?.privacy.excludedApps != newConfig.privacy.excludedApps {
                    onExcludedAppsChanged?(newConfig.privacy.excludedApps)
                }
                let isOther = { (new: ModelRef?, old: ModelRef?) in
                    new != old && new?.model.isEmpty == false && new?.isOnDevice == false
                }
                if isOther(newConfig.transcriber, previousConfirmed?.transcriber)
                    || isOther(newConfig.live, previousConfirmed?.live) {
                    isListeningWanted = false
                }
                tellListening()
            }

        case .keyStatus(let provider, let present):
            keyPresence[provider] = present

        case .providerTested(let provider, let model, let error, let latencyMs):
            let key = Self.testKey(provider: provider, model: model)
            providerTests[key] = ProviderTestState(
                provider: provider,
                model: model,
                isTesting: false,
                error: error,
                latencyMs: error == nil ? latencyMs : nil
            )

        case .transcribed:
            break

        case .onDevice(let setup):
            if setup.isReady, !onDevice.isReady {
                // A test from before was about another download.
                providerTests[Self.testKey(provider: ModelRef.onDevice.provider, model: ModelRef.onDevice.model)] = nil
            }
            onDevice = setup
            tellListening()

        case .onDeviceNeeded:
            problem = nil
            isListeningWanted = true
            tellListening(isAsked: true)

        case .stayAwake(let on):
            onStayAwake?(on)

        case .inside(let app, let waiting):
            insideApp = app
            isWaitingToGoInside = app != nil && waiting
            if app == nil { insidePicture = nil }

        case .insidePicture(let picture):
            insidePicture = picture

        case .sessionForgotten:
            dismissDesktopText()
            dismissWord()
            lastAnswer = nil
            messages = []
            isNewTask = true
            beginRecord()

        case .memory(let entries, let refused):
            memory = entries
            memoryRefusal = refused
            memoryRevision += 1

        case .telemetryOverruled(let usage, let receivers, let token):
            (usageOverruled, receiversOverruled, isTokenOverruled) = (usage, receivers, token)

        case .telemetryTested(let signal, let endpoint, let error):
            // The owner may have tested another one since.
            if telemetryTests[signal] == .running(endpoint: endpoint) {
                telemetryTests[signal] = .done(endpoint: endpoint, error: error)
            }

        case .telemetryToken(let error):
            tokenRefusal = error
            if error == nil {
                // They were about another token.
                telemetryTests = [:]
                tokenRevision += 1
            }

        case .diagnostics(let report):
            diagnostics = report

        case .problem(let message, let hint):
            problem = ProblemBanner(message: message, hint: hint)
            onAnnounce?([message, hint].compactMap(\.self).joined(separator: " "), true)
        }
    }

    // MARK: - User Intents

    /// The agent opens files by their path.
    public func add(files: [URL]) {
        let paths = files.filter(\.isFileURL).map { "\"\($0.path)\"" }
        guard !paths.isEmpty else { return }
        let words = draftText.trimmingCharacters(in: .whitespacesAndNewlines)
        draftText = ((words.isEmpty ? [] : [words]) + paths).joined(separator: " ") + " "
    }


    /// For the shortcut, too. While a question waits, it first gives that the keyboard: there would be no
    /// other way to it for whoever has no pointer.
    public func togglePanel() {
        if isPanelVisible, pendingConfirmation != nil, !confirmationHasKeyboard,
           let onKeyboardWantedForConfirmation {
            onKeyboardWantedForConfirmation()
        } else if isPanelVisible {
            minimisePanel()
        } else {
            showPanel()
        }
    }

    public func showPanel() {
        isPanelVisible = true
        if sessionState == .idle {
            _ = activateSessionIfAllowed()
        }
        onRequestPanelVisibility?(true)
    }

    public func minimisePanel() {
        isPanelVisible = false
        // Whoever puts FreeSky away has read it.
        if word?.isQuestion == false { dismissWord() }
        isListeningWanted = false
        // Nobody expects something they have closed to go on listening. A task that runs may
        // finish, but it does so without the microphone, and the session ends with it.
        if isTaskRunning {
            _ = core.send(.setMicrophone(on: false))
        } else if sessionState != .idle {
            _ = core.send(.deactivate)
        }
        onRequestPanelVisibility?(false)
    }

    /// Nobody is there who could want to be heard, and nothing can be done on a locked screen.
    public func screenWasLocked() {
        if isTaskRunning { stopTask() }
        if isPanelVisible { minimisePanel() }
    }

    public func submitDraft() {
        let trimmed = draftText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        guard activateSessionIfAllowed() else { return }
        problem = nil
        draftText = ""
        endTyping()
        _ = core.send(.instruct(text: trimmed))
    }

    /// The text field was clicked. While the agent works, the bar has the keyboard only if the owner wants it to.
    public func startTyping() {
        guard sessionState == .executing, !isTyping else { return }
        isTyping = true
        onKeyboardWanted?()
    }

    public func endTyping() {
        if isTyping { isTyping = false }
    }

    public func submitInstruction(_ text: String) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        guard activateSessionIfAllowed() else { return }
        problem = nil
        _ = core.send(.instruct(text: trimmed))
    }

    /// Ensures takeover & double-Escape monitoring is active before opening or instructing a session.
    /// If input control is granted but the event tap still cannot start, surfaces the panel notice
    /// and refuses to open a session that could act without takeover protection.
    @discardableResult
    public func activateSessionIfAllowed() -> Bool {
        guard ensureTakeoverRunningForSession() else {
            return false
        }
        _ = core.send(.activate)
        return true
    }

    @discardableResult
    private func ensureTakeoverRunningForSession() -> Bool {
        guard let takeover else { return true }
        let inputGranted = permissions[.accessibility] == .granted
            || permissions[.inputControl] == .granted
            || isInputControlPermitted()
        let monitorState = takeover.ensureRunning(inputControlGranted: inputGranted)
        switch monitorState {
        case .running:
            if problem?.message == Strings.Takeover.unavailable {
                problem = nil
            }
            return true
        case .failed:
            problem = ProblemBanner(message: Strings.Takeover.unavailable, hint: nil)
            return false
        case .waitingForPermission, .idle:
            // Input control is not granted yet so the agent cannot act; allow opening the panel.
            return true
        }
    }

    public func stopTask() {
        // Keep draftText intact so a half-typed correction survives stopping.
        _ = core.send(.stop)
    }

    /// The new version, now. A task would end with it, so that is asked first.
    public func restartToUpdate() {
        guard updater.readyVersion != nil else { return }
        guard isTaskRunning else { return updater.restart() }
        onAskToRestart? { [weak self] in
            guard let self else { return }
            // It may have ended while the question was there.
            if isTaskRunning { stopTask() }
            updater.restart()
        }
    }

    /// As the user chooses it in the menu.
    public func quit() {
        updater.quitWasChosen()
        onQuit?()
    }

    public func pauseTask() {
        _ = core.send(.pause)
    }

    public func resumeTask() {
        _ = core.send(.resume)
    }

    /// A press of the shortcut may arrive when the bar has just gone, and a closed bar does not listen.
    public func toggleMicrophone() {
        guard isPanelVisible else { return }
        _ = core.send(.setMicrophone(on: !capturingMicrophone))
    }

    @discardableResult
    public func answerConfirmation(approve: Bool, now: TimeInterval? = nil) -> Bool {
        guard let pending = pendingConfirmation else { return false }
        let checkTime = now ?? clock()
        guard ConfirmationInputGuard.isAllowed(presentedAt: pending.presentedAt, now: checkTime) else {
            return false
        }
        _ = core.send(.answer(id: pending.id, approve: approve))
        return true
    }

    /// In a question that has the keyboard.
    public func press(_ key: ConfirmationKey) {
        switch key {
        case .other:
            guard isConfirmationReady() else { return }
            confirmationChoice = confirmationChoice == .dontAllow ? .allowOnce : .dontAllow
        case .choose: answerConfirmation(approve: confirmationChoice == .allowOnce)
        case .refuse: answerConfirmation(approve: false)
        }
    }

    public func dismissDesktopText() {
        desktopTextTask?.cancel()
        desktopText = nil
    }

    /// While it works, a screen full of text would be in its way.
    public var canShowLastAnswer: Bool { lastAnswer != nil && sessionState != .executing }

    public func showLastAnswer() {
        guard let lastAnswer, canShowLastAnswer else { return }
        if !isPanelVisible { showPanel() }
        write(DesktopText(lastAnswer))
    }

    public func copyLastAnswer() {
        guard let lastAnswer else { return }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(DesktopText(lastAnswer).toCopy, forType: .string)
    }

    /// How the last task ended and what was done in it, for whoever looks for it. Nobody is told on their own.
    public var lastTask: [String]? {
        let summary = lastTaskSummary.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
        guard !isTaskRunning, summary?.isEmpty == false || !lastSteps.isEmpty else { return nil }
        let end = switch summary {
        case nil: Strings.MenuBar.endedEarly
        case "": Strings.Bar.finished
        case let summary?: Self.shortened(summary, to: 90)
        }
        return [end] + lastSteps.map { step in
            switch step.outcome {
            case .done: step.text
            case .failed: Strings.MenuBar.failed(step.text)
            case .refused: Strings.MenuBar.refused(step.text)
            case .cancelled, nil: Strings.MenuBar.interrupted(step.text)
            }
        }
    }

    private func beginRecord() {
        guard isNewTask else { return }
        isNewTask = false
        (lastTaskSummary, lastSteps) = (nil, [])
    }

    private static func shortened(_ text: String, to longest: Int) -> String {
        text.count > longest ? text.prefix(longest).trimmingCharacters(in: .whitespaces) + "…" : text
    }

    /// Whoever has the pointer on it, or the keyboard in it, is still reading.
    public func readDesktopText(_ isInside: Bool) {
        desktopTextTask?.cancel()
        guard !isInside, let desktopText else { return }
        desktopTextTask = after(desktopText.lasts) { $0.desktopText = nil }
    }

    public func dismissWord() {
        wordTask?.cancel()
        word = nil
    }

    private func after(
        _ seconds: TimeInterval, _ then: @escaping @MainActor (AppViewModel) -> Void
    ) -> Task<Void, Never> {
        Task { [weak self, hurry] in
            try? await Task.sleep(for: .seconds(seconds / hurry))
            guard !Task.isCancelled, let self else { return }
            then(self)
        }
    }

    private func write(_ text: DesktopText) {
        desktopText = text
        readDesktopText(false)
    }

    /// Escape in the panel: what is written on the desktop goes first, then the panel.
    public func escape() {
        if visibleDesktopText != nil {
            dismissDesktopText()
        } else if word != nil {
            dismissWord()
        } else if isTyping {
            endTyping()
        } else if canEscapeMinimise() {
            minimisePanel()
        }
    }

    /// Drawings go once the owner has used what they point at.
    public func touched(at point: Point, scrolled: Bool) {
        guard !visibleOverlays.isEmpty, !isTaskRunning else { return }
        if !scrolled, word?.isQuestion == true, visibleOverlays.contains(where: { $0.shape.points(at: point) }) {
            onFollowed?(point)
        }
        _ = core.send(.touched(at: point, scrolled: scrolled))
    }

    public func dismissOverlay(id: UInt64) {
        overlays.removeAll { $0.id == id }
        _ = core.send(.dismissOverlay(id: id))
    }

    public func requestPermission(_ permission: Permission) {
        onPermissionWanted?(permission)
        _ = core.send(.requestPermission(permission: permission))
    }

    public func openPermissionSettings(_ permission: Permission) {
        onPermissionWanted?(permission)
        onOpenPermissionSettings?(permission)
    }

    public func updateConfig(_ mutate: (inout Config) -> Void) {
        var next = config
        mutate(&next)
        config = next
        _ = core.send(.setConfig(config: next))
    }

    /// False in the demo and outside an application bundle, where there is nothing to open at login.
    public var canOpenAtLogin: Bool { loginItem != nil }

    /// The owner can change it in System Settings too, so ask again whenever it is about to be seen.
    public func refreshLoginItem() {
        guard let loginItem else { return }
        let status = loginItem.status
        if status != loginItemStatus { loginItemFailed = false }
        loginItemStatus = status
    }

    public func setOpenAtLogin(_ enabled: Bool) {
        guard let loginItem else { return }
        // Trying to switch on what the owner switched off in System Settings throws too, so what
        // counts is not the error but what macOS says afterwards.
        try? loginItem.setEnabled(enabled)
        loginItemStatus = loginItem.status
        loginItemFailed = enabled ? loginItemStatus == .off : loginItemStatus != .off
        let opens = loginItemStatus == .on
        if config.general.launchAtLogin != opens {
            updateConfig { $0.general.launchAtLogin = opens }
        }
    }

    /// Where the settings tell how far a new version is.
    public func showUpdates() {
        selectedSettingsSection = .general
        onShowSettings?()
    }

    public func openLoginItemSettings() {
        loginItem?.openSystemSettings()
    }

    /// Whether something is under way that can be given up.
    public var isConnecting: Bool {
        switch connectStep {
        case .browser, .checking: true
        case .done, .failed, .cancelled, nil: false
        }
    }

    public func connect(_ to: Connection) {
        connectStep = .checking
        _ = core.send(.connect(to: to))
    }

    /// Whoever closes the window for connecting has seen how it ended, or gives it up.
    public func endConnecting() {
        if isConnecting { _ = core.send(.cancelConnect) }
        connectStep = nil
    }

    public func disconnect(_ provider: Provider) {
        _ = core.send(.disconnect(provider: provider.id))
    }

    /// Asks the providers of which it is not known yet what they offer.
    public func loadModels(again: Bool = false) {
        for provider in config.providers {
            switch modelLists[provider.id] {
            case .known, .loading: continue
            case .failed where !again: continue
            case .failed, nil: break
            }
            modelLists[provider.id] = .loading
            _ = core.send(.listModels(provider: provider.id))
        }
    }

    public func choose(_ model: ModelRef?, for purpose: Purpose) {
        // What was set by hand for this model stays.
        if let model, let old = chosenModel(for: purpose), (old.provider, old.model) == (model.provider, model.model) {
            return
        }
        updateConfig { config in
            switch purpose {
            case .tasks: config.agent = model ?? ModelRef()
            case .voice: config.live = model
            case .listening: config.transcriber = model
            }
        }
    }

    /// Chooses this Mac for listening, if it is not chosen, and begins or tries again.
    public func listenOnDevice() {
        _ = core.send(.listenOnDevice)
    }

    public func removeOnDevice() {
        _ = core.send(.removeOnDevice)
    }

    public func dismissListening() {
        isListeningWanted = false
    }

    /// For VoiceOver: each stage once, and nothing of the download in between. In the bar whatever is below
    /// it, in an open window what is new there. `isAsked`: the owner has just tried to speak.
    private func tellListening(isAsked: Bool = false) {
        let stage = ListeningStage(onDevice, config: config)
        // At the start everything is new, and nothing is news.
        let isNews = toldStage != nil && stage != toldStage
        toldStage = stage
        guard isNews || isAsked, let stage else { return }
        if let caption = bar.caption, caption.kind == .listening(stage) {
            onAnnounce?([caption.text, caption.detail].compactMap(\.self).joined(separator: " "), isAsked)
        } else if areSettingsOpen || isSetupOpen {
            switch stage {
            case .offered: break
            case .gettingReady: onAnnounce?(Strings.OnDevice.isGettingReady, false)
            case .ready: onAnnounce?(Strings.OnDevice.canListen, false)
            case .failed: onAnnounce?("\(Strings.OnDevice.failed) \(listeningRow?.line ?? "")", false)
            }
        }
    }

    public func testProvider(provider: String, model: String) {
        let trimmedProvider = provider.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedModel = model.trimmingCharacters(in: .whitespacesAndNewlines)
        let key = Self.testKey(provider: trimmedProvider, model: trimmedModel)
        providerTests[key] = ProviderTestState(provider: trimmedProvider, model: trimmedModel, isTesting: true)
        _ = core.send(.testProvider(provider: trimmedProvider, model: trimmedModel))
    }

    public func testResult(provider: String, model: String) -> ProviderTestState? {
        providerTests[Self.testKey(provider: provider, model: model)]
    }

    /// `id`: the entry that gets another text. Without one it is new.
    public func saveMemory(id: UInt64?, text: String, learned: Bool = false) {
        let text = MemoryEntry.trimmed(text)
        if !text.isEmpty { _ = core.send(.saveMemory(id: id, text: text, learned: learned)) }
    }

    public func removeMemory(id: UInt64) {
        _ = core.send(.removeMemory(id: id))
    }

    public func dismissMemoryRefusal() {
        memoryRefusal = nil
    }

    public func resetMemory() {
        _ = core.send(.resetMemory)
    }

    public func testTelemetry(_ signal: Signal, endpoint: String) {
        telemetryTests[signal] = .running(endpoint: endpoint)
        _ = core.send(.testTelemetry(signal: signal, endpoint: endpoint))
    }

    /// `nil` removes it.
    public func setTelemetryToken(_ token: String?) {
        guard !isTokenOverruled, !areProtectedSettingsLocked else { return }
        _ = core.send(.setTelemetryToken(token: token))
    }

    public func dismissTokenRefusal() {
        tokenRefusal = nil
    }

    /// Where a signal goes, whoever has decided it.
    public func receiver(of signal: Signal) -> String {
        receiversOverruled[signal] ?? config.telemetry.receivers[signal]
    }

    /// `address`: what is written there now. A test says nothing about any other.
    public func receiverState(of signal: Signal, address: String) -> ReceiverState {
        switch telemetryTests[signal] {
        case .running(address): .testing
        case .done(address, nil): .connected
        case .done(address, .some(let why)): .failed(why)
        default:
            if receiversOverruled[signal] != nil {
                .setByEnvironment(isOff: address.isEmpty)
            } else {
                address.isEmpty ? .off : .untested
            }
        }
    }

    /// As in the core, which measures the last hour for its receivers and for FreeSky's makers, too.
    public var isLastHourKept: Bool {
        config.telemetry.keep || (usageOverruled ?? config.telemetry.usage) == .full
            || Signal.allCases.contains { !receiver(of: $0).isEmpty }
    }

    /// How much FreeSky's makers may get. The core takes a lower level also while a task runs.
    public var usageLevelsToChoose: [UsageLevel] {
        guard areProtectedSettingsLocked else { return UsageLevel.allCases }
        return Array(UsageLevel.allCases.prefix { $0 != config.telemetry.usage }) + [config.telemetry.usage]
    }

    /// The core measures for the page only while somebody can see it, because that costs something as well.
    private func watchDiagnostics() {
        let watches = areSettingsOpen && selectedSettingsSection == .diagnostics
        guard watches != isWatchingDiagnostics else { return }
        isWatchingDiagnostics = watches
        _ = core.send(.watchDiagnostics(on: watches))
    }

    public func reportOwnWindows(_ rects: [Rect]) {
        _ = core.send(.setOwnWindows(rects: rects))
    }

    public func setCorner(_ corner: TopCorner) {
        panelCorner = corner
        onRequestCornerChange?(corner)
    }

    public func dismissProblem() {
        problem = nil
    }

    public static func testKey(provider: String, model: String) -> String {
        "\(provider)::\(model)"
    }

    // MARK: - Timers

    private func scheduleConfirmationUnlock(presentedAt: TimeInterval) {
        confirmationUnlockTask?.cancel()
        let remaining = ConfirmationInputGuard.remainingDelay(presentedAt: presentedAt, now: clock())
        if remaining <= 0 {
            confirmationInputUnlocked = true
            return
        }
        confirmationUnlockTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64((remaining * 1_000_000_000).rounded(.up)))
            guard !Task.isCancelled else { return }
            self?.confirmationInputUnlocked = true
        }
    }
}

extension OverlayShape {
    /// As near as the core counts it, see `touched` there.
    func points(at point: Point) -> Bool {
        switch self {
        case .highlight(let bounds, _):
            Rect(x: bounds.x - 12, y: bounds.y - 12, w: bounds.w + 24, h: bounds.h + 24).contains(point)
        case .arrow(_, let to, _): hypot(to.x - point.x, to.y - point.y) <= 36
        case .note: false
        }
    }
}
