import Foundation
import FreeSkyKit

/// Centralised UI copy. Plain, short, specific; no exclamation marks, no emoji.
public enum Strings {
    public static let appName = "FreeSky"

    public enum Bar {
        public static let idle = "Ask FreeSky"
        public static let talk = "Talk or type"
        public static let speech = "Listening"
        public static let understanding = "One moment"
        /// The only thing it says of itself.
        public static let working = "Working"
        public static let paused = "Paused"
        public static let returnSends = "Return sends the correction"
        /// While it works or asks, and the microphone is off.
        public static let type = "Type a correction"
        /// Only for VoiceOver.
        public static let finished = "FreeSky has finished"
    }

    public enum Panel {
        public static let inputLabel = "Instruction"
        public static let stop = "Stop"
        public static let resume = "Resume"
        public static let pause = "Pause"
        public static let minimise = "Hide FreeSky"
        public static let send = "Send"
        public static let mute = "Mute microphone"
        public static let unmute = "Turn microphone on"
        public static func hearing(_ hearing: Hearing) -> String {
            switch hearing {
            case .nothing: "The microphone is on"
            case .speech: "FreeSky hears you"
            case .understanding: "FreeSky has heard you out"
            }
        }
        public static let showLastAnswer = "Show Last Answer"
        public static let copyLastAnswer = "Copy Last Answer"
        public static let position = "Position"
        public static let left = "Left"
        public static let centre = "Centre"
        public static let right = "Right"
        public static let openSettings = "Settings…"
        public static let openFirstRun = "Setup…"
        public static let quit = "Quit FreeSky"
        public static let dismissProblem = "Dismiss"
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
        /// How to answer, besides with the pointer. `shortcut` opens and closes the bar at other times.
        public static func how(byVoice: Bool, hasKeyboard: Bool, shortcut: String?) -> String? {
            let keys = hasKeyboard ? "Tab goes to the other button, Return presses it." : shortcut.map { "\($0) brings the keyboard here." }
            let parts = [byVoice ? "Say yes or no, or choose here." : nil, keys].compactMap(\.self)
            return parts.isEmpty ? nil : parts.joined(separator: " ")
        }
        /// For VoiceOver.
        public static func announcement(_ message: String, shortcut: String?) -> String {
            ([message] + (shortcut.map { ["Press \($0) to answer with the keyboard."] } ?? [])).joined(separator: "\n")
        }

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
        public static let dismissNote = "Dismiss note"
    }

    public enum MenuBar {
        public static let showPanel = "Show FreeSky"
        public static let hidePanel = "Hide FreeSky"
        public static let capturingScreen = "Capturing screen"
        public static let capturingMic = "Listening on microphone"
        public static let capturingBoth = "Capturing screen and microphone"
        public static let idleStatus = "Not capturing"
        public static let stopSession = "Stop Session"
        public static let lastTask = "Last Task"
        public static func failed(_ step: String) -> String { "\(step) (failed)" }
        public static func refused(_ step: String) -> String { "\(step) (not allowed)" }
        public static func interrupted(_ step: String) -> String { "\(step) (interrupted)" }
        public static let endedEarly = "It ended before it was done."
    }

    public enum Edit {
        public static let title = "Edit"
        public static let undo = "Undo"
        public static let redo = "Redo"
        public static let cut = "Cut"
        public static let copy = "Copy"
        public static let copied = "Copied"
        public static let paste = "Paste"
        public static let selectAll = "Select All"
    }

    public enum Settings {
        public static let windowTitle = "FreeSky Settings"
        public static let search = "Search"
        public static let nothingFound = "Nothing of that name"
        public static let lockedWhileWorking =
            "Cannot be changed while the agent is working."
        public static let instructionsDetail =
            "Added to every task. For example preferred apps, your language, or how you like dates to be written."
        /// In the empty field.
        public static let instructionsExample = "Write dates as 31/12/2026. Use Firefox for everything private."

        public enum Tabs {
            public static let ai = "AI"
            public static let general = "General"
            public static let tasks = "Tasks"
            public static let voice = "Voice"
            public static let memory = "Memory"
            public static let safety = "Safety"
            public static let privacy = "Privacy"
            public static let instructions = "Instructions"
            public static let diagnostics = "Diagnostics"
            public static let lab = "Lab"
        }
    }

    public enum Connect {
        public static let first = "Connect an AI"
        public static let another = "Connect another"
        public static let anotherDetail = "ChatGPT, Claude, Gemini, your own server and more."
        public static let connected = "Connected"
        public static let ownServer = "Your own server"
        public static let connect = "Connect"
        public static let signIn = "Sign In"
        public static let cancel = "Cancel"
        public static let tryAgain = "Try Again"
        public static let gotIt = "Got It"
        public static let enterKey = "Enter Key"
        public static let disconnect = "Disconnect"
        public static let manageUsage = "Manage usage"
        public static let usagePage = URL(string: "https://chatgpt.com/settings/usage")!

