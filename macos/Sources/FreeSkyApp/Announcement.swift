import AppKit

/// Tells VoiceOver what comes up in one of FreeSky's windows, which are never what it is reading.
@MainActor
enum Announcement {
    static func say(_ text: String, isUrgent: Bool) {
        guard !text.isEmpty else { return }
        let priority: NSAccessibilityPriorityLevel = isUrgent ? .high : .medium
        NSAccessibility.post(
            element: NSApplication.shared, notification: .announcementRequested,
            userInfo: [.announcement: text, .priority: priority.rawValue]
        )
    }
}
