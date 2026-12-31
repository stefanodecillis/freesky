import Foundation

/// Scripted in-memory core used until the Rust `freesky_*` C functions are linked.
/// Never touches the owner's Keychain, disk, microphone, or screen.
public final class DemoCore: FreeSkyCore, @unchecked Sendable {
    public let events: AsyncStream<Event>

    private let continuation: AsyncStream<Event>.Continuation
    private let lock = NSLock()
    private var isShutdown = false
    private var config: Config
    private var keys: [String: Bool]
    private var permissions: [Permission: PermissionStatus]
    private var sessionState: SessionState = .idle
    private var micOn = false
    private var screenCapturing = false
    private var nextId: UInt64 = 1
    private var activeOverlays: [OverlayItem] = []
    private var memory = [
        MemoryEntry(id: 1, text: "Uses the browser profile Work for everything about clients", learned: true),
        MemoryEntry(id: 2, text: "Name for forms: Ada Lovelace"),
    ]
    private var pendingConfirmation: (id: UInt64, instruction: String)?
    private var ownWindows: [Rect] = []
    private var runningTask: Task<Void, Never>?
    private var micLevelTask: Task<Void, Never>?
    private var onDevice = OnDeviceSetup.absent(bytes: DemoCore.download)
    private var downloadTask: Task<Void, Never>?
    private let stepDelayNs: UInt64

    public init(
        initialConfig: Config? = nil,
        initialPermissions: [Permission: PermissionStatus] = [
            .screenCapture: .notDetermined,
            .accessibility: .notDetermined,
            .inputControl: .notDetermined,
            .microphone: .notDetermined,
        ],
        stepDelayNanoseconds: UInt64 = 350_000_000
    ) {
        var streamContinuation: AsyncStream<Event>.Continuation!
        self.events = AsyncStream<Event> { continuation in
            streamContinuation = continuation
        }
        self.continuation = streamContinuation
        self.stepDelayNs = stepDelayNanoseconds
        self.permissions = initialPermissions

        let defaultConfig = initialConfig ?? Config(
            general: General(onboarded: false),
            agent: ModelRef(provider: "anthropic", model: "claude-sonnet-5-6"),
            providers: [
                Provider(id: "anthropic", style: .anthropic, baseUrl: "https://api.anthropic.com/v1"),
                Provider(id: "openai", style: .openai, baseUrl: "https://api.openai.com/v1"),
            ]
        )
        self.config = defaultConfig
        self.keys = Dictionary(uniqueKeysWithValues: defaultConfig.providers.map { ($0.id, false) })

        emitInitialSnapshot()
    }

    deinit {
        shutdown()
    }

    public static let download: UInt64 = 279_170_720

    private func emitInitialSnapshot() {
        emit(.capabilities(capabilities: .currentMacOS()))
        emit(.configChanged(config: config))
        emit(.memory(entries: memory))
        for permission in Permission.allCases {
            emit(.permission(permission: permission, status: permissions[permission] ?? .notDetermined))
        }
        for (provider, present) in keys.sorted(by: { $0.key < $1.key }) {
            emit(.keyStatus(provider: provider, present: present))
        }
        emit(.state(state: .idle))
        emit(.capturing(screen: false, microphone: false))
        emit(.onDevice(setup: onDevice))
        if config.transcriber?.isOnDevice == true { download() }
    }

    private func changeMemory(_ change: (inout [MemoryEntry]) -> Void) {
        let now = lock.withLock {
            change(&memory)
            return memory
        }
        emit(.memory(entries: now))
    }

    private func emit(_ event: Event) {
        continuation.yield(event)
    }

    private func allocateIdLocked() -> UInt64 {
        let id = nextId
        nextId += 1
        return id
    }