        public static func button(_ service: AIService) -> String {
            switch service {
            case .chatGPT: "Continue with ChatGPT"
            case .openRouter: signIn
            case .claude, .gemini, .openAI, .ollama, .lmStudio, .server: connect
            }
        }
        /// In the list.
        public static func detail(_ service: AIService) -> String {
            switch service {
            case .chatGPT: "Quickest, if you have a plan. Sign in with your browser."
            case .claude: "With an API key from Anthropic."
            case .gemini: "With an API key from Google, which has a free tier."
            case .openAI: "With an API key, paid for by use."
            case .openRouter: "Models of many makers. Sign in with your browser."
            case .ollama, .lmStudio: "Runs on this Mac."
            case .server: "LiteLLM, vLLM and others, by their address."
            }
        }
        public static func title(_ service: AIService) -> String {
            service == .server ? "Connect your server" : "Connect \(service.name)"
        }
        public static func explanation(_ service: AIService) -> String {
            switch service {
            case .chatGPT: "FreeSky uses the models of your ChatGPT plan. It cannot see your chats."
            case .claude:
                "Anthropic does not let other apps use a Claude subscription, so FreeSky needs an API key. It stays in your Keychain."
            case .gemini:
                "Google does not let other apps use a Gemini subscription, so FreeSky needs an API key. It stays in your Keychain."
            case .openAI: "The key stays in your Keychain."
            case .openRouter: "FreeSky gets a key of its own, which you can take back at OpenRouter at any time."
            case .ollama, .lmStudio: "FreeSky looks for it on this Mac."
            case .server: "FreeSky finds out by itself which models it has and how to talk to them."
            }
        }
        public static let getKey = "Get an API key"
        public static let showKey = "Show the key"
        public static let hideKey = "Hide the key"
        public static let copyLink = "Copy Link"
        public static let linkCopied = "Copied"
        public static let key = "API key"
        public static let keyPrompt = "Paste the key"
        public static let keyIfNeeded = "Only if it needs one"
        public static let address = "Address"
        public static let addressPrompt = "my-server:8080 or https://ai.example.org"
        public static let inBrowser = "Go on in your browser"
        /// What the browser shows never reaches us when it is an error.
        public static func browserHelp(_ service: AIService) -> String {
            service == .chatGPT
                ? "Does the page show an error, or is it gone? Try again, or sign in with another account. A work or school account may need its administrator to allow FreeSky first."
                : "Does the page show an error, or is it gone? Try again."
        }
        public static let checking = "Checking"
        public static let planInUse = "You're using your ChatGPT plan"
        public static let planInUseDetail =
            "What FreeSky does counts towards your plan. You can see and limit it in ChatGPT."

        public static let plan = "Your ChatGPT plan"
        public static let withKey = "API key"
        public static let onThisMac = "On this Mac"
        public static let keyMissing = "The key is missing."
        public static let signedOut = "You are signed out."
        public static func models(_ count: Int) -> String { count == 1 ? "1 model" : "\(count) models" }
        public static func leaveTitle(_ name: String) -> String { "Disconnect \(name)?" }
        public static let leaveDetail = "FreeSky forgets the key or the sign-in. Models chosen from it have to be chosen again."
    }

    public enum Models {
        public static let heading = "Models"
        public static func title(_ purpose: Purpose) -> String {
            switch purpose {
            case .tasks: "Tasks"
            case .listening: "Listening"
            case .voice: "Speaking"
            }
        }
        public static func detail(_ purpose: Purpose) -> String {
            switch purpose {
            case .tasks: "Sees the screen and works."
            case .listening: "Writes down what you say."
            case .voice: "Answers you aloud."
            }
        }
        /// Nothing is chosen for listening, but the microphone has a listener all the same.
        public static let voiceListens = "The voice model hears you, as nothing is chosen here."
        /// Typing works without it, so nothing else would say why the microphone does not.
        public static func nobodyListens(isOffered: Bool) -> String {
            isOffered
                ? "You can type your tasks. To speak them, choose a model here."
                : "You can type your tasks. To speak them, also connect Gemini or OpenAI."
        }
        public static let recommended = "Recommended"
        public static let all = "All models"
        public static let loading = "Loading"
        public static let none = "None"
        public static let choose = "Choose a model"
        public static let other = "Other Model…"
        public static let otherDetail = "For a model that is not in the list. Write its name as the provider does."
        public static let from = "From"
        public static let name = "Model"
        public static func namePrompt(_ purpose: Purpose) -> String {
            switch purpose {
            case .tasks: "claude-sonnet-5-6"
            case .listening: "gemini-3-flash"
            case .voice: "gpt-realtime-2.1"
            }
        }
        public static let use = "Use"
        public static let test = "Test"
        public static let testHelp = "Sends each chosen model a short question"
        public static func answered(latencyMs: UInt32) -> String {
            "Answered in \(String(format: "%.1f", Double(latencyMs) / 1000)) s"
        }
        public static func nothing(_ purpose: Purpose) -> String {
            switch purpose {
            case .tasks: "Nothing connected offers a model"
            case .listening: "Connect Gemini or OpenAI for this"
            case .voice: "Connect OpenAI or Gemini for this"
            }
        }
    }

