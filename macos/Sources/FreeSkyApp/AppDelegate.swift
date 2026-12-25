import AppKit
import FreeSkyKit
import Observation

@MainActor
public final class AppDelegate: NSObject, NSApplicationDelegate {
    private var core: (any FreeSkyCore)?
    private var viewModel: AppViewModel?
    private var tracker: OwnWindowTracker?
    private var panelController: FloatingPanelController?
    private var confirmationController: ConfirmationWindowController?
    private var overlayController: OverlayWindowController?
    private var statusBarController: StatusBarController?
    private var settingsController: SettingsWindowController?
    private var firstRunController: FirstRunWindowController?

    private let layoutProvider = SystemKeyboardLayoutProvider()
    private var captureManager: ScreenCaptureManager?
    private var captureObserver: SystemCaptureEnvironmentObserver?
    private var takeoverMonitor: SystemTakeoverMonitor?
    private var hotKeyController: HotKeyController?
    private var permissionCoordinator: PermissionCoordinator?
    private var isShuttingDown = false

    public func applicationDidFinishLaunching(_ notification: Notification) {
        // LSUIElement in Info.plist keeps FreeSky out of the Dock; enforce accessory policy when launched unbundled.
        NSApp.setActivationPolicy(.accessory)

        layoutProvider.startObserving()

        let permissions = PermissionCoordinator(backend: SystemPermissionBackend())
        self.permissionCoordinator = permissions

        let capture = ScreenCaptureManager(backend: SystemScreenCaptureBackend())
        self.captureManager = capture
        let envObserver = SystemCaptureEnvironmentObserver(manager: capture)
        envObserver.start()
        self.captureObserver = envObserver

        let input = InputController(backend: SystemInputBackend(), layout: layoutProvider)
        let dispatcher = HostDispatcher(
            capture: capture,
            input: input,
            accessibility: SystemAccessibilityBackend(),
            audio: SystemAudioBackend(),
            permissions: permissions,
            secrets: KeychainSecretStore(),
            appLauncher: SystemAppLauncher()
        )

        let activeCore = makeCore(dispatcher: dispatcher)
        self.core = activeCore

        dispatcher.setStreamSinks(
            onFrame: { frame in activeCore.pushFrame(frame) },
            onAudio: { samples in activeCore.pushAudio(samples) }
        )

        let vm = AppViewModel(core: activeCore)
        self.viewModel = vm

        let windowTracker = OwnWindowTracker { [weak vm] rects in
            vm?.reportOwnWindows(rects)
        }
        self.tracker = windowTracker

        let panel = FloatingPanelController(viewModel: vm, tracker: windowTracker)
        let confirmation = ConfirmationWindowController(viewModel: vm, tracker: windowTracker)
        let overlay = OverlayWindowController(viewModel: vm)
        let statusBar = StatusBarController(viewModel: vm)
        let settings = SettingsWindowController(viewModel: vm, tracker: windowTracker)
        let firstRun = FirstRunWindowController(viewModel: vm, tracker: windowTracker)

        self.panelController = panel
        self.confirmationController = confirmation
        self.overlayController = overlay
        self.statusBarController = statusBar
        self.settingsController = settings
        self.firstRunController = firstRun

        vm.onShowSettings = { [weak settings] in settings?.show() }
        vm.onShowFirstRun = { [weak firstRun] in firstRun?.show() }
        vm.onRequestPanelVisibility = { [weak panel] visible in panel?.setVisible(visible) }
        vm.onRequestCornerChange = { [weak panel] corner in panel?.snapToCorner(corner, animated: true) }
        vm.onShortcutsChanged = { [weak self] general in self?.registerGlobalShortcuts(general) }
        vm.onExcludedAppsChanged = { [weak capture] apps in
            Task { await capture?.updateExcludedApps(apps) }
        }
        vm.onOpenPermissionSettings = { [weak permissions] permission in
            Task { await permissions?.openSystemSettings(for: permission) }
        }
        vm.onQuit = {
            NSApp.terminate(nil)
        }

        let hotKeys = HotKeyController(backend: CarbonHotKeyBackend(), layout: layoutProvider)
        hotKeys.setHandler { [weak self] slot in
            Task { @MainActor in
                switch slot {
                case .togglePanel:
                    self?.viewModel?.togglePanel()
                case .emergencyStop:
                    self?.core?.emergencyStop()
                    self?.viewModel?.stopTask()
                }
            }
        }
        self.hotKeyController = hotKeys
        registerGlobalShortcuts(vm.config.general)

        let monitor = SystemTakeoverMonitor()
        self.takeoverMonitor = monitor
        try? monitor.start(
            onActivity: { [weak vm] activity in
                activeCore.reportHumanActivity(activity)
                Task { @MainActor in
                    vm?.noteLocalHumanActivity()
                }
            },
            onEmergencyStop: {
                activeCore.emergencyStop()
            }
        )

        vm.startListeningToCore()
        observeViewModel()

        if !vm.config.general.onboarded {
            firstRun.show()
        } else {
            vm.showPanel()
        }
    }

    public func applicationWillTerminate(_ notification: Notification) {
        isShuttingDown = true
        hotKeyController?.unregisterAll()
        takeoverMonitor?.stop()
        captureObserver?.stop()
        overlayController?.stop()
        layoutProvider.stopObserving()
        viewModel?.stopListeningToCore()
        core?.shutdown()
    }

    private func makeCore(dispatcher: HostDispatcher) -> any FreeSkyCore {
        let useDemo = CommandLine.arguments.contains("--demo")
        if useDemo {
            return DemoCore()
        }
        #if FREESKY_LINK_CORE
        let configDir = FileManager.default
            .urls(for: .applicationSupportDirectory, in: .userDomainMask)
            .first?
            .appendingPathComponent("FreeSky", isDirectory: true)
            .path ?? NSTemporaryDirectory()
        try? FileManager.default.createDirectory(atPath: configDir, withIntermediateDirectories: true)
        do {
            return try NativeCore(configDir: configDir, host: dispatcher)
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
        var warnings: [String] = []
        do {
            try hotKeyController.register(slot: .togglePanel, shortcut: general.shortcut)
        } catch {
            warnings.append(error.localizedDescription)
        }
        do {
            try hotKeyController.register(slot: .emergencyStop, shortcut: general.stopShortcut)
        } catch {
            warnings.append(error.localizedDescription)
        }
        viewModel.hotKeyWarning = warnings.isEmpty ? nil : warnings.joined(separator: " ")
    }

    private func observeViewModel() {
        guard !isShuttingDown, let vm = viewModel else { return }
        withObservationTracking {
            _ = vm.sessionState
            _ = vm.currentAction
            _ = vm.messages
            _ = vm.problem
            _ = vm.hotKeyWarning
            _ = vm.capturingScreen
            _ = vm.capturingMicrophone
            _ = vm.overlays
            _ = vm.agentCursor
            _ = vm.pendingConfirmation
            _ = vm.confirmationInputUnlocked
            _ = vm.config.control.keepFocus
            _ = vm.resumeCountdownSecs
            _ = vm.isEarlierExpanded
        } onChange: { [weak self] in
            Task { @MainActor [weak self] in
                guard let self, !self.isShuttingDown else { return }
                self.panelController?.syncLayoutAndFocus()
                self.confirmationController?.sync()
                self.overlayController?.sync()
                self.statusBarController?.updateIndicator()
                self.observeViewModel()
            }
        }
    }
}