    @discardableResult
    public func send(_ command: Command) -> Bool {
        let closed = lock.withLock { isShutdown }
        guard !closed else { return false }

        switch command {
        case .activate:
            handleActivate()
        case .deactivate:
            handleDeactivate()
        case .instruct(let text):
            handleInstruct(text)
        case .stop:
            handleStop()
        case .pause:
            handlePause()
        case .resume:
            handleResume()
        case .answer(let id, let approve):
            handleAnswer(id: id, approve: approve)
        case .setMicrophone(let on):
            handleSetMicrophone(on)
        case .setConfig(let newConfig):
            let listenedHere = lock.withLock { () -> Bool in
                let before = config.transcriber?.isOnDevice == true
                config = newConfig
                for provider in newConfig.providers where keys[provider.id] == nil {
                    keys[provider.id] = false
                }
                return before
            }
            emit(.configChanged(config: newConfig))
            switch (listenedHere, newConfig.transcriber?.isOnDevice == true) {
            case (false, true): download()
            case (true, false): endDownload(removing: false)
            default: break
            }
        case .setKey(let provider, let key):
            let present = !(key?.isEmpty ?? true)
            lock.withLock {
                keys[provider] = present
            }
            emit(.keyStatus(provider: provider, present: present))
        case .testProvider(let provider, let model):
            handleTestProvider(provider: provider, model: model)
        case .setOwnWindows(let rects):
            lock.withLock { ownWindows = rects }
        case .dismissOverlay(let id):
            let remaining = lock.withLock { () -> [OverlayItem] in
                activeOverlays.removeAll { $0.id == id }
                return activeOverlays
            }
            emit(.overlays(items: remaining))
        case .listenOnDevice:
            chooseTranscriber(.onDevice)
            download()
        case .removeOnDevice:
            if lock.withLock({ config.transcriber?.isOnDevice == true }) { chooseTranscriber(nil) }
            endDownload(removing: true)
        case .touched, .cancelConnect:
            break
        case .connect(let to):
            handleConnect(to)
        case .disconnect(let provider):
            let left = lock.withLock { () -> Config in
                config.providers.removeAll { $0.id == provider }
                return config
            }
            emit(.configChanged(config: left))
        case .listModels(let provider):
            emit(.models(provider: provider, models: Self.models, error: nil))
        case .requestPermission(let permission):
            lock.withLock { permissions[permission] = .granted }
            emit(.permission(permission: permission, status: .granted))
        case .saveMemory(let id, let text, let learned):
            changeMemory { entries in
                if let place = entries.firstIndex(where: { $0.id == id }) {
                    entries[place] = MemoryEntry(id: entries[place].id, text: text, learned: learned)
                } else {
                    entries.append(MemoryEntry(id: (entries.map(\.id).max() ?? 0) + 1, text: text, learned: learned))
                }
            }
        case .removeMemory(let id):
            changeMemory { $0.removeAll { $0.id == id } }
        case .resetMemory:
            changeMemory { $0 = [] }
        case .testTelemetry(let signal, let endpoint):
            let example = "http://localhost:4318/v1/\(signal.rawValue)"
            let error = endpoint.hasPrefix("http") ? nil : "This is not an address. It looks like \(example)."
            emit(.telemetryTested(signal: signal, endpoint: endpoint, error: error))
        case .setTelemetryToken(let token):
            emit(.configChanged(config: lock.withLock {
                config.telemetry.hasToken = token != nil
                return config
            }))
            emit(.telemetryToken(error: nil))
        case .watchDiagnostics(let on):
            let demo = ProcessUse(who: .freesky, now: 0.003, memory: 280_000_000)
            if on { emit(.diagnostics(report: Diagnostics(processes: [demo]))) }
        }
        return true
    }

    private func chooseTranscriber(_ transcriber: ModelRef?) {
        let new = lock.withLock { () -> Config in
            config.transcriber = transcriber
            return config
        }
        emit(.configChanged(config: new))
    }

    /// A few seconds of it. Does nothing while that is under way or done, as in the real core.
    private func download() {
        lock.withLock {
            guard downloadTask == nil, !onDevice.isReady else { return }
            downloadTask = Task { [weak self, stepDelayNs] in
                for step in 0..<12 {
                    let done = Self.download / 12 * UInt64(step)
                    let setup = OnDeviceSetup.downloading(done: done, bytes: Self.download, waiting: false)
                    guard self?.setUp(setup) == true else { return }
                    if stepDelayNs > 0 { try? await Task.sleep(nanoseconds: stepDelayNs) }
                }
                _ = self?.setUp(.ready(bytes: Self.download))
            }
        }
    }