    /// Listening on this Mac itself. Whoever reads it hears of no model and no maker.
    public enum OnDevice {
        public static let name = "On this Mac"
        public static let setUp = "Set Up"

        static func megabytes(_ bytes: UInt64) -> UInt64 { (bytes + 500_000) / 1_000_000 }
        public static func size(_ bytes: UInt64) -> String { "\(megabytes(bytes)) MB" }
        public static func progress(_ done: UInt64, of bytes: UInt64) -> String { "\(megabytes(done)) of \(size(bytes))" }

        /// `download`: nothing if it is there from before.
        public static func offer(download: UInt64?, offersModels: Bool) -> String {
            let needs = download.map {
                " It is free, needs one download of \(size($0)), and understands English, Italian, French, German, Spanish, Portuguese and Japanese."
            }
            return "You can type your tasks. To speak them, let this Mac listen." + (needs ?? "")
                + (offersModels ? " Or choose a model here." : "")
        }
        public static let gettingReady = "Getting ready to listen. You can go on meanwhile."
        public static func gettingReady(_ done: UInt64, of bytes: UInt64) -> String {
            "Getting ready to listen: \(progress(done, of: bytes)). You can go on meanwhile."
        }
        public static func interrupted(_ done: UInt64, of bytes: UInt64) -> String {
            megabytes(done) == 0
                ? "There is no connection. The download begins when it is back."
                : "The download is interrupted at \(progress(done, of: bytes)). It continues when the connection is back."
        }
        public static let listens = "Writes down what you say, on this Mac. The recording does not leave it."
        public static let stepsIn = "Steps in when the voice model cannot listen."
        public static func fault(_ why: SetupFault, needed: UInt64) -> String {
            switch why {
            // Rounded up, or it would still not be enough.
            case .noRoom: "There is not enough room on this Mac. Free \((needed + 999_999) / 1_000_000) MB, then try again."
            case .disk: "FreeSky could not save the download on this Mac."
            case .damaged: "The download arrived damaged. Try again, or connect Gemini or OpenAI to speak."
            case .gone: "The download is not available any more. Update FreeSky, or connect Gemini or OpenAI to speak."
            }
        }

        // In the bar.
        public static let nobody = "Nothing is set up to listen to you."
        public static func canDoIt(download: UInt64?) -> String {
            download.map { "This Mac can do it, with one download of \(size($0))." } ?? "This Mac can do it."
        }
        public static func gettingReady(percent: Int) -> String {
            percent == 0 ? isGettingReady : "Getting ready to listen: \(percent) %."
        }
        public static let typeMeanwhile = "You can type meanwhile."
        public static let typeWhileWaiting = "It continues when the connection is back. You can type meanwhile."
        public static let canListen = "FreeSky can listen now."
        public static let speakNow = "Turn on the microphone and speak."
        public static let failed = "Listening could not be set up."
        /// Also for VoiceOver.
        public static let isGettingReady = "Getting ready to listen."

        // Among what is connected.
        public static let connected = "This Mac"
        public static func connectedDetail(_ bytes: UInt64) -> String { "Listens to you, \(size(bytes))" }
        public static let remove = "Remove"
        public static let removeTitle = "Remove the download?"
        public static let removeDetail = "To listen on this Mac again, FreeSky has to fetch it again."

        public static func title(_ button: ListeningButton) -> String {
            switch button {
            case .setUp: setUp
            case .cancel: Connect.cancel
            case .tryAgain: Connect.tryAgain
            }
        }
        /// For VoiceOver, which reads a button without what stands beside it.
        public static func label(_ title: String) -> String { "\(title), \(Models.title(.listening))" }
    }

