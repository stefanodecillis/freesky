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
    private var core: (any FreeSkyCore)?
    private var viewModel: AppViewModel?
    private var tracker: OwnWindowTracker?
    private var panelController: FloatingPanelController?
    private var confirmationController: ConfirmationWindowController?
    private var desktopTextController: DesktopTextController?
    private var overlayController: OverlayWindowController?
    private var statusBarController: StatusBarController?
    private var settingsController: SettingsWindowController?
    private var firstRunController: FirstRunWindowController?
    private var ownDesktopWindow: OwnDesktopWindowController?
    private var ownDesktop: OwnDesktopController?
    private var ownDesktopObserver: OwnDesktopObserver?
    private let desktop = AgentDesktopState()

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

    public func applicationDidFinishLaunching(_ notification: Notification) {
        // LSUIElement in Info.plist keeps FreeSky out of the Dock; enforce accessory policy when launched unbundled.
        NSApp.setActivationPolicy(.accessory)

        layoutProvider.startObserving()

        let permissions = PermissionCoordinator(backend: SystemPermissionBackend())
        self.permissionCoordinator = permissions

        // The core sees the displays of the desktop the agent is on. Without a desktop of its own,
        // those are all there are.
        let desktop = self.desktop
        let capture = ScreenCaptureManager(
            backend: DesktopCaptureBackend(inner: SystemScreenCaptureBackend(), desktop: desktop)
        )
        self.captureManager = capture
        let envObserver = SystemCaptureEnvironmentObserver(manager: capture)
        envObserver.start()
        self.captureObserver = envObserver

        let overlayWindowRegistry = IgnoredWindowRegistry()
        let targets = AgentTargetStore()
        let frontmost = FrontmostTracker()
        // The agent has a pointer and a keyboard of its own where macOS offers what that needs.
        // Else it shares the owner's, and then everything the owner does counts as taking over.
        let inputSystem = MacAgentInputSystem(frontmost: frontmost, ignoredWindows: overlayWindowRegistry)
        let ownInput = inputSystem.map { AgentInputBackend(system: $0, targets: targets, desktop: desktop) }
        let launcher = SystemAppLauncher(targets: targets)
        // A desktop of its own needs the display for it, and hands that do not need the user's pointer.
        let ownDesktop = inputSystem.flatMap { system -> OwnDesktopController? in
            guard AgentDisplay.isAvailable else { return nil }
            return OwnDesktopController(
                system: SystemOwnDesktop(launcher: launcher, frontmost: frontmost),
                state: desktop,
                targets: targets,
                letGo: { system.letGo(of: $0) }
            )
        }
        self.ownDesktop = ownDesktop
        ownDesktopObserver = ownDesktop.map { OwnDesktopObserver(controller: $0, state: desktop) }
        ownDesktopObserver?.start()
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
        let input = InputController(
            backend: ownInput ?? SystemInputBackend(),
            layout: layoutProvider,
            onPress: { point in
                // What it presses on its own desktop is on no screen that the user sees.
                guard !desktop.isAway else { return }
                Task { @MainActor in overlayBox.overlay?.showPress(at: point) }
            }
        )
        let dispatcher = HostDispatcher(
            capture: capture,
            input: input,
            accessibility: SystemAccessibilityBackend(
                ignoredWindowRegistry: overlayWindowRegistry,
                targets: targets,
                frontmost: frontmost,
                desktop: desktop
            ),
            audio: SystemAudioBackend(),
            permissions: permissions,
            secrets: KeychainSecretStore(),
            appLauncher: launcher,
            desktop: desktop,
            ownDesktop: ownDesktop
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
            monitor: SystemTakeoverMonitor(
                surroundings: ownInput == nil ? nil : surroundings,
                // A menu of the agent's on its own desktop must not keep what the user types.
                onKey: { ownDesktop?.userActed() }
            ) { point, scrolled in
                if !scrolled { ownDesktop?.userActed() }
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
        let itsDesktop = OwnDesktopWindowController(viewModel: vm, tracker: windowTracker)
        self.ownDesktopWindow = itsDesktop
        vm.onShowOwnDesktop = { [weak itsDesktop] in itsDesktop?.show() }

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
            } else if !ScreenLock.isLocked {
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
        closeOwnDesktop()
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

    /// Its display goes with FreeSky, so what the agent has opened there is asked to close first. Only
    /// if there is such a desktop, and no longer than the applications take to answer.
    private func closeOwnDesktop() {
        ownDesktopObserver?.stop()
        guard let ownDesktop, desktop.own != nil else { return }
        let done = DispatchSemaphore(value: 0)
        Task.detached {
            await ownDesktop.close()
            done.signal()
        }
        _ = done.wait(timeout: .now() + 4)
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
        let warnings = hotKeyController.register(general, isBarOpen: viewModel.isPanelVisible)
        viewModel.hotKeyWarning = warnings.isEmpty ? nil : warnings.joined(separator: " ")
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
            _ = vm.config.control.keepFocus
            _ = vm.configRevision
            _ = vm.isTyping
            _ = vm.word
            _ = vm.draftText
            _ = vm.ownDesktopIsOpen
            _ = vm.isOnOwnDesktop
            _ = vm.ownDesktopPicture
        } onChange: { [weak self] in
            Task { @MainActor [weak self] in
                guard let self, !self.isShuttingDown else { return }
                self.panelController?.syncLayoutAndFocus()
                self.confirmationController?.sync()
                self.desktopTextController?.sync()
                self.overlayController?.sync()
                self.ownDesktopWindow?.sync()
                self.observeViewModel()
            }
        }
    }
}