    /// Whether the download was not given up meanwhile.
    private func setUp(_ setup: OnDeviceSetup) -> Bool {
        lock.withLock {
            guard !Task.isCancelled, !isShutdown else { return false }
            onDevice = setup
            if setup.isReady { downloadTask = nil }
            // Inside of the lock, or it could come after what has ended it.
            emit(.onDevice(setup: setup))
            return true
        }
    }

    /// What is complete stays, unless it is to be removed.
    private func endDownload(removing: Bool) {
        lock.withLock {
            downloadTask?.cancel()
            downloadTask = nil
            guard removing || !onDevice.isReady else { return }
            onDevice = .absent(bytes: Self.download)
            emit(.onDevice(setup: onDevice))
        }
    }

    /// Everything can be connected in the demo, and offers the same.
    private func handleConnect(_ to: Connection) {
        let provider = switch to {
        case .service(let service, _):
            Provider(
                id: service, style: .openaiChat, baseUrl: "https://\(service).example/v1",
                account: service == "chatgpt" ? .chatgpt : nil
            )
        case .server(let address, let key):
            Provider(id: "my-server", style: .auto, baseUrl: "https://\(address)/v1", keyless: key == nil)
        }
        emit(.connecting(step: .checking))
        let new = lock.withLock { () -> Config in
            config.providers.removeAll { $0.id == provider.id }
            config.providers.append(provider)
            if config.agent.model.isEmpty { config.agent = ModelRef(provider: provider.id, model: Self.models[0].id) }
            keys[provider.id] = true
            return config
        }
        emit(.configChanged(config: new))
        emit(.keyStatus(provider: provider.id, present: true))
        emit(.models(provider: provider.id, models: Self.models, error: nil))
        emit(.connecting(step: .done(provider: provider.id)))
    }

    public static let models = [
        ModelInfo(id: "claude-sonnet-5-6", name: "Claude Sonnet 5.6", family: "Claude", purposes: [.tasks], recommended: [.tasks]),
        ModelInfo(id: "gpt-6.1-terra", name: "GPT-6.1 Terra", family: "GPT", purposes: [.tasks], recommended: [.tasks]),
        ModelInfo(
            id: "gemini-3-flash", name: "Gemini 3 Flash", family: "Gemini", purposes: [.tasks, .listening],
            recommended: [.listening]
        ),
        ModelInfo(id: "claude-opus-5-6", name: "Claude Opus 5.6", family: "Claude", purposes: [.tasks]),
        ModelInfo(id: "gpt-realtime-2.1", name: "GPT Realtime 2.1", family: "GPT", purposes: [.voice], recommended: [.voice]),
    ]

    public func emergencyStop() {
        handleStop()
    }

    public func pushFrame(_ frame: CapturedFrame) {}
    public func pushAudio(_ samples: [Int16]) {}

    public func reportHumanActivity(_ activity: HumanActivity) {
        switch activity {
        case .emergencyStop:
            handleStop()
        case .pointer, .keyboard:
            // As with a pointer of its own: the owner may do what they like.
            break
        }
    }

    public func shutdown() {
        let shouldFinish = lock.withLock { () -> Bool in
            if isShutdown { return false }
            isShutdown = true
            runningTask?.cancel()
            micLevelTask?.cancel()
            downloadTask?.cancel()
            runningTask = nil
            micLevelTask = nil
            downloadTask = nil
            return true
        }
        if shouldFinish {
            continuation.finish()
        }
    }

    private func handleActivate() {
        let listen = lock.withLock { () -> Bool in
            screenCapturing = true
            if config.voice.listenOnOpen {
                micOn = true
            }
            sessionState = .listening
            if !somebodyListensLocked { micOn = false }
            return micOn
        }
        if !listen, lock.withLock({ config.voice.listenOnOpen }) { emit(.onDeviceNeeded) }
        emit(.capturing(screen: true, microphone: listen))
        emit(.state(state: .listening))
        if listen {
            startDemoMicLevels()
        }
    }