    public enum General {
        public static let openAtLogin = "Open FreeSky at login"
        public static let openAtLoginNeedsApproval =
            "macOS does not allow it yet. Switch FreeSky on in System Settings, General, Login Items."
        public static let openAtLoginFailed =
            "macOS did not accept the change. You can add or remove FreeSky in System Settings, General, Login Items."
        public static let openLoginItems = "Open Login Items"
        public static let shortcuts = "Shortcuts"
        public static let toggleShortcut = "Open or close FreeSky"
        public static let stopShortcut = "Stop at once"
        public static let muteShortcut = "Mute or unmute"
        public static let muteShortcutDetail = "While the bar is open."
        public static let pressKeys = "Press the keys"
        public static let takenKeys = "Used already"
        /// A letter alone would only be typed.
        public static let needsModifier = "Add ⌘, ⌃ or ⌥"
        public static let needsModifierSpoken = "Add Command, Control or Option"
        public static let otherKey = "Take another key"
        public static let recordHelp = "Click, then press the new keys. Escape keeps the old ones."
        public static let escapeTwice =
            "Pressing Escape twice within a second always stops the agent, whatever app you are in."
        public static let animation = "While it works"
        public static let animationDetail = "Moves above the bar for as long as FreeSky works."
        public static func name(_ animation: WorkingAnimation) -> String {
            switch animation {
            case .cloud: "Cloud"
            case .globe: "Globe"
            case .crystal: "Crystal"
            case .eye: "Eye"
            case .orb: "Orb"
            }
        }
        public static let inTheBar = "In the bar"
        public static let barKeys: [(keys: String, does: String)] = [
            ("Return", "Send"),
            ("Shift Return", "New line"),
            ("⌘D", "Mute or unmute while you type"),
            ("Esc", "Take away an answer, then close the bar"),
            ("F6", "Read an answer with the keyboard"),
            ("Right-click", "All options, and the last task"),
            ("Drop a file", "Write its path, for FreeSky to work with"),
        ]
    }

    public enum About {
        public static let heading = "About"
        public static let terms = "Terms of Use"
        public static let termsPage = URL(string: "https://freesky.dev/terms/")!
        public static let privacy = "Privacy Policy"
        public static let privacyPage = URL(string: "https://freesky.dev/privacy/")!
        public static let source = "Source Code on GitHub (MIT Licence)"
        public static let sourcePage = URL(string: "https://github.com/stefanodecillis/freesky")!
    }

    public enum Updates {
        public static let heading = "Updates"
        public static func version(_ version: String) -> String { "FreeSky \(version)" }
        /// The state in one sentence.
        public static func line(_ state: UpdateState, isAutomatic: Bool, now: Date) -> String {
            switch state {
            case .ownBuild: "This is a build of your own. It does not update itself."
            case .misplaced(.locked): "FreeSky cannot update itself, because this account may not change it where it is."
            case .misplaced: "To update itself, FreeSky has to be in the Applications folder."
            case .current(nil): "Not checked yet"
            case .current(let checked?):
                "Up to date, checked \(Diagnostics.ago(max(0, Int(now.timeIntervalSince(checked) / 60))))"
            case .checking: "Looking for a new version"
            case .found(let version): "\(version) is available."
            case .downloading(let version): "Downloading \(version)"
            case .ready(let version) where isAutomatic:
                "\(version) is ready. It is put in place when you are not using FreeSky."
            case .ready(let version): "\(version) is ready. It is put in place when you quit FreeSky."
            case .needsNewerSystem(let version): "\(version) is available, but it needs a newer macOS."
            case .failed(.unreachable): "New versions cannot be reached at the moment."
            case .failed(.notGenuine): "The update could not be verified, so it was not installed."
            case .failed(.noRoom): "There is not enough room on this Mac for the new version."
            case .failed(.notInstalled): "The new version could not be installed."
            case .failed(.broken):
                "The part of FreeSky that updates it does not start. Download FreeSky again to repair it."
            }
        }
        public static let checkNow = "Check Now"
        public static let download = "Download"
        public static let restartNow = "Restart Now"
        public static let automatic = "Update automatically"
        public static let automaticDetail =
            "FreeSky gets new versions by itself and puts them in place when you are not using it."
        public static let versions = "Versions"
        public static func name(_ channel: UpdateChannel) -> String {
            switch channel {
            case .stable: "Stable"
            case .nightly: "Nightly, may have faults"
            }
        }
        /// Below the choice, for whoever comes back from the nightly versions.
        public static let ahead =
            "This nightly version is newer than the last stable one. The next stable version will replace it."
        public static let downloadStable = "Download the Last Stable Version"
        public static let whatsNew = "What's new"
        /// In the menu of the icon.
        public static let check = "Check for Updates…"
        public static let restart = "Restart to Update"
        public static func found(_ version: String) -> String { "\(version) Is Available…" }
        /// Of the icon itself, which has a dot then.
        public static func iconReady(_ version: String) -> String { "\(appName), \(version) is ready" }
        public static let restartDuringTask = "FreeSky is working. Restart now?"
        public static let restartAnyway = "Restart"
        public static let later = "Later"

