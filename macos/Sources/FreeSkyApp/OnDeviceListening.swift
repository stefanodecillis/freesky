import FreeSkyKit

/// What there is to tell of listening on this Mac. The download moves on within one of them.
public enum ListeningStage: Equatable, Sendable {
    /// Nobody has chosen it.
    case offered
    case gettingReady
    case ready
    case failed

    /// `nil` where it cannot be had.
    init?(_ setup: OnDeviceSetup, config: Config) {
        if setup == .unsupported { return nil }
        guard config.transcriber?.isOnDevice == true else {
            self = .offered
            return
        }
        self = switch setup {
        case .ready: .ready
        case .failed: .failed
        case .unsupported, .absent, .downloading: .gettingReady
        }
    }
}

public enum ListeningButton: Equatable, Sendable {
    case setUp, cancel, tryAgain
}

/// What the row for listening says of this Mac, and its button beside the menu.
public struct ListeningRow: Equatable, Sendable {
    public struct Progress: Equatable, Sendable {
        public let done: UInt64
        public let bytes: UInt64
        public var part: Double { bytes == 0 ? 0 : min(1, Double(done) / Double(bytes)) }
    }

    public let line: String
    public var button: ListeningButton?
    public var progress: Progress?
    public var isFailure = false

    /// `nil`: this Mac has no part in it, and the row says the same as for any model.
    /// `offersModels`: those of a service, in the menu beside it.
    init?(_ setup: OnDeviceSetup, config: Config, offersModels: Bool) {
        typealias Text = Strings.OnDevice
        switch ListeningStage(setup, config: config) {
        case nil:
            return nil
        case .offered:
            guard !config.somebodyListens else { return nil }
            line = Text.offer(download: setup.isReady ? nil : setup.bytes, offersModels: offersModels)
            button = .setUp
        case .ready:
            let isSecond = config.voice.repliesAloud && config.live?.model.isEmpty == false
            line = isSecond ? Text.stepsIn : Text.listens
        case .gettingReady, .failed:
            switch setup {
            case .failed(let why, let needed, _):
                (line, button, isFailure) = (Text.fault(why, needed: needed), .tryAgain, true)
            case .downloading(let done, let bytes, let waiting) where waiting || Text.megabytes(done) > 0:
                line = waiting ? Text.interrupted(done, of: bytes) : Text.gettingReady(done, of: bytes)
                (button, progress) = (.cancel, Progress(done: done, bytes: bytes))
            case .unsupported, .absent, .downloading, .ready:
                (line, button) = (Text.gettingReady, .cancel)
            }
        }
    }
}

extension BarState.Caption {
    /// For whoever wanted the microphone when nobody could listen.
    init?(_ setup: OnDeviceSetup, config: Config, isTaskRunning: Bool) {
        typealias Text = Strings.OnDevice
        guard let stage = ListeningStage(setup, config: config) else { return nil }
        kind = .listening(stage)
        switch stage {
        case .offered:
            (text, detail) = (Text.nobody, Text.canDoIt(download: setup.isReady ? nil : setup.bytes))
            button = .setUp
        case .gettingReady:
            var (percent, isWaiting) = (0, false)
            if case .downloading(let done, let bytes, let waiting) = setup {
                percent = Int(ListeningRow.Progress(done: done, bytes: bytes).part * 100)
                isWaiting = waiting
            }
            (text, detail) = (Text.gettingReady(percent: percent), isWaiting ? Text.typeWhileWaiting : Text.typeMeanwhile)
        case .ready:
            (text, detail) = (Text.canListen, Text.speakNow)
        case .failed:
            text = Text.failed
            detail = ListeningRow(setup, config: config, offersModels: false)?.line
            button = .tryAgain
        }
        // The core would refuse it.
        if isTaskRunning { button = nil }
    }
}

extension Config {
    /// A voice model listens as well, if nothing else does.
    var somebodyListens: Bool { [transcriber, live].contains { $0?.model.isEmpty == false } }
}

extension AppViewModel {
    func modelMenu(_ purpose: Purpose) -> ModelMenu {
        ModelMenu(purpose, config: config, lists: modelLists, onDevice: onDevice)
    }

    var listeningRow: ListeningRow? {
        ListeningRow(onDevice, config: config, offersModels: !modelMenu(.listening).groups.isEmpty)
    }

    /// Also without a service, or nobody could cancel the download.
    var showsModels: Bool { !config.providers.isEmpty || config.transcriber?.isOnDevice == true }
    var showsConnected: Bool { !config.providers.isEmpty || onDevice.isReady }

    func press(_ button: ListeningButton) {
        switch button {
        case .setUp, .tryAgain: listenOnDevice()
        // Not "None": whoever listened before does so again.
        case .cancel: removeOnDevice()
        }
    }
}