    private func handleDeactivate() {
        lock.withLock {
            runningTask?.cancel()
            micLevelTask?.cancel()
            runningTask = nil
            micLevelTask = nil
            screenCapturing = false
            micOn = false
            pendingConfirmation = nil
            activeOverlays = []
            sessionState = .idle
        }
        emit(.overlays(items: []))
        emit(.capturing(screen: false, microphone: false))
        emit(.microphoneLevel(level: 0))
        emit(.hearing(hearing: .nothing))
        emit(.state(state: .idle))
    }

    private func handleStop() {
        let (closedConfirmation, nextState) = lock.withLock { () -> (UInt64?, SessionState) in
            runningTask?.cancel()
            runningTask = nil
            let pendingId = pendingConfirmation?.id
            pendingConfirmation = nil
            activeOverlays = []
            sessionState = screenCapturing ? .listening : .idle
            return (pendingId, sessionState)
        }
        if let closedConfirmation {
            emit(.confirmationClosed(id: closedConfirmation))
        }
        emit(.overlays(items: []))
        emit(.state(state: nextState))
    }

    private func handlePause() {
        let shouldEmit = lock.withLock { () -> Bool in
            guard sessionState == .executing else { return false }
            runningTask?.cancel()
            runningTask = nil
            sessionState = .humanControl
            return true
        }
        if shouldEmit {
            emit(.state(state: .humanControl))
        }
    }

    private func handleResume() {
        let shouldEmit = lock.withLock { () -> Bool in
            guard sessionState == .humanControl else { return false }
            sessionState = .listening
            return true
        }
        if shouldEmit {
            emit(.state(state: .listening))
        }
    }

    private var somebodyListensLocked: Bool {
        config.live != nil || config.transcriber.map { !$0.isOnDevice || onDevice.isReady } ?? false
    }

    private func handleSetMicrophone(_ on: Bool) {
        if on, !lock.withLock({ somebodyListensLocked }) { return emit(.onDeviceNeeded) }
        let screen = lock.withLock { () -> Bool in
            micOn = on
            if !on {
                micLevelTask?.cancel()
                micLevelTask = nil
            }
            return screenCapturing
        }
        emit(.capturing(screen: screen, microphone: on))
        if on {
            startDemoMicLevels()
        } else {
            emit(.microphoneLevel(level: 0))
            emit(.hearing(hearing: .nothing))
        }
    }

    private func startDemoMicLevels() {
        let task = Task { [weak self] in
            // Somebody says something, is understood, and is silent for a while.
            let moments: [(Hearing, Int)] = [(.speech, 24), (.understanding, 10), (.nothing, 14)]
            while !Task.isCancelled {
                for (hearing, ticks) in moments {
                    guard !Task.isCancelled else { return }
                    self?.emit(.hearing(hearing: hearing))
                    for tick in 0..<ticks where !Task.isCancelled {
                        let voice = Float(0.18 + 0.2 * abs(sin(Double(tick) * 0.9)))
                        self?.emit(.microphoneLevel(level: hearing == .speech ? voice : 0.05))
                        try? await Task.sleep(nanoseconds: 140_000_000)
                    }
                }
            }
        }
        lock.withLock {
            micLevelTask?.cancel()
            micLevelTask = task
        }
    }

