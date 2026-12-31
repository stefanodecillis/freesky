import os

/// What FreeSky does, for Console and `log stream --predicate 'subsystem == "dev.freesky.FreeSky"'`.
/// Never what the user says, types or sees, and never a key.
public enum Log {
    public static let audio = Logger(subsystem: "dev.freesky.FreeSky", category: "audio")
    public static let session = Logger(subsystem: "dev.freesky.FreeSky", category: "session")
    public static let input = Logger(subsystem: "dev.freesky.FreeSky", category: "input")
    public static let updates = Logger(subsystem: "dev.freesky.FreeSky", category: "updates")
}

extension Command {
    /// What was asked, without its content. `nil` for what happens all the time.
    var logLine: String? {
        switch self {
        case .activate: "activate"
        case .deactivate: "deactivate"
        case .instruct(let text): "instruct, \(text.count) characters"
        case .stop: "stop"
        case .pause: "pause"
        case .resume: "resume"
        case .answer(_, let approve): "answer \(approve)"
        case .setMicrophone(let on): "microphone \(on)"
        case .setConfig: "set_config"
        case .setKey(let provider, let key): "\(key == nil ? "forget" : "set") key of \(provider)"
        case .testProvider(let provider, let model): "test \(provider) \(model)"
        case .connect(.service(let service, let key)): "connect \(service) \(key == nil ? "without" : "with") a key"
        case .connect(.server(_, let key)): "connect a server \(key == nil ? "without" : "with") a key"
        case .cancelConnect: "cancel connecting"
        case .disconnect(let provider): "disconnect \(provider)"
        case .listModels(let provider): "list models of \(provider)"
        case .listenOnDevice: "listen on this Mac"
        case .removeOnDevice: "remove listening on this Mac"
        case .requestPermission(let permission): "request permission \(permission.rawValue)"
        case .saveMemory(let id, let text, _): "\(id == nil ? "add" : "change") an entry of the memory, \(text.count) characters"
        case .removeMemory: "remove an entry of the memory"
        case .resetMemory: "reset_memory"
        case .testTelemetry(let signal, _): "test the receiver for \(signal.rawValue)"
        case .setTelemetryToken(let token): "\(token == nil ? "forget" : "set") the access token of the receivers"
        case .watchDiagnostics(let on): "watch diagnostics \(on)"
        case .touched(_, let scrolled): scrolled ? "scrolled under a drawing" : "clicked beside or on a drawing"
        case .setOwnWindows, .dismissOverlay: nil
        }
    }
}

/// Some of them hold a key or a token, and a description soon ends up in a message about something else.
extension Command: CustomStringConvertible {
    public var description: String { logLine ?? "where the windows or drawings are" }
}

extension Event {
    /// What happened, without its content. `nil` for what happens all the time.
    var logLine: String? {
        switch self {
        case .state(let state): "state \(state.rawValue)"
        case .message(_, let speaker, let text, let done):
            done ? "\(speaker.rawValue) said \(text.count) characters" : nil
        case .actionStarted(_, let action, _): "action \(action.logLine)"
        case .actionFinished(_, let outcome): "action \(outcome.logLine)"
        case .confirmationNeeded(_, _, let risk): "asks, risk \(risk.rawValue)"
        case .confirmationClosed: "question closed"
        case .capturing(let screen, let microphone): "capturing screen \(screen), microphone \(microphone)"
        case .hearing(let hearing): "hears \(hearing.rawValue)"
        case .transcribed(let speech, let characters, let took):
            "heard \(speech) ms of sound, \(characters) characters after \(took) ms"
        case .question(let text): "asks the user, \(text.count) characters"
        case .taskFinished(_, let note, let answer, let usage):
            "task finished, note \(note?.count ?? 0), answer \(answer?.count ?? 0) characters, \(usage)"
        case .permission(let permission, let status): "permission \(permission.rawValue) \(status.rawValue)"
        case .keyStatus(let provider, let present): "key of \(provider) \(present)"
        case .providerTested(let provider, let model, let error, let latency):
            "tested \(provider) \(model): \(error ?? "fine") after \(latency) ms"
        case .connecting(let step): "connecting: \(step.logLine)"
        case .models(let provider, let models, let error): "\(models.count) models of \(provider) \(error ?? "")"
        case .problem(let message, let hint): "problem: \(message) \(hint ?? "")"
        case .configChanged: "config changed"
        case .onDevice(.downloading(_, _, waiting: false)): nil
        case .onDevice(.downloading): "listening on this Mac: the download waits for the connection"
        case .onDevice(.failed(let why, _, _)): "listening on this Mac failed: \(why.rawValue)"
        case .onDevice(let setup): "listening on this Mac is \(setup.isReady ? "ready" : setup == .unsupported ? "not possible" : "not set up")"
        case .onDeviceNeeded: "nobody can listen yet"
        case .sessionForgotten: "session forgotten"
        case .stayAwake(let on): "stay awake \(on)"
        case .inside(let app, let waiting): app == nil ? "on the whole screen" : "inside an application\(waiting ? ", waiting" : "")"
        case .memory(let entries, let refused):
            "memory of \(entries.count) entries, \(entries.filter(\.learned).count) learned\(refused == nil ? "" : ", a change was refused")"
        case .telemetryOverruled: "the environment decides about telemetry"
        case .telemetryToken(let error): "the access token of the receivers was \(error == nil ? "taken" : "refused")"
        case .telemetryTested(let signal, _, let error): "receiver for \(signal.rawValue) \(error == nil ? "answers" : "does not answer")"
        case .capabilities, .microphoneLevel, .agentCursor, .overlays, .insidePicture, .diagnostics: nil
        }
    }
}

private extension ConnectStep {
    /// The page for signing in holds what only the browser should know.
    var logLine: String {
        switch self {
        case .browser: "in the browser"
        case .checking: "checking"
        case .done(let provider): "\(provider) is connected"
        case .failed(let message, _): "failed: \(message)"
        case .cancelled: "cancelled"
        }
    }
}

private extension ActionOutcome {
    var logLine: String {
        switch self {
        case .done: "done"
        case .failed(let message): "failed: \(message)"
        case .cancelled: "cancelled"
        case .refused(let message): "refused: \(message)"
        }
    }
}

private extension Action {
    var logLine: String {
        switch self {
        case .move: "move"
        case .click(_, let button, let count, _): "click \(button.rawValue) \(count)"
        case .drag: "drag"
        case .scroll: "scroll"
        case .type(let text): "type \(text.count) characters"
        case .keypress(let keys): "press \(keys.count) keys"
        case .wait(let ms): "wait \(ms) ms"
        case .openApp: "open_app"
        case .highlight, .arrow, .annotate: "draw"
        case .clearOverlays: "clear_overlays"
        }
    }
}
