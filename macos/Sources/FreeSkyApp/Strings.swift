import Foundation
import FreeSkyKit

/// Centralised UI copy. Plain, short, specific; no exclamation marks, no emoji.
public enum Strings {
    public static let appName = "FreeSky"

    public enum Bar {
        public static let idle = "Ask FreeSky"
        public static let listening = "Talk or type"
        public static let asking = "Waiting for your answer"
        /// "opening Files" becomes "Opening Files".
        public static func working(_ summary: String) -> String {
            guard let first = summary.first else { return "Working" }
            return first.uppercased() + summary.dropFirst()
        }
        public static func paused(seconds: Int?) -> String {
            guard let seconds, seconds > 0 else { return "You have control" }
            return "Paused for \(seconds) s"
        }
        public static func onHold(_ summary: String) -> String { "On hold: \(summary)" }
        public static let tookOverWithPointer = "You used the mouse where FreeSky is working"
        public static let tookOverWithKeyboard = "You typed where FreeSky is working"
    }

    public enum Panel {
        public static let inputLabel = "Instruction"
        public static let stop = "Stop"
        public static let resume = "Resume"
        public static let pause = "Pause"
        public static let minimise = "Minimise"
        public static let send = "Send"
        public static let mute = "Mute microphone"
        public static let unmute = "Turn microphone on"
        public static let showLastAnswer = "Show Last Answer"
        public static let position = "Position"
        public static let left = "Left"
        public static let centre = "Centre"
        public static let right = "Right"
        public static let openSettings = "Settings..."
        public static let openFirstRun = "Setup..."
        public static let quit = "Quit FreeSky"
        public static let dismissProblem = "Dismiss notice"
    }

    public enum Takeover {
        public static let unavailable =
            "FreeSky cannot notice when you use the mouse or press Escape twice. Use Stop, or restart FreeSky."
    }

    public enum DesktopText {
        public static let windowTitle = "FreeSky canvas"
        public static let close = "Close"
    }

    public enum Confirmation {
        public static let title = "Confirm action"
        public static let dontAllow = "Don't Allow"
        public static let allowOnce = "Allow Once"
        public static let byVoice = "Say yes or no, or choose here."

        public static func explanationLine(_ risk: Risk) -> String {
            let label: String
            switch risk {
            case .observe: label = "observing"
            case .navigate: label = "navigating"
            case .edit: label = "editing"
            case .communicate: label = "sending"
            case .agree: label = "agreeing in your name"
            case .delete: label = "deleting"
            case .purchase: label = "purchasing"
            case .credential: label = "using credentials"
            case .security: label = "changing security settings"
            case .privileged: label = "an administrator action"
            }
            return "Counts as \(label). You decide this in Settings, Safety."
        }
    }

    public enum Overlay {
        public static let agentCursorBadge = "FreeSky"
        public static let dismissNote = "Dismiss note"
    }

    public enum MenuBar {
        public static let showPanel = "Show FreeSky"
        public static let hidePanel = "Hide FreeSky"
        public static let capturingScreen = "Capturing screen"
        public static let capturingMic = "Listening on microphone"
        public static let capturingBoth = "Capturing screen and microphone"
        public static let idleStatus = "Not capturing"
        public static let stopSession = "Stop session"
    }

    public enum Settings {
        public static let windowTitle = "FreeSky Settings"
        public static let savesImmediately = "Changes save immediately."
        public static let lockedWhileWorking =
            "Cannot be changed while the agent is working. Take over or press Stop first."

        public enum Tabs {
            public static let models = "Models"
            public static let control = "Control"
            public static let voice = "Voice"
            public static let privacy = "Privacy"
            public static let safety = "Safety"
            public static let shortcuts = "Shortcuts"
            public static let instructions = "Custom Instructions"
        }

        public enum Models {
            public static let rolesHeading = "Roles"
            public static let agentRole = "Agent"
            public static let agentRoleHint = "Looks at the screen and performs actions."
            public static let voiceRole = "Voice (live)"
            public static let voiceRoleHint = "Optional. Speaks with you if replies are spoken, see Voice."
            public static let transcriptionRole = "Transcription"
            public static let transcriptionRoleHint = "Writes down what you say, for the agent."
            public static let noneOption = "None"
            public static let providerLabel = "Provider"
            public static let modelLabel = "Model"
            public static let modelPlaceholder = "Model name"
            public static let coordinatesLabel = "Coordinates"
            public static let coordinatesAuto = "Auto"
            public static let coordinatesPixels = "Pixels"
            public static let coordinatesNormalized = "0 to 1000"
            public static let testButton = "Test"
            public static let testing = "Testing..."
            public static func testSucceeded(latencyMs: UInt32) -> String { "Connected (\(latencyMs) ms)" }
            public static let providersHeading = "Providers"
            public static let addProviderHeading = "Add provider"
            public static let presetLabel = "Preset"
            public static let idLabel = "Name"
            public static let idPlaceholder = "e.g. my-openai"
            public static let apiStyleLabel = "API format"
            public static let baseUrlLabel = "Base URL"
            public static let baseUrlPlaceholder = "https://api.example.com/v1"
            public static let apiKeyLabel = "API key"
            public static let apiKeyPlaceholder = "Paste key (stored in Keychain)"
            public static let noKeyNeededToggle = "No API key required (local server)"
            public static let addButton = "Add provider"
            public static let saveKey = "Save key"
            public static let clearKey = "Clear key"
            public static let removeProvider = "Remove"
            public static let keySaved = "Key saved"
            public static let keyMissing = "Key missing"
            public static let keylessBadge = "No key needed"
            public static let noProvidersYet = "No providers added yet. Add one below."

