import Foundation

/// All there is to see of the bar: one line, and at times a small label below it.
public struct BarState: Equatable, Sendable {
    public enum Mode: Sendable {
        case idle
        /// The microphone is on.
        case listening
        case working
        /// The owner has control, and the task waits.
        case paused
        /// The task waits for a yes or no.
        case asking
    }

    public struct Caption: Equatable, Sendable {
        /// Whatever else there is to tell, the bar itself says or nobody has to know.
        public enum Kind: Equatable, Sendable {
            case problem
            /// The owner wanted the microphone when nobody could listen.
            case listening(ListeningStage)
            /// What the agent needs to know, or why it could not do what it was asked for.
            case word
        }

        public let kind: Kind
        public let text: String
        public var detail: String?
        public var button: ListeningButton?

        /// It is the same one while the download moves on, and comes only once.
        public var id: String {
            if case .listening(let stage) = kind { "\(stage)" } else { text }
        }

        public var isProblem: Bool { kind == .problem || kind == .listening(.failed) }
    }

    /// What the round button at the right does. The microphone has a button of its own.
    public enum Action: Sendable {
        case send, stop, resume
    }

    public let mode: Mode
    /// Stands in the text field while it is empty.
    public let hint: String
    public let caption: Caption?

    public func action(hasText: Bool) -> Action? {
        switch mode {
        case .idle, .listening: hasText ? .send : nil
        // Return sends a correction. A button for it would take the place of the one that stops.
        case .working, .asking: .stop
        case .paused: hasText ? .send : .resume
        }
    }
}

extension AppViewModel {
    /// What was said last is still being understood when somebody mutes right after it.
    public var showsMeter: Bool { capturingMicrophone || hearing == .understanding }

    /// The one word of the small bar while a task runs. Where the agent works is the only thing it adds.
    public var workingSign: String {
        guard let insideApp else { return Strings.Bar.working }
        return isWaitingToGoInside ? Strings.Lab.waiting(for: insideApp) : Strings.Lab.working(in: insideApp)
    }

    public var bar: BarState {
        let mode: BarState.Mode = switch sessionState {
        case .idle: .idle
        case .listening: capturingMicrophone ? .listening : .idle
        case .executing: .working
        case .humanControl: .paused
        case .awaitingConfirmation: .asking
        }
        let hint = switch hearing {
        case .speech: Strings.Bar.speech
        case .understanding: Strings.Bar.understanding
        case .nothing:
            switch mode {
            case .idle: Strings.Bar.idle
            case .paused: Strings.Bar.paused
            // Nobody hears whoever talks to a microphone that is off.
            // What is typed during a question does not answer it, but starts anew with a correction.
            case .working where !capturingMicrophone, .asking where !capturingMicrophone: Strings.Bar.type
            case .listening, .working, .asking: Strings.Bar.talk
            }
        }
        return BarState(mode: mode, hint: hint, caption: caption(mode))
    }

    /// One thing at a time, the most important first.
    private func caption(_ mode: BarState.Mode) -> BarState.Caption? {
        if let problem {
            return .init(kind: .problem, text: problem.message, detail: problem.hint)
        }
        if isListeningWanted, let caption = BarState.Caption(onDevice, config: config, isTaskRunning: isTaskRunning) {
            return caption
        }
        if let hotKeyWarning {
            return .init(kind: .problem, text: hotKeyWarning)
        }
        // The question says it already.
        if mode == .asking { return nil }
        return word.map { .init(kind: .word, text: $0.text) }
    }
}