        public static let moveTitle = "Move FreeSky to the Applications folder?"
        public static let moveDetail = "It can only update itself from there."
        public static let moveDetailRunning =
            "It can only update itself from there. The FreeSky that is running already is quit first."
        public static let move = "Move"
        public static let dontMove = "Not Now"
        public static let moveFailed = "FreeSky could not be moved."
        public static let moveQuitFirst =
            "Another FreeSky is running and does not quit. Quit it, then open this one again."
        public static let moveByHand = "Drag it to the Applications folder in Finder, then open it from there."
    }

    public enum Lab {
        public static let intro = "Things that are still being tried out. They may change or go away."
        public static let insideApps = "Work inside apps"
        public static let insideAppsDetail =
            "FreeSky can do a task inside one app, behind your windows, while you go on working. "
            + "It decides when that fits and can always use the whole computer."
        public static let insideAppsUnavailable = "This version of macOS does not offer it."
        public static let textFirst = "Read the screen as text"
        public static let textFirstDetail =
            "FreeSky reads visible windows as text before taking screenshots. "
            + "It still takes a screenshot when an app does not describe what is on screen. Faster and cheaper on most tasks."
        /// On the bar while it works there. Short, because the bar is.
        public static func working(in app: String) -> String { "Working in \(app)" }
        public static func waiting(for app: String) -> String { "Waiting for \(app)" }
        /// For whoever cannot see the picture in the question.
        public static let picture = "The window it works in"
    }

    public enum Tasks {
        public static let speed = "Speed"
        public static let steps = "Steps"
        public static func name(_ speed: ActionSpeed) -> String {
            switch speed {
            case .deliberate: "Slow"
            case .balanced: "Normal"
            case .fast: "Fast"
            }
        }
        public static func detail(_ speed: ActionSpeed) -> String {
            switch speed {
            case .deliberate: "Moves slowly and pauses, so that you can follow."
            case .balanced: "Moves at a natural pace."
            case .fast: "Hardly pauses between steps."
            }
        }
        public static let fastModel = "Quick answers from the model"
        public static let fastModelDetail = "It thinks less, and a faster tier is used where there is one. That can cost more."
        public static let length = "Length"
        public static let long = "Long tasks"
        public static let longDetail =
            "Works on without a limit, and keeps the Mac awake and unlocked meanwhile. Uses more of your model's limit. FreeSky still asks after 1,000 steps."
        public static let longTaskRuns = "FreeSky is working on a long task"
        public static let most = "Most steps"
        public static func mostDetail(_ steps: ClosedRange<UInt32>) -> String {
            "\(steps.lowerBound) to \(steps.upperBound). After that it asks whether to go on."
        }
        public static let together = "Working together"
        public static let takeover = "When you take over"
        public static let takeoverDetail =
            "FreeSky shares your pointer on this Mac, so it pauses while you use the mouse or keyboard."
        public static func goesOn(after seconds: UInt32?) -> String {
            seconds.map { "Go on after \($0) seconds" } ?? "Wait for Resume"
        }
        public static let keepFocus = "Keep the keyboard in the bar"
        public static let keepFocusDetail = "For typing corrections while it works."
    }

    public enum Voice {
        public static let listenOnOpen = "Listen when the bar opens"
        public static let listenOnOpenDetail = "Turns the microphone on each time you open FreeSky."
        public static let repliesAloud = "Speak replies aloud"
        public static let repliesAloudDetail =
            "Answers and questions are spoken, and you can answer and approve by voice. Otherwise FreeSky only listens, and answers appear on the screen."
        public static let voice = "Voice"
        public static let usual = "Default"
    }

    public enum Safety {
        public static let heading = "Before it does something that counts"
        public static let intro = "Automatic goes ahead with what you asked for in your own words, and asks about everything else."
        public static let sensitive = "Sensitive"
        public static func name(_ decision: Decision) -> String {
            switch decision {
            case .allow: "Always allow"
            case .automatic: "Automatic"
            case .confirm: "Always ask"
            case .deny: "Never"
            }
        }
        public static let communicate = "Send"
        public static let communicateDetail = "Emails, messages, invitations and posts."
        public static let agree = "Agree"
        public static let agreeDetail = "Accept terms, sign, or consent in your name."
        public static let delete = "Delete"
        public static let deleteDetail = "What cannot be brought back."
        public static let purchase = "Buy"
        public static let purchaseDetail = "Place orders, or transfer money."
        public static let credential = "Passwords"
        public static let credentialDetail = "Type into password fields, or show secrets."
        public static let security = "Security settings"
        public static let securityDetail = "Change permissions, the firewall, or the security of an account."
        public static let privileged = "Administrator"
        public static let privilegedDetail = "Run commands or installers that need an administrator."
        public static let unknown = "Ask before unknown buttons"
        public static let unknownDetail = "When an app does not say what a button is called."
    }