    private func handleTestProvider(provider: String, model: String) {
        let (providerConfig, hasKey) = lock.withLock {
            (config.providers.first { $0.id == provider }, keys[provider] ?? false)
        }
        let delay = min(stepDelayNs, 180_000_000)
        Task { [weak self] in
            if delay > 0 {
                try? await Task.sleep(nanoseconds: delay)
            }
            guard let self else { return }
            if providerConfig == nil {
                self.emit(.providerTested(
                    provider: provider,
                    model: model,
                    error: "Provider \"\(provider)\" is not configured.",
                    latencyMs: 0
                ))
            } else if model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                self.emit(.providerTested(
                    provider: provider,
                    model: model,
                    error: "Enter a model name before testing.",
                    latencyMs: 0
                ))
            } else if !(providerConfig?.keyless ?? false) && !hasKey {
                self.emit(.providerTested(
                    provider: provider,
                    model: model,
                    error: "Add an API key for \(provider) first.",
                    latencyMs: 0
                ))
            } else {
                self.emit(.providerTested(
                    provider: provider,
                    model: model,
                    error: nil,
                    latencyMs: 142
                ))
            }
        }
    }

    private func handleInstruct(_ text: String) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }

        let (userMsgId, actionId, agentMsgId, overlayIds, confirmId, risk) = lock.withLock {
            () -> (UInt64, UInt64, UInt64, (UInt64, UInt64), UInt64?, Risk?) in
            runningTask?.cancel()
            screenCapturing = true
            sessionState = .executing
            let uId = allocateIdLocked()
            let aId = allocateIdLocked()
            let mId = allocateIdLocked()
            let o1 = allocateIdLocked()
            let o2 = allocateIdLocked()
            let detectedRisk = Self.demoRisk(for: trimmed)
            let cId = detectedRisk == nil ? nil : allocateIdLocked()
            if let cId {
                pendingConfirmation = (cId, trimmed)
            } else {
                pendingConfirmation = nil
            }
            return (uId, aId, mId, (o1, o2), cId, detectedRisk)
        }

        emit(.capturing(screen: true, microphone: lock.withLock { micOn }))
        emit(.message(id: userMsgId, speaker: .user, text: trimmed, done: true))
        emit(.state(state: .executing))

        let delay = stepDelayNs
        let task = Task { [weak self] in
            guard let self else { return }
            let action = Action.openApp(name: "Finder")
            self.emit(.actionStarted(id: actionId, action: action, summary: "opening Finder"))
            self.emit(.agentCursor(at: Point(x: 420, y: 260)))

            let items = [
                OverlayItem(
                    id: overlayIds.0,
                    shape: .highlight(bounds: Rect(x: 340, y: 210, w: 180, h: 44), label: "Target")
                ),
                OverlayItem(
                    id: overlayIds.1,
                    shape: .note(at: Point(x: 540, y: 210), text: "Demo mode: core library not linked yet.")
                ),
            ]
            self.lock.withLock { self.activeOverlays = items }
            self.emit(.overlays(items: items))

            if delay > 0 {
                try? await Task.sleep(nanoseconds: delay)
            }
            guard !Task.isCancelled else { return }

            if let confirmId, let risk {
                self.lock.withLock { self.sessionState = .awaitingConfirmation }
                self.emit(.state(state: .awaitingConfirmation))
                self.emit(.confirmationNeeded(
                    id: confirmId,
                    message: "Continue with \"\(trimmed)\" in demo mode.",
                    risk: risk
                ))
                return
            }

            self.emit(.actionFinished(id: actionId, outcome: .done))
            self.emit(.message(
                id: agentMsgId,
                speaker: .agent,
                text: "Demo step completed. Connect the Rust core library to run real desktop tasks.",
                done: true
            ))
            self.emit(.taskFinished(
                summary: "Completed demo task",
                usage: Usage(inputTokens: 1240, cachedInputTokens: 640, outputTokens: 86)
            ))
            self.lock.withLock { self.sessionState = .listening }
            self.emit(.state(state: .listening))
        }

        lock.withLock {
            runningTask = task
        }
    }

    private func handleAnswer(id: UInt64, approve: Bool) {
        let replyMsgId: UInt64? = lock.withLock {
            guard let pending = pendingConfirmation, pending.id == id else { return nil }
            pendingConfirmation = nil
            sessionState = .listening
            return allocateIdLocked()
        }
        guard let replyMsgId else { return }

        emit(.confirmationClosed(id: id))
        let text = approve
            ? "Allowed once in demo mode."
            : "Stopped because you did not allow the action."
        emit(.message(id: replyMsgId, speaker: .agent, text: text, done: true))
        emit(.state(state: .listening))
    }

    private static func demoRisk(for text: String) -> Risk? {
        let lower = text.lowercased()
        if lower.contains("delete") || lower.contains("remove") {
            return .delete
        }
        if lower.contains("send") || lower.contains("email") || lower.contains("message") {
            return .communicate
        }
        if lower.contains("buy") || lower.contains("purchase") || lower.contains("pay") {
            return .purchase
        }
        if lower.contains("password") || lower.contains("credential") {
            return .credential
        }
        return nil
    }
}
