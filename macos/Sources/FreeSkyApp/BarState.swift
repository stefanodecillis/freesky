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
            /// What the agent says, or what it could not do.
            case said
            /// What the owner has asked for, as it was understood.
            case request
            case hold
        }

        public let kind: Kind
        public let text: String
        public var detail: String?
        public var canBeDismissed = false
    }

    /// What the round button at the right does.
    public enum Action: Sendable {
        case startMicrophone, stopMicrophone, send, stop, resume
    }

    public let mode: Mode
    /// Stands in the text field while it is empty.
    public let hint: String
    public let caption: Caption?

    public func action(hasText: Bool) -> Action {
        if hasText { return .send }
        return switch mode {
        case .idle: .startMicrophone
        case .listening: .stopMicrophone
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
        if let refusedNotice {
            return .init(kind: .problem, text: refusedNotice)
        }
        if let said {
            return .init(kind: .said, text: said)
        }
        guard mode == .working, let request = messages.last(where: { $0.speaker == .user })?.text else { return nil }
        return .init(kind: .request, text: request)
    }
}
