import Foundation

/// Keeps the Mac and its display on, and with that unlocked, during a long task. Closing the lid still
/// puts it to sleep.
@MainActor
final class Wakefulness {
    private var activity: (any NSObjectProtocol)?

    func keep(_ on: Bool) {
        if on, activity == nil {
            activity = ProcessInfo.processInfo.beginActivity(
                options: [.userInitiated, .idleDisplaySleepDisabled],
                reason: Strings.Settings.Control.longTaskRuns
            )
        } else if !on, let held = activity {
            ProcessInfo.processInfo.endActivity(held)
            activity = nil
        }
    }
}