    public enum Privacy {
        public static let excluded = "Apps FreeSky never sees"
        public static let excludedDetail = "They are left out of what it sees, and it never types into them."
        public static let add = "Add App…"
        public static let remove = "Remove"
        public static let search = "Search"
        public static let nothingFound = "No app of that name. A bundle identifier works too."
        public static func addIdentifier(_ id: String) -> String { "Add \(id)" }
        public static let staysHere =
            "Pictures and sound are never written to disk. Of what you say, only what the memory keeps is written down, and only while it is on. Keys are in your Keychain."
    }

    public enum Telemetry {
        public static let usageHeading = "Usage data"
        public static let usageAbout =
            "Helps to make FreeSky better. Only numbers, words from a fixed list and the names of public models: never what you say, type or see, nor the name of an app, a file, a server or a person."
        public static let usage = "Share usage data"
        public static func name(_ level: UsageLevel) -> String {
            switch level {
            case .off: "Off"
            case .minimal: "Minimal"
            case .full: "Full"
            }
        }
        public static func detail(_ level: UsageLevel) -> String {
            switch level {
            case .off: "Nothing is sent."
            case .minimal: "How tasks end, with which model, and how fast it answers."
            case .full: "Also what FreeSky costs your Mac, where the time goes and what goes wrong, linked by a random number."
            }
        }
        public static let setByEnvironment = "Set by the environment FreeSky was started in."
        /// At the end of the setup. Nothing is sent before it is finished.
        public static let firstRun =
            "Only numbers, words from a fixed list and the names of public models: never what you say, type or see. You can change it at any time in the settings, under Privacy."
        public static let ownHeading = "Your own measurements"
        public static let ownAbout = "Only for you, and in more detail. Nothing of this goes to FreeSky's makers."
        public static let keep = "Keep on this Mac"
        public static let keepDetail = "The last days, in measurements.jsonl beside the settings. Off deletes it."
        public static let receivers = "OpenTelemetry receivers"
        public static func name(_ signal: Signal) -> String {
            switch signal {
            case .traces: "Traces"
            case .metrics: "Metrics"
            case .logs: "Logs"
            }
        }
        public static func example(_ signal: Signal) -> String { "http://localhost:4318/v1/\(signal.rawValue)" }
        public static let test = "Test"
        public static let token = "Access token"
        public static let tokenAbout = "Only if your receivers want one."
        public static let tokenKept = "Kept in your Keychain, and sent to all three."
        public static let tokenExample = "Token or header, like X-Team: 7"
        public static let tokenOrHeader = "Token or header"
        public static let save = "Save"
        public static let replace = "Replace…"
        public static let remove = "Remove"
        public static func state(_ state: ReceiverState) -> String {
            switch state {
            case .off: "Off"
            case .untested: "Not tested yet"
            case .testing: "Testing…"
            case .connected: "Connected"
            case .failed(let why): why
            case .setByEnvironment(isOff: false): "Set by the environment"
            case .setByEnvironment(isOff: true): "Off, set by the environment"
            }
        }
    }

    public enum Diagnostics {
        public static let now = "Right now"
        public static let nowAbout =
            "The parts of macOS that work for FreeSky work for every other app as well. Compare before and after."
        public static let measuring = "One moment"
        public static func name(_ who: Who) -> String {
            switch who {
            case .freesky: appName
            case .windowServer: "Window server"
            case .audioServer: "Sound"
            case .screenCapture: "Screen recording"
            case .accessibility: "Accessibility"
            }
        }
        /// What it does, and of FreeSky what the last hour was like.
        public static func detail(_ process: ProcessUse) -> String? {
            switch process.who {
            case .freesky:
                if let average = process.average, let peak = process.peak {
                    "\(share(average)) on average in the last hour, \(share(peak)) at most"
                } else {
                    nil
                }
            case .windowServer: "Draws the screen"
            case .audioServer: "Plays and records"
            case .screenCapture: "Takes the pictures"
            case .accessibility: "Says what controls there are"
            }
        }

