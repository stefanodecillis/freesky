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
        public enum Kind: Sendable {
            case problem
            /// What the agent needs to know, or what the owner would not expect and cannot see.
            case word
            /// What the owner has asked for, as it was understood.
            case request
            case hold
        }

        public let kind: Kind
        public let text: String
        public var detail: String?
        public var canBeDismissed = false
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
        if hasText { return .send }
        return switch mode {
        case .idle, .listening: nil
        // A running task can always be stopped here. While it waits there is a second button for that.
        case .working, .asking: .stop
        case .paused: .resume
        }
    }
}

extension AppViewModel {
    public var bar: BarState {
        let mode: BarState.Mode = switch sessionState {
        case .idle: .idle
        case .listening: capturingMicrophone ? .listening : .idle
        case .executing: .working
        case .humanControl: .paused
        case .awaitingConfirmation: .asking
        }
        let hint = switch mode {
        case .idle: Strings.Bar.idle
        case .listening: Strings.Bar.listening
        case .working: Strings.Bar.working(currentAction?.summary ?? "")
        case .paused: Strings.Bar.paused(seconds: resumeCountdownSecs)
        case .asking: Strings.Bar.asking
        }
        return BarState(mode: mode, hint: hint, caption: caption(mode))
    }

    /// One thing at a time, the most important first.
    private func caption(_ mode: BarState.Mode) -> BarState.Caption? {
        if let problem {
            return .init(kind: .problem, text: problem.message, detail: problem.hint, canBeDismissed: true)
        }
        if let hotKeyWarning {
            return .init(kind: .problem, text: hotKeyWarning, canBeDismissed: true)
        }
        // The question says it already.
        if mode == .asking { return nil }
        if mode == .paused {
            let held = currentAction.map(\.summary).flatMap { $0.isEmpty ? nil : Strings.Bar.onHold($0) }
            guard let reason = takeoverReasonLine else {
                return held.map { .init(kind: .hold, text: $0) }
            }
            return .init(kind: .hold, text: reason, detail: held)
        }
        if let word {
            return .init(kind: .word, text: word.text, canBeDismissed: true)
        }
        // A stray word that leads to nothing is not worth showing.
        guard mode == .working, hasActed, let heard else { return nil }
        return .init(kind: .request, text: heard)
    }
}
