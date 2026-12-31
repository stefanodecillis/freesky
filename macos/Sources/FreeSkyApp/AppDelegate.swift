import AppKit
import ApplicationServices
import CoreGraphics
import FreeSkyKit
import Observation

/// Routes global shortcut presses so `emergencyStop` closes the input gate directly on the
/// calling thread without waiting for the MainActor queue.
public enum HotKeyActionRouter {
    public static func handle(
        slot: HotKeySlot,
        core: any FreeSkyCore,
        onTogglePanel: @escaping @MainActor () -> Void,
        onToggleMicrophone: @escaping @MainActor () -> Void,
        onStopUI: @escaping @MainActor () -> Void
    ) {
        switch slot {
        case .togglePanel:
            Task { @MainActor in
                onTogglePanel()
            }
        case .toggleMicrophone:
            Task { @MainActor in
                onToggleMicrophone()
            }
        case .emergencyStop:
            core.emergencyStop()
            Task { @MainActor in
                onStopUI()
            }
        }
    }
}

@MainActor
public final class AppDelegate: NSObject, NSApplicationDelegate {
    var core: (any FreeSkyCore)?
    var viewModel: AppViewModel?
    private var tracker: OwnWindowTracker?
    private var panelController: FloatingPanelController?
    private var confirmationController: ConfirmationWindowController?
    private var desktopTextController: DesktopTextController?
    private var overlayController: OverlayWindowController?
    private var statusBarController: StatusBarController?
    private var settingsController: SettingsWindowController?
    private var firstRunController: FirstRunWindowController?
    private var permissionGuide: PermissionGuideController?
    private var insideObserver: InsideObserver?

    private let layoutProvider = SystemKeyboardLayoutProvider()
    private var captureManager: ScreenCaptureManager?
    private var captureObserver: SystemCaptureEnvironmentObserver?
    private var takeoverCoordinator: TakeoverCoordinator?
    private var hotKeyController: HotKeyController?
    private var permissionCoordinator: PermissionCoordinator?
    private var keyWindowObservers: [NSObjectProtocol] = []
    private var screenLock: ScreenLock?
    private let wakefulness = Wakefulness()
    private var isShuttingDown = false
    private var updateTimer: Timer?
    var isEndedBySystemSettings: () -> Bool = {
        SystemSettings.isEnding(by: NSAppleEventManager.shared().currentAppleEvent)
    }
    var reopen: () throws -> Void = {
        guard Bundle.main.bundleURL.pathExtension == "app" else { return }
        try Reopening.begin(Bundle.main.bundleURL)
    }
    /// After `applicationShouldTerminate` has put it off.
    var endNow: () -> Void = { NSApp.reply(toApplicationShouldTerminate: true) }

    public func applicationWillFinishLaunching(_ notification: Notification) {
        NSApp.mainMenu = MainMenu.make()
    }

