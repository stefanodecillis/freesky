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
        onStopUI: @escaping @MainActor () -> Void
    ) {
        switch slot {
        case .togglePanel:
            Task { @MainActor in
                onTogglePanel()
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
    private var takeoverCoordinator: TakeoverCoordinator?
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

        let overlayWindowRegistry = IgnoredWindowRegistry()
        let input = InputController(backend: SystemInputBackend(), layout: layoutProvider)
        let dispatcher = HostDispatcher(
            capture: capture,
            input: input,
            accessibility: SystemAccessibilityBackend(ignoredWindowRegistry: overlayWindowRegistry),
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
        let coordinator = TakeoverCoordinator(
            monitor: SystemTakeoverMonitor(),
            onActivity: { activity in
                activeCore.reportHumanActivity(activity)
                Task { @MainActor in
                    vmBox.vm?.noteLocalHumanActivity()
                }
            },
            onEmergencyStop: {
                activeCore.emergencyStop()
            }
        )
        self.takeoverCoordinator = coordinator

        let vm = AppViewModel(
            core: activeCore,
            takeover: coordinator,
            isInputControlPermitted: checkInputGranted
        )
        vmBox.vm = vm
        self.viewModel = vm

        let windowTracker = OwnWindowTracker { [weak vm] rects in
            vm?.reportOwnWindows(rects)
        }
        self.tracker = windowTracker

        let panel = FloatingPanelController(viewModel: vm, tracker: windowTracker)
        let confirmation = ConfirmationWindowController(viewModel: vm, tracker: windowTracker)
        let overlay = OverlayWindowController(viewModel: vm, ignoredWindowRegistry: overlayWindowRegistry)
        let statusBar = StatusBarController(viewModel: vm)
        let settings = SettingsWindowController(viewModel: vm, tracker: windowTracker)
        let firstRun = FirstRunWindowController(viewModel: vm, tracker: windowTracker)

        self.panelController = panel
        self.confirmationController = confirmation
        self.overlayController = overlay
        self.statusBarController = statusBar
        self.settingsController = settings
        self.firstRunController = firstRun

        let hotKeys = HotKeyController(backend: CarbonHotKeyBackend(), layout: layoutProvider)
        hotKeys.setHandler { [weak vm] slot in
            HotKeyActionRouter.handle(
                slot: slot,
                core: activeCore,
                onTogglePanel: { vm?.togglePanel() },
                onStopUI: { vm?.stopTask() }
            )
        }
        self.hotKeyController = hotKeys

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
        vm.onPollPermissions = { [weak permissions, weak vm] in
            guard let permissions, let vm else { return }
            let statuses = await permissions.refreshAll()
            for (permission, status) in statuses {
                vm.apply(.permission(permission: permission, status: status))
            }
        }
        vm.onQuit = {
            NSApp.terminate(nil)
        }

        // Wait for the core's first `config_changed` before registering shortcuts or deciding
        // between First Run and the floating panel so saved user settings take effect once.
        vm.onInitialConfigReceived = { [weak self, weak firstRun, weak vm, weak capture] initialConfig in
            self?.registerGlobalShortcuts(initialConfig.general)
            Task { await capture?.updateExcludedApps(initialConfig.privacy.excludedApps) }
            if !initialConfig.general.onboarded {
                firstRun?.show()
            } else {
                vm?.showPanel()
            }
        }

        // Attempt to start takeover monitoring at launch; if Accessibility is not granted yet,
        // it retries automatically when Accessibility becomes granted and before every activate.
        _ = coordinator.ensureRunning(inputControlGranted: checkInputGranted())

        vm.startListeningToCore()
        observeViewModel()
    }

    public func applicationWillTerminate(_ notification: Notification) {
        isShuttingDown = true
        hotKeyController?.unregisterAll()
        takeoverCoordinator?.stop()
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
            let core = try NativeCore(configDir: configDir, host: dispatcher)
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
            _ = vm.refusedNotice
            _ = vm.problem
            _ = vm.hotKeyWarning
            _ = vm.capturingScreen
            _ = vm.capturingMicrophone
            _ = vm.overlays
            _ = vm.agentCursor
            _ = vm.pendingConfirmation
            _ = vm.confirmationInputUnlocked
            _ = vm.config.control.keepFocus
            _ = vm.configRevision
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