            public static func apiStyleName(_ style: ApiStyle) -> String {
                switch style {
                case .openaiChat: return "OpenAI Chat Completions"
                case .openai: return "OpenAI Responses"
                case .anthropic: return "Anthropic Messages"
                case .gemini: return "Google Gemini"
                }
            }
        }

        public enum Control {
            public static let actionSpeed = "Action speed"
            public static let deliberate = "Deliberate"
            public static let balanced = "Balanced"
            public static let fast = "Fast"
            public static func actionSpeedHint(_ speed: ActionSpeed) -> String {
                switch speed {
                case .deliberate: return "Slower pointer motion and pauses between steps so every action is easy to follow."
                case .balanced: return "Natural pace with brief settle checks after each step."
                case .fast: return "Minimal pauses between steps for experienced use."
                }
            }
            public static let modelSpeed = "Model speed"
            public static let modelDefault = "Default"
            public static let modelFastest = "Fastest"
            public static let modelSpeedHint = "Fastest uses lower reasoning effort and priority tiers where available."
            public static let keepFocus = "Keep keyboard focus in FreeSky"
            public static let keepFocusHint = "Type corrections while the agent works. It then has to click into a field before it can type."
            public static let resumeAfter = "Resume after you take control"
            public static let resumeManual = "Wait for Resume"
            public static func resumeSeconds(_ secs: UInt32) -> String { "After \(secs) seconds" }
            public static let resumeHint = "Clicking, scrolling or typing where FreeSky is working pauses it at once. Everywhere else you can work on."
            public static let longTasks = "Long tasks"
            public static let longTasksHint = "Works on without stopping at the limit below, and keeps the Mac awake and unlocked meanwhile. Uses more of your model's limit. FreeSky still asks after 1,000 steps."
            public static let longTaskRuns = "FreeSky is working on a long task"
            public static let maxTurns = "Maximum steps per task"
            public static let launchAtLogin = "Open FreeSky at login"
            public static let launchAtLoginNeedsApproval =
                "macOS does not allow it yet. Switch FreeSky on in System Settings, General, Login Items."
            public static let launchAtLoginFailed =
                "macOS did not accept the change. You can add or remove FreeSky in System Settings, General, Login Items."
            public static let openLoginItems = "Open Login Items..."
        }

        public enum Voice {
            public static let listenOnOpen = "Start listening when the panel opens"
            public static let listenOnOpenHint = "Turns the microphone on automatically each time you open FreeSky."
            public static let repliesAloud = "Speak replies aloud"
            public static let repliesAloudHint = "Off: FreeSky only listens, and what you wanted to know appears on the screen. On: the voice model tells you answers and asks you questions, and you can answer and approve by voice."
            public static let voiceName = "Voice name"
            public static let voicePlaceholder = "Provider default"
            public static let microphonePermission = "Microphone access"
        }

        public enum Privacy {
            public static let excludedAppsHeading = "Excluded applications"
            public static let excludedAppsHint = "These apps are left out of screen capture and never typed into."
            public static let chooseApplication = "Choose application..."
            public static let chooseApplicationTitle = "Choose an application to exclude"
            public static let searchApplications = "Search applications..."
            public static let runningBadge = "Running"
            public static let noMatchingApps = "No matching applications found."
            public static let addByIdentifier = "Add by bundle identifier"
            public static let bundleIdPlaceholder = "Bundle ID (e.g. com.example.App)"
            public static let addApp = "Add"
            public static let done = "Done"
            public static let removeApp = "Remove excluded app"
            public static let memoryHeading = "Memory"
            public static let rememberToggle = "Remember context across sessions"
            public static let rememberHint = "Keeps helpful notes from prior tasks on this Mac."
            public static let resetMemory = "Reset memory"
            public static let confirmReset = "Confirm reset"
            public static let cancelReset = "Cancel"
            public static let memoryCleared = "Memory has been cleared."
            public static let localOnlyNote = "Frames, audio, and transcripts stay in memory and are never written to disk. API keys are stored in macOS Keychain."
        }