    public func applicationDidFinishLaunching(_ notification: Notification) {
        // LSUIElement in Info.plist keeps FreeSky out of the Dock; enforce accessory policy when launched unbundled.
        NSApp.setActivationPolicy(.accessory)

        let updateMemory = UpdateMemory()
        let isPublic = Self.updatesItself
        if isPublic, MoveOffer.real.make(updateMemory) {
            NSApp.terminate(nil)
            return
        }
        let isRestartedByUpdate = updateMemory.takeRestart()

        layoutProvider.startObserving()

        let permissions = PermissionCoordinator(backend: SystemPermissionBackend())
        self.permissionCoordinator = permissions

        let overlayWindowRegistry = IgnoredWindowRegistry()
        let targets = AgentTargetStore()
        let frontmost = FrontmostTracker()
        // Where the agent works: on the whole screen, as always, or inside one application, if macOS
        // offers what that needs. On the whole screen everything below does what it did without it.
        let place = AgentPlace()
        let launcher = SystemAppLauncher(targets: targets)
        let insideSystem = SystemInside(launcher: launcher, frontmost: frontmost)

        let wholeScreen = SystemScreenCaptureBackend()
        let capture = ScreenCaptureManager(backend: insideSystem.map { system in
            PlaceCaptureBackend(whole: wholeScreen, window: SystemWindowCapture(), place: place) { system.bounds(of: $0) }
        } ?? wholeScreen)
        self.captureManager = capture
        let envObserver = SystemCaptureEnvironmentObserver(manager: capture)
        envObserver.start()
        self.captureObserver = envObserver

        // The agent has a pointer and a keyboard of its own where macOS offers what that needs.
        // Else it shares the owner's, and then everything the owner does counts as taking over.
        let inputSystem = MacAgentInputSystem(frontmost: frontmost, ignoredWindows: overlayWindowRegistry)
        let ownInput = inputSystem.map { AgentInputBackend(system: $0, targets: targets) }
        let excluded = ExcludedApps()
        let inside = insideSystem.map { system in
            InsideController(
                system: system, place: place, targets: targets,
                letGo: { inputSystem?.letGo(of: $0) },
                // Its picture follows the window.
                onChange: { Task { await capture.handleDisplaysChanged() } },
                isExcluded: { excluded.contains($0) }
            )
        }
        insideObserver = inside.map(InsideObserver.init)
        insideObserver?.start()
        let hotKeys = HotKeyController(backend: CarbonHotKeyBackend(), layout: layoutProvider)
        self.hotKeyController = hotKeys
        let surroundings = SystemTakeoverSurroundings(
            targets: targets, frontmost: frontmost, ignoredWindows: overlayWindowRegistry, hotKeys: hotKeys
        )
        observeKeyWindow { surroundings.ownWindowHasKeyboard = $0 }

        final class WeakOverlayBox: @unchecked Sendable {
            @MainActor weak var overlay: OverlayWindowController?
        }
        let overlayBox = WeakOverlayBox()
        let wholeHands: any InputPostingBackend = ownInput ?? SystemInputBackend()
        let input = InputController(
            backend: insideSystem.map { system in
                PlaceInputBackend(whole: wholeHands, inside: InsideInputBackend(system: system, place: place), place: place)
            } ?? wholeHands,
            layout: layoutProvider,
            onPress: { point in
                // What it presses inside an application may lie under a window of the user's.
                guard !place.isInside else { return }
                Task { @MainActor in overlayBox.overlay?.showPress(at: point) }
            }
        )
        let controls = SystemAccessibilityBackend(
            ignoredWindowRegistry: overlayWindowRegistry,
            targets: targets,
            frontmost: frontmost
        )
        #if FREESKY_TEST_UPDATES
        let secrets = InMemorySecretStore()
        #else
        let secrets = KeychainSecretStore()
        #endif
        let dispatcher = HostDispatcher(
            capture: capture,
            input: input,
            accessibility: insideSystem.map { system in
                PlaceAccessibilityBackend(whole: controls, place: place, system: system) { await controls.element(at: $0, in: $1) }
            } ?? controls,
            audio: SystemAudioBackend(),
            permissions: permissions,
            secrets: secrets,
            appLauncher: launcher,
            inside: inside,
            place: place
        )

        let activeCore = makeCore(dispatcher: dispatcher)
        self.core = activeCore

        dispatcher.setStreamSinks(
            onFrame: { frame in activeCore.pushFrame(frame) },
            onAudio: { samples in activeCore.pushAudio(samples) }
        )

        let checkInputGranted: @Sendable () -> Bool = {
            AXIsProcessTrusted() || CGPreflightPostEventAccess()
        }

        final class WeakViewModelBox: @unchecked Sendable {
            private let lock = NSLock()
            private weak var _vm: AppViewModel?
            var vm: AppViewModel? {
                get { lock.withLock { _vm } }
                set { lock.withLock { _vm = newValue } }
            }
        }
        let vmBox = WeakViewModelBox()
        /// Asked for every press and scroll of the owner, on the thread that hears of them.
        final class Flag: @unchecked Sendable {
            private let lock = NSLock()
            private var _isOn = false
            var isOn: Bool {
                get { lock.withLock { _isOn } }
                set { lock.withLock { _isOn = newValue } }
            }
        }
        let drawings = Flag()
        let coordinator = TakeoverCoordinator(
            monitor: SystemTakeoverMonitor(surroundings: ownInput == nil ? nil : surroundings) { point, scrolled in
                guard drawings.isOn else { return }
                Task { @MainActor in vmBox.vm?.touched(at: point, scrolled: scrolled) }
            },
            onActivity: { activity in
                activeCore.reportHumanActivity(activity)
            },
            onEmergencyStop: {
                activeCore.emergencyStop()
            }
        )
        self.takeoverCoordinator = coordinator

        let vm = AppViewModel(
            core: activeCore,
            takeover: coordinator,
            loginItem: CommandLine.arguments.contains("--demo") ? nil : SystemLoginItem(),
            updater: isPublic ? makeUpdater(updateMemory) : nil,
            isInputControlPermitted: checkInputGranted
        )
        vmBox.vm = vm
        self.viewModel = vm

        let windowTracker = OwnWindowTracker { [weak vm] rects in
            vm?.reportOwnWindows(rects)
        }
        self.tracker = windowTracker

        let panel = FloatingPanelController(
            viewModel: vm, tracker: windowTracker, ignoredWindowRegistry: overlayWindowRegistry
        )
        let confirmation = ConfirmationWindowController(
            viewModel: vm, tracker: windowTracker, below: { [weak panel] in panel?.pillBottom }
        )
        let overlay = OverlayWindowController(viewModel: vm, ignoredWindowRegistry: overlayWindowRegistry)
        let statusBar = StatusBarController(viewModel: vm)
        let settings = SettingsWindowController(viewModel: vm, tracker: windowTracker)
        let firstRun = FirstRunWindowController(viewModel: vm, tracker: windowTracker)

        self.panelController = panel
        self.confirmationController = confirmation
        self.desktopTextController = DesktopTextController(
            viewModel: vm, tracker: windowTracker, screen: { [weak panel] in panel?.screen }
        )
        self.overlayController = overlay
        overlayBox.overlay = overlay
        self.statusBarController = statusBar
        self.settingsController = settings
        self.firstRunController = firstRun

        let guide = PermissionGuideController(viewModel: vm, tracker: windowTracker, app: Bundle.main.bundleURL)
        guide.onBack = { [weak vm, weak settings, weak firstRun] in
            if vm?.isSetupOpen == true { firstRun?.show() } else { settings?.show() }
        }
        self.permissionGuide = guide

        hotKeys.setHandler { [weak vm] slot in
            HotKeyActionRouter.handle(
                slot: slot,
                core: activeCore,
                onTogglePanel: { vm?.togglePanel() },
                onToggleMicrophone: { vm?.toggleMicrophone() },
                onStopUI: { vm?.stopTask() }
            )
        }

        vm.onShowSettings = { [weak settings] in settings?.show() }
        vm.onShowFirstRun = { [weak firstRun] in firstRun?.show() }
        vm.onRequestPanelVisibility = { [weak panel, weak hotKeys, weak vm] visible in
            panel?.setVisible(visible)
            guard let vm, let problem = hotKeys?.barChanged(isOpen: visible, vm.config.general) else { return }
            vm.hotKeyWarning = problem
        }
        vm.onKeyboardWanted = { [weak panel] in panel?.takeKeyboard() }
        vm.onKeyboardWantedForConfirmation = { [weak confirmation] in confirmation?.takeKeyboard() }
        vm.onAnnounce = Announcement.say
        vm.onReadAnswer = { [weak self] in self?.desktopTextController?.takeKeyboard() }
        vm.onRequestCornerChange = { [weak panel] corner in panel?.snapToCorner(corner, animated: true) }
        vm.onShortcutsChanged = { [weak self] general in self?.registerGlobalShortcuts(general) }
        vm.onOpenPage = { NSWorkspace.shared.open($0) }
        vm.onRecordShortcut = { [weak self, weak vm] isRecording in
            if isRecording {
                self?.hotKeyController?.unregisterAll()
            } else if let vm {
                self?.registerGlobalShortcuts(vm.config.general)
            }
        }
        vm.onExcludedAppsChanged = { [weak capture] apps in
            excluded.set(apps)
            Task { await capture?.updateExcludedApps(apps) }
        }
        vm.onOpenPermissionSettings = { [weak permissions] permission in
            Task { await permissions?.openSystemSettings(for: permission) }
        }
        vm.onPermissionWanted = { [weak guide] in guide?.begin($0) }
        vm.onPollPermissions = { [weak permissions, weak vm] in
            guard let permissions, let vm else { return }
            let statuses = await permissions.refreshAll()
            for (permission, status) in statuses {
                vm.apply(.permission(permission: permission, status: status))
            }
        }
        vm.onDrawings = { drawings.isOn = $0 }
        // What the owner does next in that application shows that they are not done there yet.
        vm.onFollowed = { point in
            let owner = MacAgentInputSystem.owner(at: point, ignoring: overlayWindowRegistry.snapshot())
            if let owner { targets.set(AgentTarget(pid: owner.pid, windowID: owner.windowID)) }
        }
        vm.onAgentCursor = { [weak overlay] point in overlay?.moveCursor(to: point) }
        vm.onTaskOver = {
            if let ownInput {
                ownInput.finish()
            } else {
                targets.clear()
            }
        }
        vm.onStayAwake = { [wakefulness] on in wakefulness.keep(on) }
        screenLock = ScreenLock { [weak vm] in vm?.screenWasLocked() }
        vm.onAskToRestart = { [weak windowTracker] restart in
            guard let windowTracker else { return }
            Question.ask(Question.make(
                Strings.Updates.restartDuringTask, yes: Strings.Updates.restartAnyway, no: Strings.Updates.later
            ), tracker: windowTracker, onYes: restart)
        }
        vm.onMove = { if MoveOffer.real.makeOnRequest(updateMemory) { NSApp.terminate(nil) } }
        vm.onQuit = {
            NSApp.terminate(nil)
        }

        // Wait for the core's first `config_changed` before registering shortcuts or deciding
        // between First Run and the floating panel so saved user settings take effect once.
        vm.onInitialConfigReceived = { [weak self, weak firstRun, weak vm, weak capture] initialConfig in
            self?.registerGlobalShortcuts(initialConfig.general)
            excluded.set(initialConfig.privacy.excludedApps)
            Task { await capture?.updateExcludedApps(initialConfig.privacy.excludedApps) }
            // Nobody has asked for it to start, so nobody wants to see it or to be heard.
            if isRestartedByUpdate { return }
            if !initialConfig.general.onboarded {
                firstRun?.show()
            } else if !ScreenLock.isLocked {
                vm?.showPanel()
            }
        }

        // Start takeover monitoring at launch; if Accessibility is not granted yet, it is tried
        // when Accessibility becomes granted and before every activate.
        _ = coordinator.ensureRunning(inputControlGranted: checkInputGranted())

        vm.startListeningToCore()
        observeViewModel()
        observeUse()
        updateTimer = Timer.scheduledTimer(withTimeInterval: 60 / UpdateRules.hurry, repeats: true) { [weak vm] _ in
            MainActor.assumeIsolated { vm?.updater.tick() }
        }
        updateTimer?.tolerance = 15 / UpdateRules.hurry
    }