        public static let lastHour = "The last hour"
        public static let lastHourAbout = "100 % is all of one processor."
        public static let onlyWhileOpen =
            "100 % is all of one processor. Nothing is kept on this Mac, so this only grows while the page is open."
        public static let noMinuteYet = "The first minute is not over yet."
        public static let hourAgo = "60 minutes ago"
        public static let present = "Now"
        /// What the pointer is on in the chart. The last minute that is over has ended just now.
        public static func minute(endedAgo minutes: Int) -> String {
            minutes == 0 ? "The last minute" : ago(minutes)
        }

        public static let timings = "Where the time goes"
        public static let noTimings = "Nothing yet. Give FreeSky a task."
        public static func name(_ what: Timed) -> String {
            switch what {
            case .task: "A task"
            case .look: "Looking at the screen"
            case .model: "The model's answer"
            case .action: "An action"
            case .microphoneStart: "Starting the microphone"
            case .transcription: "Writing down what you say"
            }
        }
        public static func detail(_ timing: Timing) -> String {
            switch (timing.count, timing.failed) {
            case (1, 0): "Once"
            case (1, _): "Once, and it failed"
            case (let count, 0): "\(count) times"
            case (let count, let failed): "\(count) times, \(failed) failed"
            }
        }
        /// Of a single time it would be the same once more.
        public static func longest(_ timing: Timing) -> String? {
            timing.count > 1 ? "\(time(ms: timing.longestMs)) at most" : nil
        }

        public static let incidents = "What went wrong"
        public static let noIncidents = "Nothing since FreeSky was started."
        public static func title(_ incident: Incident) -> String {
            switch incident.kind {
            case .busyWhileIdle: "FreeSky was busy with nothing to do"
            case .heldWhileIdle:
                switch incident.held {
                case .microphone: "The microphone was still on"
                case .screen: "The screen was still being recorded"
                case .voiceProcessing: "Voice processing was still on"
                case nil: "Something was still on"
                }
            case .fault: "\(name(incident.part)): \(name(incident.fault))"
            }
        }
        public static func detail(_ incident: Incident) -> String {
            let last = ago(Int(incident.minutesAgo))
            let when = incident.count == 1 ? last.prefix(1).uppercased() + last.dropFirst() : "\(incident.count) times, the last \(last)"
            return switch (incident.kind, incident.held, incident.lastAction) {
            case (.busyWhileIdle, _, let action?): "\(when), after \(name(action))"
            case (.heldWhileIdle, .voiceProcessing, _): "\(when). It makes other apps quiet."
            default: when
            }
        }
        private static func name(_ part: Part?) -> String {
            switch part {
            case .agent: "Task"
            case .screen: "Screen"
            case .microphone: "Microphone"
            case .speech: "Speech"
            case nil: appName
            }
        }
        private static func name(_ fault: Fault?) -> String {
            switch fault {
            case .keyRejected: "the provider rejected the key"
            case .modelMissing: "the provider does not have this model"
            case .rateLimited: "too many requests"
            case .noCredit: "no credit left"
            case .providerFailed: "the provider had a problem"
            case .requestRefused: "the provider refused the request"
            case .network: "the provider could not be reached"
            case .unexpectedAnswer: "the answer could not be understood"
            // There was no picture, or no sound.
            case .system: "it could not be used"
            case .internal: "FreeSky itself had a problem"
            case nil: "something did not work"
            }
        }
        private static func name(_ action: ActionKind) -> String {
            switch action {
            case .move: "moving the pointer"
            case .click: "a click"
            case .drag: "a drag"
            case .scroll: "scrolling"
            case .type: "typing"
            case .keys: "a keyboard shortcut"
            case .wait: "a pause"
            case .openApp: "opening an app"
            case .draw: "drawing"
            }
        }

        /// 0.52 is 52 %.
        public static func share(_ share: Float) -> String { percent(Double(share) * 100) }
        public static func percent(_ percent: Double) -> String {
            String(format: percent < 9.95 ? "%.1f\u{A0}%%" : "%.0f\u{A0}%%", percent)
        }
        public static func memory(_ bytes: UInt64) -> String {
            let megabytes = Double(bytes) / 1_048_576
            return megabytes < 999.5
                ? String(format: "%.0f\u{A0}MB", megabytes) : String(format: "%.1f\u{A0}GB", megabytes / 1024)
        }
        public static func time(ms: UInt32) -> String {
            let seconds = Double(ms) / 1000
            if ms < 1000 { return "\(ms)\u{A0}ms" }
            if seconds < 59.5 { return String(format: seconds < 9.95 ? "%.1f\u{A0}s" : "%.0f\u{A0}s", seconds) }
            let whole = Int(seconds.rounded())
            return whole % 60 == 0 ? "\(whole / 60)\u{A0}min" : "\(whole / 60)\u{A0}min \(whole % 60)\u{A0}s"
        }
        static func ago(_ minutes: Int) -> String {
            switch minutes {
            case 0: "just now"
            case 1: "1 minute ago"
            case ..<60: "\(minutes) minutes ago"
            case ..<120: "1 hour ago"
            case ..<2880: "\(minutes / 60) hours ago"
            default: "\(minutes / 1440) days ago"
            }
        }
    }

