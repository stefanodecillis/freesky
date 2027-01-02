import Foundation

/// Dispatches every `HostRequest`, synchronous input event, `releaseAll`, and audio playback
/// call from `NativeCore` to the macOS platform subsystems.
public final class HostDispatcher: HostPlatformBridge, @unchecked Sendable {
    private let capture: ScreenCaptureManager
    private let input: InputController
    private let accessibility: any AccessibilityBackend
    private let audio: any AudioBackend
    private let permissions: PermissionCoordinator
    private let secrets: any SecretStorage
    private let appLauncher: any AppLaunching
    private let inside: (any InsideControlling)?
    private let place: AgentPlace?

    private let lock = NSLock()
    private var frameSink: (@Sendable (CapturedFrame) -> Void)?
    private var audioSink: (@Sendable ([Int16]) -> Void)?

    public init(
        capture: ScreenCaptureManager,
        input: InputController,
        accessibility: any AccessibilityBackend,
        audio: any AudioBackend,
        permissions: PermissionCoordinator,
        secrets: any SecretStorage,
        appLauncher: any AppLaunching,
        inside: (any InsideControlling)? = nil,
        place: AgentPlace? = nil
    ) {
        self.capture = capture
        self.input = input
        self.accessibility = accessibility
        self.audio = audio
        self.permissions = permissions
        self.secrets = secrets
        self.appLauncher = appLauncher
        self.inside = inside
        self.place = place
    }

    public func setStreamSinks(
        onFrame: @escaping @Sendable (CapturedFrame) -> Void,
        onAudio: @escaping @Sendable ([Int16]) -> Void
    ) {
        lock.withLock {
            self.frameSink = onFrame
            self.audioSink = onAudio
        }
    }

    public func handleRequest(_ request: HostRequest) async -> HostReplyPayload {
        do {
            switch request {
            case .permission(let permission):
                let status = await permissions.status(for: permission)
                return .ok(status)

            case .requestPermission(let permission):
                let status = await permissions.request(permission)
                return .ok(status)

            case .displays:
                let window = place?.inside?.windowID
                let list = try await capture.displays()
                // The points the core sends next are counted from where it is told the window is, and
                // from nowhere else: the picture follows the window by itself, the core's points do not.
                if let window, let shown = list.first, shown.id == AgentPlace.displayID {
                    place?.show(shown.bounds, of: window)
                }
                return .ok(list)

            case .startCapture(let options):
                let sink = lock.withLock { frameSink }
                try await capture.startCapture(options: options) { frame in
                    sink?(frame)
                }
                return .okNull

            case .stopCapture:
                await capture.stopCapture()
                return .okNull

            case .activeWindow:
                let window = await accessibility.activeWindow()
                return .okOptional(window)

            case .windowAt(let at):
                let window = await accessibility.windowAt(at)
                return .okOptional(window)

            case .elementAt(let at):
                let element = await accessibility.elementAt(at)
                return .okOptional(element)

            case .focusedElement:
                let element = await accessibility.focusedElement()
                return .okOptional(element)

            case .elements(let limit):
                let list = await accessibility.elements(limit: limit)
                return .ok(list)

            case .inSight(let limit):
                let windows = await accessibility.inSight(limit: limit)
                return .ok(windows)

            case .openApp(let name):
                try await appLauncher.openApp(named: name)
                return .okNull

            case .workInside(let app):
                guard let inside else { throw PlatformError.unsupported(what: "working inside one application") }
                return .ok(try await inside.workInside(app))

            case .leaveApp:
                await inside?.leave()
                return .okNull

            case .defaultBrowser:
                return .okOptional(appLauncher.defaultBrowser())

            case .held:
                return .ok(audio.isVoiceProcessingOn ? ["voice_processing"] : [String]())

            case .startInput(let rate):
                let sink = lock.withLock { audioSink }
                try await audio.startInput(rate: rate) { samples in
                    sink?(samples)
                }
                return .okNull

            case .stopInput:
                await audio.stopInput()
                return .okNull

            case .stopPlayback:
                let heardMs = await audio.stopPlayback()
                return .ok(heardMs)

            case .getSecret(let name):
                let value = try await secrets.get(name: name)
                return .okOptional(value)

            case .setSecret(let name, let value):
                try await secrets.set(name: name, value: value)
                return .okNull

            case .deleteSecret(let name):
                try await secrets.delete(name: name)
                return .okNull
            }
        } catch let error as PlatformError {
            return .error(error)
        } catch {
            return .error(.failed(message: error.localizedDescription))
        }
    }

    public func performInput(_ event: InputEvent) -> InputDispatchStatus {
        input.perform(event)
    }

    public func interruptInput() {
        input.interruptWait()
    }

    public func releaseAll() {
        input.releaseAll()
    }

    public func playAudio(rate: UInt32, samples: [Int16]) {
        do {
            try audio.play(rate: rate, samples: samples)
        } catch {
            fputs("FreeSky: audio playback failed (\(error.localizedDescription))\n", stderr)
        }
    }
}