    /// Never in the demo or in a build that somebody has made for themselves.
    private static var updatesItself: Bool {
        #if FREESKY_TEST_UPDATES
        true
        #elseif FREESKY_TESTING
        false
        #else
        !CommandLine.arguments.contains("--demo") && BuildSignature.isForThePublic
        #endif
    }

    private func makeUpdater(_ memory: UpdateMemory) -> Updater {
        let place = UpdatePlace.of(Bundle.main.bundleURL)
        return Updater(
            engine: place == .good ? SparkleEngine() : nil, place: place, memory: memory,
            isAlone: { OtherCopies.running().isEmpty }
        )
    }

    public func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard viewModel?.updater.mayQuit() != false else { return .terminateCancel }
        // It has a button that quits an application after a permission has changed, and does not always start it again.
        // If it does, this changes nothing: there is only one FreeSky.
        if isEndedBySystemSettings() {
            do {
                try reopen()
            } catch {
                Log.session.error("Cannot come back: \(error.localizedDescription, privacy: .public)")
            }
        }
        guard viewModel?.updater.holdsEnd(until: { [weak self] in self?.endNow() }) == true else { return .terminateNow }
        // It ends in any case. macOS waits in a mode of its own, which has only the common timers.
        let limit = Timer(timeInterval: 5, repeats: false) { [weak self] _ in MainActor.assumeIsolated { self?.endNow() } }
        RunLoop.main.add(limit, forMode: .common)
        // For the user it has ended. What is left to do is only to send the installer away. The core comes last: with
        // something under way, it takes a second.
        statusBarController?.remove()
        NSApp.windows.forEach { $0.orderOut(nil) }
        shutDown()
        // The rest happens on the main queue. So nobody may call `terminate` from a block or a task on it.
        return .terminateLater
    }

    public func applicationWillTerminate(_ notification: Notification) { shutDown() }

    private func shutDown() {
        guard !isShuttingDown else { return }
        isShuttingDown = true
        updateTimer?.invalidate()
        keyWindowObservers.forEach(NotificationCenter.default.removeObserver)
        screenLock?.stop()
        wakefulness.keep(false)
        hotKeyController?.unregisterAll()
        takeoverCoordinator?.stop()
        captureObserver?.stop()
        overlayController?.stop()
        layoutProvider.stopObserving()
        viewModel?.stopListeningToCore()
        core?.shutdown()
    }

    /// Says whether the owner types to one of FreeSky's own windows.
    private func observeKeyWindow(_ report: @escaping @Sendable (Bool) -> Void) {
        let center = NotificationCenter.default
        keyWindowObservers = [(NSWindow.didBecomeKeyNotification, true), (NSWindow.didResignKeyNotification, false)]
            .map { name, hasKeyboard in
                center.addObserver(forName: name, object: nil, queue: .main) { _ in report(hasKeyboard) }
            }
    }

    private func makeCore(dispatcher: HostDispatcher) -> any FreeSkyCore {
        let useDemo = CommandLine.arguments.contains("--demo")
        if useDemo {
            return DemoCore()
        }
        #if FREESKY_LINK_CORE
        #if FREESKY_TEST_UPDATES
        let configDir = UpdateTrial.folder ?? NSTemporaryDirectory()
        #else
        let configDir = FileManager.default
            .urls(for: .applicationSupportDirectory, in: .userDomainMask)
            .first?
            .appendingPathComponent("FreeSky", isDirectory: true)
            .path ?? NSTemporaryDirectory()
        #endif
        try? FileManager.default.createDirectory(atPath: configDir, withIntermediateDirectories: true)
        do {
            let core = try NativeCore(configDir: configDir, version: AppVersion.told(), host: dispatcher)
            #if FREESKY_TESTING
            TestHooks.start(directory: configDir) { [weak core] command in _ = core?.send(command) }
            #endif
            return core
        } catch {
            fputs("FreeSky: failed to start native core; pass --demo to run without it.\n", stderr)
            fatalError("Could not start the FreeSky core.")
        }
        #else
        return DemoCore()
        #endif
    }

    private func registerGlobalShortcuts(_ general: General) {
        guard let hotKeyController, let viewModel else { return }
        let warnings = hotKeyController.register(general, isBarOpen: viewModel.isPanelVisible)
        viewModel.hotKeyWarning = warnings.isEmpty ? nil : warnings.joined(separator: " ")
    }

    private func observeUse() {
        guard !isShuttingDown, let vm = viewModel else { return }
        withObservationTracking { _ = vm.use } onChange: { [weak self, weak vm] in
            Task { @MainActor in
                vm?.updater.useChanged()
                self?.observeUse()
            }
        }
    }

    private func observeViewModel() {
        guard !isShuttingDown, let vm = viewModel else { return }
        withObservationTracking {
            _ = vm.sessionState
            _ = vm.messages
            _ = vm.problem
            _ = vm.hotKeyWarning
            _ = vm.capturingScreen
            _ = vm.capturingMicrophone
            _ = vm.overlays
            _ = vm.pendingConfirmation
            _ = vm.desktopText
            _ = vm.isPanelVisible
            _ = vm.confirmationInputUnlocked
            _ = vm.confirmationHasKeyboard
            _ = vm.confirmationChoice
            _ = vm.config.control.keepFocus
            _ = vm.configRevision
            _ = vm.isTyping
            _ = vm.word
            _ = vm.bar.caption
            _ = vm.draftText
            _ = vm.insideApp
            _ = vm.insidePicture
        } onChange: { [weak self] in
            Task { @MainActor [weak self] in
                guard let self, !self.isShuttingDown else { return }
                self.panelController?.syncLayoutAndFocus()
                self.confirmationController?.sync()
                self.desktopTextController?.sync()
                self.overlayController?.sync()
                self.observeViewModel()
            }
        }
    }
}