        public enum Safety {
            public static let heading = "Require confirmation"
            public static let intro = "Automatic goes ahead with what you asked for in your own words, and asks about everything else."
            public static let allow = "Allow"
            public static let automatic = "Automatic"
            public static let confirm = "Ask"
            public static let deny = "Block"
            public static let communicateTitle = "Communicate"
            public static let communicateDetail = "Sending emails, chat messages, or public posts."
            public static let agreeTitle = "Agree"
            public static let agreeDetail = "Accepting terms, signing, or giving consent in your name."
            public static let deleteTitle = "Delete"
            public static let deleteDetail = "Deleting files, records, or items that cannot be recovered."
            public static let purchaseTitle = "Purchase"
            public static let purchaseDetail = "Checking out, placing orders, or transferring money."
            public static let credentialTitle = "Credentials"
            public static let credentialDetail = "Typing into password fields or reading secrets."
            public static let securityTitle = "Security settings"
            public static let securityDetail = "Changing system permissions, firewall, or account security."
            public static let privilegedTitle = "Administrator actions"
            public static let privilegedDetail = "Running commands or installers that require administrator privileges."
            public static let unknownTargetsTitle = "Confirm unknown controls"
            public static let unknownTargetsDetail = "Ask before clicking a control whose accessible name cannot be read."
        }

        public enum Shortcuts {
            public static let globalHeading = "Global shortcuts"
            public static let togglePanelLabel = "Open or hide FreeSky"
            public static let stopLabel = "Stop agent immediately"
            public static let shortcutPlaceholder = "e.g. ctrl+space"
            public static let apply = "Apply"
            public static let doubleEscapeNote = "Pressing Escape twice within one second always stops the agent, even while another app is focused."
            public static let panelHeading = "In the FreeSky panel"
            public static let enterSend = "Return"
            public static let enterSendDesc = "Send instruction"
            public static let shiftEnterNewline = "Shift + Return"
            public static let shiftEnterNewlineDesc = "Insert a new line"
            public static let escMinimise = "Escape"
            public static let escMinimiseDesc = "Take away an answer, then minimise the panel when idle"
            public static let cmdDToggle = "Command + D"
            public static let cmdDToggleDesc = "Switch between voice and typing"
        }

        public enum Instructions {
            public static let heading = "Custom instructions"
            public static let hint = "Added to every task. For example, preferred apps, language, or formatting conventions."
            public static let clear = "Clear"
            public static func characterCount(_ count: Int) -> String { "\(count) characters" }
        }
    }

    public enum Permissions {
        public static let screenRecording = "Screen Recording"
        public static let screenRecordingDetail = "Lets FreeSky see what is on your displays during a session."
        public static let accessibility = "Accessibility"
        public static let accessibilityDetail = "Lets FreeSky read control names, click, type, and detect when you take over."
        public static let microphone = "Microphone"
        public static let microphoneDetail = "Optional. Lets you speak instructions instead of typing."
        public static let requiredBadge = "Required"
        public static let optionalBadge = "Optional"
        public static let granted = "Granted"
        public static let notGranted = "Not granted"
        public static let denied = "Denied"
        public static let unavailable = "Unavailable"
        public static let grant = "Grant"
        public static let openSettings = "Open Settings"
        public static let refresh = "Check again"

        public static func statusLabel(_ status: PermissionStatus) -> String {
            switch status {
            case .granted: return granted
            case .denied: return denied
            case .notDetermined: return notGranted
            case .unavailable: return unavailable
            }
        }
    }

    public enum FirstRun {
        public static let windowTitle = "Set up FreeSky"
        public static let stepModel = "1. Model"
        public static let stepPermissions = "2. Permissions"
        public static let stepFirstTask = "3. First task"
        public static let modelHeading = "Choose a model and key"
        public static let modelSubtitle = "Pick a provider for the desktop agent and enter its API key."
        public static let keepKeyPlaceholder = "Leave empty to keep the saved key"
        public static let permissionsHeading = "Grant macOS permissions"
        public static let permissionsSubtitle = "Screen Recording and Accessibility are required. Microphone is optional."
        public static let firstTaskHeading = "Try a first task"
        public static let firstTaskSubtitle = "Run a quick task now or finish setup and open FreeSky anytime."
        public static let taskPlaceholder = "Describe a simple task to try..."
        public static let runTask = "Run task"
        public static let finish = "Finish"
        public static let back = "Back"
        public static let next = "Continue"
        public static let exampleOne = "Show what is on my screen"
        public static let exampleTwo = "Open Calculator"
        public static let exampleThree = "Open Finder and highlight the sidebar"
    }
}