    public enum Memory {
        public static let enabled = "Remember what helps in later tasks"
        public static let enabledDetail =
            "Few things only: which browser and profile you use for what, how you like things done, your details for forms. FreeSky writes them down by itself when you mention or correct them."
        public static let known = "What FreeSky knows"
        public static let knownDetail =
            "It stays on this Mac, and goes to your AI with every task while this is on. Do not write passwords here."
        public static let nothing = "Nothing yet. Write something below, or tell FreeSky to remember it."
        public static let learned = "Learned by FreeSky"
        public static let entry = "Entry"
        public static let new = "New entry"
        public static let example = "For example: I use the profile Work for clients"
        public static let add = "Add"
        public static let remove = "Remove"
        public static let forgetTitle = "Forget everything"
        public static let forget = "Forget…"
        public static let forgetQuestion = "Forget everything?"
        public static let forgetDetail = "All entries are deleted. This cannot be undone."
        public static let forgetNow = "Forget"
    }

    public enum Permissions {
        public static let heading = "Permissions"
        public static func title(_ permission: Permission) -> String {
            switch permission {
            case .screenCapture: "Screen Recording"
            case .accessibility: "Accessibility"
            case .inputControl: "Input"
            case .microphone: "Microphone"
            }
        }
        public static func detail(_ permission: Permission) -> String {
            switch permission {
            case .screenCapture: "To see what is on your screen while it works."
            case .accessibility: "To click and type, and to notice Escape pressed twice."
            case .inputControl: "To click and type."
            case .microphone: "Only if you want to speak instead of typing."
            }
        }
        public static let granted = "Allowed"
        public static let unavailable = "Unavailable"
        public static let allow = "Allow"
        /// Not "Settings", which FreeSky has as well.
        public static let openSettings = "Open System Settings"
        // Beside System Settings, where macOS has two lists for Screen Recording. The second is only for sound.
        public static let guide = "Switch on FreeSky in the list"
        public static func guideDetail(_ permission: Permission) -> String {
            permission == .screenCapture
                ? "Not there? Drag this icon into the first list." : "Not there? Drag this icon into the list."
        }
        public static let tile = "FreeSky, to drag into the list"
        public static let guideWithoutPointer = "Or press the plus button below the list and choose FreeSky."
        public static func allowed(_ permission: Permission) -> String { "\(title(permission)) is allowed" }
        public static let back = "Back to FreeSky"
        public static let closeGuide = "Close"
    }

    public enum FirstRun {
        public static let windowTitle = "Set up FreeSky"
        public static let aiHeading = "Connect an AI"
        public static let aiSubtitle = "FreeSky works with the AI you already have."
        public static let aiDoneHeading = "Your AI is connected"
        public static let aiDoneSubtitle = "You can go on, or connect another."
        public static let permissionsHeading = "Let FreeSky see and work"
        public static let permissionsSubtitle = "The microphone is up to you. The other two it needs."
        public static let doneHeading = "Everything is set up"
        public static func doneSubtitle(_ shortcut: String?) -> String {
            "Press Start, then type or say what you want. Later, \(shortcut ?? "the icon in the menu bar") opens FreeSky."
        }
        public static let almostHeading = "Almost set up"
        public static let almostSubtitle = "FreeSky cannot do anything yet without this. You can also see to it later."
        public static let noAI = "No AI is connected"
        public static func notAllowed(_ permission: String) -> String { "\(permission) is not allowed yet" }
        public static let examplesHeading = "What you can ask for"
        public static let examples = ["Show me what is on my screen", "Open Calculator and work out 18% of 240", "Show me where I can change the wallpaper"]
        /// Closes the setup and opens the bar.
        public static let start = "Start"
        public static let back = "Back"
        public static let next = "Continue"
        public static let skip = "Skip for Now"
        /// In pieces, as two of them are links.
        public static let terms = (
            before: "By using FreeSky you accept the ", terms: "terms of use", between: ". The ", privacy: "privacy policy",
            after: " says what leaves your computer."
        )
        public static func step(_ number: Int, of all: Int) -> String { "Step \(number) of \(all)" }
    }
}
