//! All user-visible strings in one place so they can be translated later.
//!
//! Style rule: plain, short, specific. No exclamation marks, no "Oops", no emoji.

use std::{path::Path, time::Duration};

use freesky_api::{
    Risk,
    config::{ActionSpeed, Decision, UsageLevel, WorkingAnimation},
    model::Purpose,
    platform::{Permission, PermissionStatus},
    protocol::Hearing,
    speech::{OnDevice, SetupFault},
    telemetry::{self, ActionKind, Held, Incident, IncidentKind, Minute, Part, ProcessUse, Signal, Timed, Who},
};
use freesky_update::{Fault, Status};

pub const APP_NAME: &str = "FreeSky";
pub const APP_ID: &str = "dev.freesky.FreeSky";

// CLI
pub const CLI_HELP: &str = "\
Usage: freesky [OPTIONS] [COMMAND]

Commands:
  toggle         Show or hide the floating bar
  stop           Stop the running task
  mute           Turn the microphone off, or on again, while the bar is open
  ask <TEXT>     Open the bar and run an instruction
  settings       Open settings
  update         Look for a new version, and use it

Options:
  --demo         Run with the built-in scripted demo core
  --background   Start in the background without showing the bar
  -h, --help     Show this help text
  -V, --version  Show the version
";
pub const CLI_NOT_RUNNING: &str = "FreeSky is not running.";
pub const CLI_BAR_CLOSED: &str = "The bar is closed, so FreeSky does not listen. Run \"freesky toggle\" to open it.";
pub const CLI_ASK_MISSING_TEXT: &str = "Provide an instruction after ask, for example: freesky ask \"Open Files\"";
pub const CLI_UNKNOWN_COMMAND: &str = "Unknown command. Run freesky --help for usage.";

// Panel header & controls
pub const HINT_IDLE: &str = "Ask FreeSky";
pub const HINT_TALK: &str = "Talk or type";
/// While it works or asks, and the microphone is off.
pub const HINT_TYPE: &str = "Type a correction";
pub const HINT_PAUSED: &str = "Paused";
pub const RETURN_SENDS: &str = "Return sends the correction";
pub const HINT_SPEECH: &str = "Listening";
pub const HINT_UNDERSTANDING: &str = "One moment";
pub const STATUS_WORKING: &str = "Working";

pub const BTN_STOP: &str = "Stop";
pub const BTN_RESUME: &str = "Resume";
pub const BTN_SEND: &str = "Send";
pub const BTN_MINIMISE: &str = "Minimise";
pub const BTN_MENU: &str = "Menu";
pub const BTN_DISMISS: &str = "Dismiss";
pub const BTN_CLOSE_NOTE: &str = "Close note";

pub const A11Y_PANEL_WINDOW: &str = "FreeSky command bar";
pub const A11Y_INPUT_FIELD: &str = "Instruction input";
pub const A11Y_MIC_START: &str = "Turn the microphone on";
pub const A11Y_MIC_STOP: &str = "Mute the microphone";
pub fn hearing(hearing: Hearing) -> &'static str {
    match hearing {
        Hearing::Nothing => "The microphone is on",
        Hearing::Speech => "FreeSky hears you",
        Hearing::Understanding => "FreeSky has heard you out",
    }
}
pub const A11Y_SEND: &str = "Send instruction";
pub const A11Y_STOP: &str = "Stop the running task";
pub const A11Y_RESUME: &str = "Resume the paused task";
pub const A11Y_MINIMISE: &str = "Hide FreeSky";
pub const A11Y_CAPTURE_PILL: &str = "Capture status indicator";
pub const A11Y_CAPTURE_STOP: &str = "Stop capture and active task";

pub const SPEAKER_USER: &str = "You";
pub const SPEAKER_AGENT: &str = "FreeSky";

pub const MENU_SHOW: &str = "Show FreeSky";
pub const MENU_HIDE: &str = "Hide FreeSky";
pub const MENU_STOP: &str = "Stop session";
pub const MENU_LAST_ANSWER: &str = "Show last answer";
pub const MENU_COPY_ANSWER: &str = "Copy last answer";
pub const MENU_LAST_TASK: &str = "Last task";
pub const TASK_ENDED_EARLY: &str = "It ended before it was done.";
pub fn step_failed(step: &str) -> String {
    format!("{step} (failed)")
}
pub fn step_refused(step: &str) -> String {
    format!("{step} (not allowed)")
}
pub fn step_interrupted(step: &str) -> String {
    format!("{step} (interrupted)")
}
pub const FINISHED: &str = "FreeSky has finished";
pub const MENU_SETTINGS: &str = "Settings";
pub const MENU_FIRST_RUN: &str = "First-run setup";
pub const MENU_CHECK_UPDATES: &str = "Check for updates";
pub const MENU_RESTART: &str = "Restart to update";
pub const RESTART_QUESTION: &str = "FreeSky is working. Restart now?";
pub const RESTART: &str = "Restart";
pub const RESTART_LATER: &str = "Later";

/// Beside the icon in the tray.
pub fn tray_ready(version: &str) -> String {
    format!("{APP_NAME}, {version} is ready")
}
pub const MENU_QUIT: &str = "Quit";

pub const GNOME_OVERLAY_NOTICE: &str =
    "On GNOME, on-screen overlays are unavailable. Agent notes are shown here instead.";

// Capture indicator
pub const CAPTURING_SCREEN: &str = "Screen shared";
pub const CAPTURING_MIC: &str = "Microphone on";
pub const CAPTURING_BOTH: &str = "Screen and microphone";
pub const NOT_CAPTURING: &str = "Nothing is recorded";

// Confirmation card
pub const CANVAS_TITLE: &str = "FreeSky canvas";
pub const CANVAS_CLOSE: &str = "Close";
pub const CANVAS_COPY: &str = "Copy";
pub const CANVAS_COPIED: &str = "Copied";

pub const CONFIRM_TITLE: &str = "Approval required";
pub const CONFIRM_DENY: &str = "Don't Allow";
pub const CONFIRM_ALLOW_ONCE: &str = "Allow Once";
pub const CONFIRM_BY_KEYS: &str = "Tab goes to the other button, Return presses it.";
pub const CONFIRM_BY_VOICE: &str = "Say yes or no, or choose here.";
pub const A11Y_CONFIRM_WINDOW: &str = "Action approval request";

pub fn risk_title(risk: Risk) -> &'static str {
    match risk {
        Risk::Observe => "Look",
        Risk::Navigate => "Navigate",
        Risk::Edit => "Edit",
        Risk::Communicate => "Send",
        Risk::Agree => "Agree",
        Risk::Delete => "Delete",
        Risk::Purchase => "Buy",
        Risk::Credential => "Passwords",
        Risk::Security => "Security settings",
        Risk::Privileged => "Administrator",
    }
}

pub fn risk_explanation(risk: Risk) -> &'static str {
    match risk {
        Risk::Observe => "Counts as reading the screen. You decide this in Settings, Safety.",
        Risk::Navigate => "Counts as navigating windows. You decide this in Settings, Safety.",
        Risk::Edit => "Counts as editing content. You decide this in Settings, Safety.",
        Risk::Communicate => "Counts as sending or posting. You decide this in Settings, Safety.",
        Risk::Agree => "Counts as agreeing in your name. You decide this in Settings, Safety.",
        Risk::Delete => "Counts as deleting. You decide this in Settings, Safety.",
        Risk::Purchase => "Counts as buying or committing money. You decide this in Settings, Safety.",
        Risk::Credential => "Counts as passwords or payment details. You decide this in Settings, Safety.",
        Risk::Security => "Counts as security settings or permissions. You decide this in Settings, Safety.",
        Risk::Privileged => "Counts as administrator commands. You decide this in Settings, Safety.",
    }
}

// Settings window
pub const SETTINGS_TITLE: &str = "FreeSky Settings";
pub const SETTINGS_SHORT: &str = "Settings";
pub const SETTINGS_LOCKED: &str = "Some of this cannot be changed while FreeSky is working.";
pub const SETTINGS_STOP: &str = "Stop";
pub const SETTINGS_SEARCH: &str = "Search the settings";
pub const SETTINGS_NOTHING_FOUND: &str = "Nothing of that name.";
pub const NAV_AI: &str = "AI";
pub const NAV_GENERAL: &str = "General";
pub const NAV_CONTROL: &str = "Tasks";
pub const NAV_VOICE: &str = "Voice";
pub const NAV_MEMORY: &str = "Memory";
pub const NAV_PRIVACY: &str = "Privacy";
pub const NAV_SAFETY: &str = "Safety";
pub const NAV_INSTRUCTIONS: &str = "Instructions";
pub const NAV_LAB: &str = "Lab";

// Lab
pub const LAB_ABOUT: &str = "Things that are still being tried out. They may change or go away.";
pub const LAB_INSIDE: &str = "Work inside apps";
pub const LAB_INSIDE_SUB: &str = "FreeSky can do a task inside one app, behind your windows, while you go on working. It \
    decides when that fits and can always use the whole computer.";
pub const LAB_INSIDE_HOW: &str = "This works in your own browser if it is Chrome, Chromium or a relative of theirs. Open \
    chrome://inspect/#remote-debugging there once and allow remote debugging. Each time FreeSky connects, the browser asks \
    you. GNOME and KDE Plasma also ask you to share the browser's window. On Sway it works in most other apps too.";
pub const LAB_TEXT_FIRST: &str = "Read the screen as text";
pub const LAB_TEXT_FIRST_SUB: &str = "FreeSky reads visible windows as text before taking screenshots. It still takes \
    a screenshot when an app does not describe what is on screen. Faster and cheaper on most tasks.";

pub fn status_inside(app: &str) -> String {
    format!("Working in {app}")
}

pub fn status_waiting(app: &str) -> String {
    format!("Waiting for {app}")
}

/// What the picture beside a question shows, for those who cannot see it.
pub const INSIDE_PICTURE: &str = "The window it is about";

// Settings -> General
pub const ANIMATION: &str = "While it works";
pub const ANIMATION_ABOUT: &str = "Moves above the bar for as long as FreeSky works.";

pub const UPDATES: &str = "Updates";
pub const UPDATES_NOTES: &str = "What's New";
pub const UPDATES_CHECK: &str = "Check Now";
pub const UPDATES_RESTART: &str = "Restart Now";
pub const UPDATES_AUTOMATIC: &str = "Update automatically";
pub const UPDATES_AUTOMATIC_SUB: &str =
    "FreeSky gets new versions by itself and puts them in place when you are not using it.";
pub const UPDATES_VERSIONS: &str = "Versions";
/// In the order of [`UpdateChannel`].
pub const UPDATES_CHANNELS: [&str; 2] = ["Stable", "Nightly, may have faults"];
pub const NOT_OURS: &str = "This is a build of your own. It does not update itself.";
pub const PACKAGED: &str = "This FreeSky came as a package. It is updated together with your system.";

// What the makers of FreeSky have written about it
pub const TERMS_PAGE: &str = "https://freesky.dev/terms/";
pub const PRIVACY_PAGE: &str = "https://freesky.dev/privacy/";
pub const SOURCE_PAGE: &str = "https://github.com/stefanodecillis/freesky";
pub const ABOUT: &str = "About";
/// What they are called, and where they are.
pub const ABOUT_PAGES: [(&str, &str); 3] = [
    ("Terms of use", TERMS_PAGE),
    ("Privacy policy", PRIVACY_PAGE),
    ("Source code on GitHub (MIT licence)", SOURCE_PAGE),
];

/// In the first setup, with links in it.
pub fn terms_apply() -> String {
    format!(
        "By using FreeSky you accept the <a href=\"{TERMS_PAGE}\">terms of use</a>. The \
         <a href=\"{PRIVACY_PAGE}\">privacy policy</a> says what leaves your computer."
    )
}

pub fn app_version(version: &str) -> String {
    format!("{APP_NAME} {version}")
}

pub fn downloading(version: &str) -> String {
    format!("Downloading {version}")
}

pub fn does_not_start(version: &str, running: &str) -> String {
    format!("{version} does not start on this computer, so FreeSky stays at {running}.")
}

pub fn restart_failed(why: &str) -> String {
    format!("FreeSky could not start again: {why}. Start it from the applications menu.")
}

pub fn updates_unavailable(why: &str) -> String {
    format!("FreeSky cannot look for new versions: {why}.")
}

pub fn settings_unreadable(file: &Path, why: &str) -> String {
    format!("The settings in {} could not be read: {why}. Correct or remove the file, then try again.", file.display())
}

fn ago(since: Duration) -> String {
    let many = |count: u64, what: &str| format!("{count} {what}{} ago", if count == 1 { "" } else { "s" });
    match since.as_secs() / 60 {
        0 => "just now".into(),
        minutes @ 1..60 => many(minutes, "minute"),
        minutes @ 60..2880 => many(minutes / 60, "hour"),
        minutes => many(minutes / 1440, "day"),
    }
}

fn starts_next(version: &str) -> String {
    format!("{version} is ready. FreeSky begins with it the next time it starts.")
}

fn update_fault(why: &Fault, running: &str) -> String {
    match why {
        Fault::Unreachable | Fault::NothingThere => "New versions cannot be reached at the moment.".into(),
        Fault::Signature => "The update could not be verified, so it was not installed.".into(),
        Fault::Unreadable => {
            "This FreeSky is too old to update itself. Install the new version from freesky.dev.".into()
        }
        Fault::NoBuild => "There is no new version for this kind of processor.".into(),
        Fault::Damaged => "The new version arrived damaged, so it was not installed.".into(),
        Fault::NoRoom { needed } => {
            let needed = needed.div_ceil(1_000_000);
            format!("There is not enough room on this computer. Free {needed} MB, then try again.")
        }
        Fault::NotPlaced => "The new version could not be installed.".into(),
        Fault::DoesNotStart { version } => does_not_start(version, running),
    }
}

/// `automatic`: nobody has to do anything.
pub fn update_status(status: &Status, running: &str, packaged: bool, automatic: bool) -> String {
    match status {
        Status::NotOurs if packaged => PACKAGED.into(),
        Status::NotOurs => NOT_OURS.into(),
        Status::UpToDate { checked: None } => "Not checked yet".into(),
        // If the clock was set back, it was a moment ago.
        Status::UpToDate { checked: Some(at) } => {
            format!("Up to date, checked {}", ago(at.elapsed().unwrap_or_default()))
        }
        Status::Checking => "Looking for a new version".into(),
        Status::Downloading { version, waiting: true, .. } => {
            format!("The download of {version} is interrupted. It continues when the connection is back.")
        }
        Status::Downloading { version, .. } => downloading(version),
        Status::Ready { version, .. } if automatic => {
            format!("{version} is ready. It is put in place when you are not using FreeSky.")
        }
        Status::Ready { version, .. } => starts_next(version),
        Status::Failed { why } => update_fault(why, running),
    }
}

/// What FreeSky does with a new version that `freesky update` has brought.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    RestartsNow,
    /// Somebody is using it. `automatic` as in [`update_status`].
    Waits {
        automatic: bool,
    },
    /// It does not run at all.
    StartsLater,
}

/// What `freesky update` says in the end, and whether that is good news.
pub fn update_in_terminal(status: &Status, packaged: bool, then: Then) -> (String, bool) {
    let running = crate::updates::version();
    let says = |automatic| update_status(status, &running, packaged, automatic);
    match (status, then) {
        (Status::UpToDate { .. }, _) => (format!("{} is up to date.", app_version(&running)), true),
        (Status::Ready { version, .. }, Then::RestartsNow) => {
            (format!("{version} is ready. FreeSky restarts now."), true)
        }
        (Status::Ready { version, .. }, Then::StartsLater) => (starts_next(version), true),
        (Status::Ready { .. }, Then::Waits { automatic }) => (says(automatic), true),
        _ => (says(false), false),
    }
}

pub fn animation_name(animation: WorkingAnimation) -> &'static str {
    match animation {
        WorkingAnimation::Cloud => "Cloud",
        WorkingAnimation::Globe => "Globe",
        WorkingAnimation::Crystal => "Crystal",
        WorkingAnimation::Eye => "Eye",
        WorkingAnimation::Orb => "Orb",
    }
}

// Settings -> AI
pub const AI_MODELS: &str = "Models";
pub const AI_CONNECTED: &str = "Connected";
pub const AI_CONNECT: &str = "Connect";
pub const NONE: &str = "None";
pub const NOT_CHOSEN: &str = "Not chosen yet";
pub const OTHER_MODEL: &str = "Other…";
pub const OTHER_MODEL_TITLE: &str = "Another model";
pub const OTHER_MODEL_ABOUT: &str = "Enter its name as the provider writes it.";
pub const OTHER_MODEL_NAME: &str = "Name of the model";
pub const OTHER_MODEL_PROVIDER: &str = "From";
pub const OTHER_MODEL_USE: &str = "Use";
pub const TEST: &str = "Test";
pub const TESTING: &str = "Testing…";

pub const SERVICE_CHATGPT: &str = "Quickest, if you have a plan. Sign in with your browser.";
pub const SERVICE_CLAUDE: &str = "Needs an API key. Anthropic does not let other apps use a Claude subscription.";
pub const SERVICE_GEMINI: &str = "Needs an API key. Google does not let other apps use a Gemini subscription.";
pub const SERVICE_OPENAI: &str = "Needs an API key. You pay for what you use.";
pub const SERVICE_OPENROUTER: &str = "Models of many makers. Sign in with your browser.";
pub const SERVICE_SERVER: &str = "For example LiteLLM or vLLM.";
pub const OWN_SERVER: &str = "Your own server";
pub const A_SERVER: &str = "a server";
pub const CONNECT: &str = "Connect";
pub const CONTINUE_WITH_CHATGPT: &str = "Continue with ChatGPT";
pub const SIGN_IN: &str = "Sign In";
pub const NEW_KEY: &str = "New Key";
/// Where there is none.
pub const ENTER_KEY: &str = "Enter Key";
pub const TRY_AGAIN: &str = "Try Again";
pub const DISCONNECT: &str = "Disconnect";
pub const DISCONNECT_ABOUT: &str =
    "FreeSky forgets its key or sign-in. Whatever uses one of its models needs another one then.";
pub const CANCEL: &str = "Cancel";

pub const CHATGPT_PLAN: &str = "ChatGPT plan";
pub const API_KEY: &str = "API key";
pub const ON_THIS_COMPUTER: &str = "On this computer";

pub const ADDRESS: &str = "Address";
pub const KEY_IF_NEEDED: &str = "Key, if it needs one";
pub const SERVER_ABOUT: &str = "The address is enough, such as my-server:8080.";
pub const GET_KEY: &str = "Get an API key";
pub const KEY_STAYS: &str = "The key stays in your keyring.";
pub const CONNECTING: &str = "Connecting…";
pub const CHECKING: &str = "Checking whether it works…";
pub const IN_THE_BROWSER: &str = "Continue in your browser. FreeSky waits here until you are done.";
/// What the browser shows never reaches us when it is an error.
pub fn browser_help(service: &str) -> &'static str {
    match service {
        freesky_providers::CHATGPT => {
            "Does the page show an error, or is it gone? Try again, or sign in with another account. A work or \
             school account may need its administrator to allow FreeSky first."
        }
        _ => "Does the page show an error, or is it gone? Try again.",
    }
}
pub const COPY_LINK: &str = "Copy Link";
pub const NO_BROWSER: &str = "The browser did not open. Copy the link and open it yourself.";

pub fn purpose_title(purpose: Purpose) -> &'static str {
    match purpose {
        Purpose::Tasks => "Tasks",
        Purpose::Listening => "Listening",
        Purpose::Voice => "Voice",
    }
}

pub fn purpose_about(purpose: Purpose) -> &'static str {
    match purpose {
        Purpose::Tasks => "Sees the screen and acts",
        Purpose::Listening => "Writes down what you say",
        Purpose::Voice => "Speaks with you",
    }
}

pub const LISTENING_NOT_CONNECTED: &str = "You can type your tasks. To speak them, also connect Gemini or OpenAI";
pub const LISTENING_NOT_CHOSEN: &str = "You can type your tasks. To speak them, choose a model here";

/// Nothing is chosen here, but the microphone has a listener all the same.
pub const VOICE_LISTENS: &str = "The voice model hears you, as nothing is chosen here";
pub const THIS_COMPUTER: &str = "This computer";
pub const SET_UP: &str = "Set Up";
pub const GETTING_READY: &str = "Getting ready to listen";
pub const CAN_LISTEN: &str = "FreeSky can listen now";
pub const TURN_ON: &str = "Turn on the microphone and speak.";
pub const NOBODY_LISTENS: &str = "Nothing is set up to listen to you.";
pub const NO_SETUP: &str = "Listening could not be set up.";
pub const TYPE_MEANWHILE: &str = "You can type meanwhile.";
pub const CONTINUES_BY_ITSELF: &str = "It continues when the connection is back. You can type meanwhile.";
pub const REMOVE: &str = "Remove";
pub const REMOVE_DOWNLOAD: &str = "Remove the download?";
pub const REMOVE_DOWNLOAD_ABOUT: &str = "To listen on this computer again, FreeSky has to fetch it again.";

fn megabytes(bytes: u64) -> u64 {
    (bytes + 500_000) / 1_000_000
}

pub fn done_of(done: u64, bytes: u64) -> String {
    format!("{} of {} MB", megabytes(done), megabytes(bytes))
}

/// For whoever has nothing that listens. `or_choose`: there are models for it, too.
pub fn listen_here(setup: OnDevice, or_choose: bool) -> String {
    let what = match setup {
        OnDevice::Ready { .. } | OnDevice::Unsupported => ".".into(),
        OnDevice::Absent { bytes } | OnDevice::Downloading { bytes, .. } | OnDevice::Failed { bytes, .. } => format!(
            ". It is free, needs one download of {} MB, and understands English, Italian, French, German, Spanish, \
             Portuguese and Japanese.",
            megabytes(bytes)
        ),
    };
    let or = if or_choose { " Or choose a model here." } else { "" };
    format!("You can type your tasks. To speak them, let this computer listen{what}{or}")
}

/// The same below the bar.
pub fn could_listen(setup: OnDevice) -> String {
    match setup {
        OnDevice::Absent { bytes } | OnDevice::Downloading { bytes, .. } | OnDevice::Failed { bytes, .. } => {
            format!("This computer can do it, with one download of {} MB.", megabytes(bytes))
        }
        OnDevice::Ready { .. } | OnDevice::Unsupported => "This computer can do it.".into(),
    }
}

/// How far it is, once it is chosen. `stands_in`: a voice model hears the user first.
pub fn listens_here(setup: OnDevice, stands_in: bool) -> String {
    match setup {
        OnDevice::Unsupported | OnDevice::Absent { .. } | OnDevice::Downloading { done: 0, waiting: false, .. } => {
            format!("{GETTING_READY}. You can go on meanwhile.")
        }
        OnDevice::Downloading { done: 0, .. } => "There is no connection. The download begins when it is back.".into(),
        OnDevice::Downloading { done, bytes, waiting: false } => {
            format!("{GETTING_READY}: {}. You can go on meanwhile.", done_of(done, bytes))
        }
        OnDevice::Downloading { done, bytes, waiting: true } => {
            let done = done_of(done, bytes);
            format!("The download is interrupted at {done}. It continues when the connection is back.")
        }
        OnDevice::Ready { .. } if stands_in => "Steps in when the voice model cannot listen".into(),
        OnDevice::Ready { .. } => "Writes down what you say, on this computer. The recording does not leave it.".into(),
        OnDevice::Failed { why, needed, .. } => match why {
            SetupFault::NoRoom => {
                let needed = needed.div_ceil(1_000_000);
                format!("There is not enough room on this computer. Free {needed} MB, then try again.")
            }
            SetupFault::Disk => "FreeSky could not save the download on this computer.".into(),
            SetupFault::Damaged => {
                "The download arrived damaged. Try again, or connect Gemini or OpenAI to speak.".into()
            }
            SetupFault::Gone => {
                "The download is not available any more. Update FreeSky, or connect Gemini or OpenAI to speak.".into()
            }
        },
    }
}

pub fn getting_ready(done: u64, bytes: u64) -> String {
    match done * 100 / bytes.max(1) {
        0 => format!("{GETTING_READY}."),
        percent => format!("{GETTING_READY}: {percent} %."),
    }
}

pub fn here_connected(bytes: u64) -> String {
    format!("Listens to you, {} MB", megabytes(bytes))
}

/// Several rows have the same button, and a screen reader reads only the button.
pub fn button_of(button: &str, row: &str) -> String {
    format!("{button}: {row}")
}

pub fn model_of(model: &str, provider: &str) -> String {
    format!("{model} · {provider}")
}

pub fn key_from(variable: &str) -> String {
    format!("API key from {variable}")
}

pub fn asking_for_models(kind: &str) -> String {
    format!("{kind}. Asking for its models…")
}

pub fn test_passed(latency_ms: u32) -> String {
    match latency_ms {
        0..1000 => format!("It works, and answered in {latency_ms} ms."),
        _ => format!("It works, and answered in {:.1} s.", f64::from(latency_ms) / 1000.0),
    }
}

pub fn connect_title(name: &str) -> String {
    format!("Connect {name}")
}

pub fn disconnect_title(name: &str) -> String {
    format!("Disconnect {name}?")
}

// Settings -> Control
pub const CONTROL_GROUP: &str = "Speed and steps";
pub const CONTROL_ACTION_SPEED: &str = "Speed";
pub const CONTROL_ACTION_SPEED_SUB: &str = "How fast it moves and clicks";
pub const CONTROL_MODEL_SPEED: &str = "Quick answers from the model";
pub const CONTROL_MODEL_SPEED_SUB: &str =
    "It thinks less, and a faster tier is used where there is one. That can cost more";
pub const CONTROL_KEEP_FOCUS: &str = "Keep the keyboard in the bar";
pub const CONTROL_KEEP_FOCUS_SUB: &str =
    "Type corrections while the agent works. It then has to click into a field before it can type.";
pub const CONTROL_RESUME_AFTER: &str = "When you take over";
pub const CONTROL_RESUME_AFTER_SUB: &str =
    "FreeSky shares your pointer, so it pauses while you use the mouse or keyboard";
pub const CONTROL_LONG_TASKS: &str = "Long tasks";
pub const CONTROL_LONG_TASKS_SUB: &str = "Work on without stopping at the limit below, and keep the computer awake and unlocked meanwhile. Uses more of your model's limit. FreeSky still asks after 1,000 steps.";
pub const LONG_TASK_RUNS: &str = "FreeSky is working on a long task";
pub const CONTROL_MAX_TURNS: &str = "Most steps";
pub const CONTROL_MAX_TURNS_SUB: &str = "After that it asks whether to go on";
pub const RESUME_MANUAL: &str = "Wait for Resume";

pub fn resume_after_seconds(secs: u32) -> String {
    format!("Go on after {secs} seconds")
}

pub fn action_speed_label(speed: ActionSpeed) -> &'static str {
    match speed {
        ActionSpeed::Deliberate => "Slow",
        ActionSpeed::Balanced => "Normal",
        ActionSpeed::Fast => "Fast",
    }
}

// Settings -> Voice
pub const VOICE_GROUP: &str = "Speaking";
pub const VOICE_LISTEN_ON_OPEN: &str = "Listen when the bar opens";
pub const VOICE_LISTEN_ON_OPEN_SUB: &str = "Turns the microphone on each time you open FreeSky";
pub const VOICE_SPEAK_REPLIES: &str = "Speak replies aloud";
pub const VOICE_SPEAK_REPLIES_SUB: &str = "Off: FreeSky only listens, and what you wanted to know appears on the screen. On: the voice \
    model tells you answers and asks you questions, and you can answer and approve by voice";
pub const VOICE_NAME: &str = "Voice";
pub const VOICE_USUAL: &str = "Default";

/// "Marin" from "marin".
pub fn capital(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map(|first| first.to_uppercase().collect::<String>() + letters.as_str()).unwrap_or_default()
}

// Settings -> Privacy
pub const PRIVACY_EXCLUDED_GROUP: &str = "Apps FreeSky never sees";
pub const PRIVACY_EXCLUDED_DESC_BLANK: &str = "They are left out of what it sees, and it never types into them.";
pub const PRIVACY_EXCLUDED_DESC_PAUSE: &str =
    "It never types into them. On this desktop it sees nothing at all while one of them is in front.";
pub const PRIVACY_ADD_APP: &str = "Add App…";
pub const PRIVACY_CHOOSE: &str = "Add App";
pub const PRIVACY_SEARCH: &str = "Search";
pub const PRIVACY_NOTHING_FOUND: &str = "No app of that name. An application ID works too.";
pub fn privacy_add(id: &str) -> String {
    format!("Add {id}")
}
pub const PRIVACY_REMOVE_APP: &str = "Remove";

pub const USAGE_GROUP: &str = "Usage data";
pub const USAGE_ABOUT: &str = "Helps to make FreeSky better. Only numbers, words from a fixed list and the names of \
    public models: never what you say, type or see, nor the name of an app, a file, a server or a person.";
pub const USAGE_ROW: &str = "Share usage data";
pub const SET_BY_ENVIRONMENT: &str = "Set by the environment FreeSky was started in";

pub fn usage_level(level: UsageLevel) -> &'static str {
    match level {
        UsageLevel::Off => "Off",
        UsageLevel::Minimal => "Minimal",
        UsageLevel::Full => "Full",
    }
}

pub fn usage_level_about(level: UsageLevel) -> &'static str {
    match level {
        UsageLevel::Off => "Nothing is sent",
        UsageLevel::Minimal => "How tasks end, with which model, and how fast it answers",
        UsageLevel::Full => {
            "Also what FreeSky costs your computer, where the time goes and what goes wrong, linked by a random number"
        }
    }
}

// Settings -> Diagnostics
pub const NAV_DIAGNOSTICS: &str = "Diagnostics";
pub const DIAGNOSTICS_NOW: &str = "Right now";
pub const DIAGNOSTICS_NOW_ABOUT: &str = "In percent of one processor. The parts of the system that work for FreeSky work for \
    every other app as well, so compare before and after.";
pub const DIAGNOSTICS_HOUR: &str = "The last hour";
pub const DIAGNOSTICS_HOUR_AGO: &str = "60 minutes ago";
pub const DIAGNOSTICS_THIS_MINUTE: &str = "Now";
pub const DIAGNOSTICS_FIRST_MINUTE: &str = "The first minute is not over yet";
pub const DIAGNOSTICS_TIMINGS: &str = "Where the time goes";
pub const DIAGNOSTICS_TIMINGS_ABOUT: &str = "On average, since FreeSky was started.";
pub const DIAGNOSTICS_NO_TIMINGS: &str = "Nothing yet. Give FreeSky a task";
pub const DIAGNOSTICS_INCIDENTS: &str = "What went wrong";
pub const DIAGNOSTICS_NO_INCIDENTS: &str = "Nothing since FreeSky was started";
pub const UNKNOWN: &str = "–";

pub fn who(who: Who) -> &'static str {
    match who {
        Who::FreeSky => "FreeSky",
        Who::WindowServer => "Window server",
        Who::AudioServer => "Sound",
        Who::ScreenCapture => "Screen recording",
        Who::Accessibility => "Accessibility",
    }
}

pub fn who_about(process: &ProcessUse) -> String {
    let does = match process.who {
        Who::FreeSky => None,
        Who::WindowServer => Some("Draws the screen"),
        Who::AudioServer => Some("Plays and records"),
        Who::ScreenCapture => Some("Takes the pictures"),
        Who::Accessibility => Some("Says what controls there are"),
    };
    let hour = process.average.zip(process.peak);
    let hour = hour.map(|(average, peak)| format!("Last hour: {}, at most {}", share(average), share(peak)));
    does.map(String::from).into_iter().chain(hour).collect::<Vec<_>>().join(". ")
}

/// Of one processor.
pub fn share(share: f32) -> String {
    match share * 100.0 {
        percent if percent < 0.05 => "0%".into(),
        percent if percent < 9.95 => format!("{percent:.1}%").replace(".0%", "%"),
        percent => format!("{percent:.0}%"),
    }
}

pub fn memory(bytes: u64) -> String {
    match bytes >> 20 {
        megabytes if megabytes < 1024 => format!("{megabytes} MB"),
        megabytes => format!("{:.1} GB", megabytes as f64 / 1024.0),
    }
}

pub fn time(ms: u32) -> String {
    match ms {
        0..1000 => format!("{ms} ms"),
        1000..60_000 => format!("{:.1} s", f64::from(ms) / 1000.0),
        _ => format!("{} min {} s", ms / 60_000, ms / 1000 % 60),
    }
}

pub fn at_most(ms: u32) -> String {
    format!("{} at most", time(ms))
}

pub fn timed(what: Timed) -> &'static str {
    match what {
        Timed::Task => "A task",
        Timed::Look => "Looking at the screen",
        Timed::Model => "The model's answer",
        Timed::Action => "An action",
        Timed::MicrophoneStart => "Starting the microphone",
        Timed::Transcription => "Writing down what you say",
    }
}

pub fn times(count: u32, failed: u32) -> String {
    let times = if count == 1 { "Once".into() } else { format!("{count} times") };
    if failed == 0 { times } else { format!("{times}, {failed} failed") }
}

pub fn minute(minute: &Minute, ago: usize) -> String {
    let when = match ago {
        0 => "The last minute".to_string(),
        1 => "A minute ago".into(),
        ago => format!("{ago} minutes ago"),
    };
    let line = |of: Who, value: Option<f32>| format!("{}: {}", who(of), value.map_or(UNKNOWN.into(), share));
    [when, line(Who::FreeSky, minute.freesky), line(Who::WindowServer, minute.window_server)].join("\n")
}

/// For whoever cannot see the lines.
pub fn chart(minutes: &[Minute]) -> String {
    let most = |of: fn(&Minute) -> Option<f32>| minutes.iter().filter_map(of).reduce(f32::max);
    let part = |of: Who, value: Option<f32>| format!("{} {}", who(of), value.map_or(UNKNOWN.into(), share));
    let (own, server) = (most(|minute| minute.freesky), most(|minute| minute.window_server));
    format!("At most in the last hour: {}, {}", part(Who::FreeSky, own), part(Who::WindowServer, server))
}

pub fn incident(incident: &Incident) -> String {
    match (incident.kind, incident.held, incident.part, incident.fault) {
        (IncidentKind::BusyWhileIdle, ..) => "FreeSky was busy with nothing to do".into(),
        (IncidentKind::HeldWhileIdle, Some(held), ..) => match held {
            Held::Screen => "The screen was still being recorded",
            Held::Microphone => "The microphone was still on",
            Held::VoiceProcessing => "Voice processing was still on",
        }
        .into(),
        (_, _, Some(part), Some(fault)) => format!("{}: {}", part_name(part), fault_name(fault)),
        _ => "Something went wrong".into(),
    }
}

fn part_name(part: Part) -> &'static str {
    match part {
        Part::Agent => "Task",
        Part::Screen => "Screen",
        Part::Microphone => "Microphone",
        Part::Speech => "Speech",
    }
}

fn fault_name(fault: telemetry::Fault) -> &'static str {
    use telemetry::Fault;
    match fault {
        Fault::KeyRejected => "the key was rejected",
        Fault::ModelMissing => "the model is not available",
        Fault::RateLimited => "too many requests",
        Fault::NoCredit => "the credit is used up",
        Fault::ProviderFailed => "the provider has failed",
        Fault::RequestRefused => "the provider refused the request",
        Fault::Network => "the provider could not be reached",
        Fault::UnexpectedAnswer => "the provider sent something unexpected",
        Fault::System => "it could not be used",
        Fault::Internal => "FreeSky has made a mistake",
    }
}

pub fn incident_about(incident: &Incident) -> String {
    let when = match incident.minutes_ago {
        0 => "just now".to_string(),
        1 => "a minute ago".into(),
        minutes @ 2..120 => format!("{minutes} minutes ago"),
        minutes => format!("{} hours ago", minutes / 60),
    };
    let count = incident.count;
    let mut about = if count == 1 { format!("Once, {when}") } else { format!("{count} times, the last {when}") };
    if incident.held == Some(Held::VoiceProcessing) {
        about += ". It makes other apps quiet";
    }
    if let (IncidentKind::BusyWhileIdle, Some(action)) = (incident.kind, incident.last_action) {
        about += match action {
            ActionKind::Move => ". Before that it had moved the pointer",
            ActionKind::Click => ". Before that it had clicked",
            ActionKind::Drag => ". Before that it had dragged something",
            ActionKind::Scroll => ". Before that it had scrolled",
            ActionKind::Type => ". Before that it had typed",
            ActionKind::Keys => ". Before that it had pressed keys",
            ActionKind::OpenApp => ". Before that it had opened an app",
            ActionKind::Wait | ActionKind::Draw => "",
        };
    }
    about
}

pub const MEASUREMENTS_GROUP: &str = "Your own measurements";
pub const MEASUREMENTS_ABOUT: &str = "All of this, in more detail and only for you. It contains nothing of what you say, \
    type or see.";
pub const MEASUREMENTS_KEEP: &str = "Keep on this computer";
pub const MEASUREMENTS_KEEP_SUB: &str = "The last days, in measurements.jsonl beside the settings. Off deletes it";
pub const RECEIVERS_GROUP: &str = "OpenTelemetry";
pub const RECEIVERS_ABOUT: &str =
    "Send it to a receiver of your own, such as Grafana. Leave a line empty to send nothing.";
pub const TOKEN: &str = "Access token, if your receivers want one";
pub const TOKEN_NEW: &str = "Another access token";
pub const TOKEN_KEPT: &str = "An access token is kept";
pub const TOKEN_KEPT_ABOUT: &str = "In your keyring, and sent to all three";
/// Below the receivers, for whoever needs it.
pub const TOKEN_ABOUT: &str = "Instead of a token, a whole header works too, such as X-Team: 7";
pub const TOKEN_REMOVE: &str = "Remove";
pub const TOKEN_ENVIRONMENT: &str = "Access token, set by the environment";
pub const RECEIVER_TEST: &str = "Test";
pub const RECEIVER_OFF: &str = "Off";
pub const RECEIVER_TESTING: &str = "Testing…";
pub const RECEIVER_CONNECTED: &str = "Connected";
pub const RECEIVER_FAILED: &str = "Failed";

pub fn signal(signal: Signal) -> &'static str {
    match signal {
        Signal::Traces => "Traces",
        Signal::Metrics => "Metrics",
        Signal::Logs => "Logs",
    }
}

pub fn receiver(of: Signal, is_overruled: bool) -> String {
    if is_overruled {
        return format!("{}, set by the environment", signal(of));
    }
    format!("{}, such as http://localhost:4318/v1/{}", signal(of), of.name())
}

// Settings -> Memory
pub const MEMORY_ENABLED: &str = "Remember what helps in later tasks";
pub const MEMORY_ENABLED_SUB: &str = "Few things only: which browser and profile you use for what, how you like things done, \
    your details for forms. FreeSky writes them down by itself when you mention or correct them";
pub const MEMORY_KNOWN: &str = "What FreeSky knows";
pub const MEMORY_KNOWN_ABOUT: &str =
    "It stays on this computer, and goes to your AI with every task while this is on. Do not write passwords here.";
pub const MEMORY_NOTHING: &str = "Nothing yet";
pub const MEMORY_NOTHING_SUB: &str = "Write something below, or tell FreeSky to remember it";
pub const MEMORY_LEARNED: &str = "Learned by FreeSky";
pub const MEMORY_WRITTEN: &str = "Written by you";
pub const MEMORY_ADD: &str = "New entry";
pub const MEMORY_ADD_ABOUT: &str = "For example: I use the profile Work for clients";
pub const MEMORY_CHANGE: &str = "Change";
pub const MEMORY_CHANGE_TITLE: &str = "Change this entry";
pub const MEMORY_SAVE: &str = "Save";
pub const MEMORY_THERE: &str = "The memory holds that already.";
pub const MEMORY_REMOVE: &str = "Remove";
pub const MEMORY_FORGET_ALL: &str = "Forget everything";
pub const MEMORY_FORGET: &str = "Forget";
/// Asks first.
pub const MEMORY_FORGET_ASKS: &str = "Forget…";
pub const MEMORY_FORGET_QUESTION: &str = "Forget everything?";
pub const MEMORY_FORGET_ABOUT: &str = "All entries are deleted. This cannot be undone.";

/// After something was taken away, for whoever did not mean to.
pub const UNDO: &str = "Undo";
pub fn removed(what: &str) -> String {
    format!("{what} is removed")
}
pub const MEMORY_REMOVED: &str = "The entry is removed";

// Settings -> Safety
pub const SAFETY_ABOUT: &str =
    "Automatic goes ahead with what you asked for in your own words, and asks about everything else.";
pub const SAFETY_ACTIONS_GROUP: &str = "Before it does something that counts";
/// What it is called, and what counts as it.
pub const SAFETY_COMMUNICATE: (&str, &str) = ("Send", "Emails, messages, invitations and posts");
pub const SAFETY_AGREE: (&str, &str) = ("Agree", "Accept terms, sign, or consent in your name");
pub const SAFETY_DELETE: (&str, &str) = ("Delete", "What cannot be brought back");
pub const SAFETY_PURCHASE: (&str, &str) = ("Buy", "Place orders, or transfer money");
pub const SAFETY_CREDENTIAL: (&str, &str) = ("Passwords", "Type into password fields, or show secrets");
pub const SAFETY_SECURITY: (&str, &str) =
    ("Security settings", "Change permissions, the firewall, or the security of an account");
pub const SAFETY_PRIVILEGED: (&str, &str) = ("Administrator", "Run commands or installers that need an administrator");
pub const SAFETY_UNKNOWN_TARGETS: &str = "Ask before unknown buttons";
pub const SAFETY_UNKNOWN_TARGETS_SUB: &str = "When an app does not say what a button is called";

pub fn decision_label(decision: Decision) -> &'static str {
    match decision {
        Decision::Deny => "Never",
        Decision::Confirm => "Always ask",
        Decision::Automatic => "Automatic",
        Decision::Allow => "Always allow",
    }
}

// Settings -> General, shortcuts
pub const SHORTCUTS_GROUP: &str = "Shortcuts";
pub const SHORTCUTS_TOGGLE: &str = "Open or close FreeSky";
pub const SHORTCUTS_STOP: &str = "Stop at once";
pub const SHORTCUTS_MUTE: &str = "Mute or unmute while the bar is open";
pub const SHORTCUTS_LAUNCH_AT_LOGIN: &str = "Open FreeSky at login";
pub const SHORTCUTS_LAUNCH_AT_LOGIN_SUB: &str = "It waits in the background, so that the shortcut opens it at once";
pub const SHORTCUTS_CHANGE: &str = "Change";
pub const SHORTCUTS_PRESS: &str = "Press the new keys. Escape keeps the old ones.";
pub const SHORTCUTS_NEEDS: &str = "Add Super, Ctrl or Alt to it. Press the new keys. Escape keeps the old ones.";
pub const SHORTCUTS_TAKEN: &str = "FreeSky uses these keys already. Press others.";
pub const SHORTCUTS_GNOME: &str = "GNOME keeps these keys for itself. Press others.";
pub const BAR_KEYS_GROUP: &str = "In the bar";
/// What can be pressed, and what it does.
pub const BAR_KEYS: [(&str, &str); 7] = [
    ("Enter", "Send"),
    ("Shift+Enter", "New line"),
    ("Ctrl+D", "Mute or unmute while you type"),
    ("Escape", "Take away an answer, then close the bar"),
    ("F6", "Read an answer with the keyboard"),
    ("Right click", "All options, and the last task"),
    ("Drop a file", "Write its path, for FreeSky to work with"),
];
pub const SHORTCUTS_WM_GROUP: &str = "Sway and Hyprland bindings";
pub const SHORTCUTS_WM_DESC: &str =
    "Tiling compositors manage global shortcuts in their config file. Add these lines to bind FreeSky.";
pub const SHORTCUTS_SWAY_TITLE: &str = "Sway (~/.config/sway/config)";
pub const SHORTCUTS_HYPRLAND_TITLE: &str = "Hyprland (~/.config/hypr/hyprland.conf)";
pub const SHORTCUTS_COPY: &str = "Copy";
pub const SHORTCUTS_COPIED: &str = "Copied";

// Settings -> Custom instructions
pub const INSTRUCTIONS_GROUP: &str = "Custom instructions";
pub const INSTRUCTIONS_DESC: &str =
    "Included with every task. Describe preferred applications, language, or things the agent should avoid.";
/// In the empty field.
pub const INSTRUCTIONS_EXAMPLE: &str = "Write dates as 31/12/2026. Use Firefox for everything private.";

// First run
pub const ONBOARDING_TITLE: &str = "Set up FreeSky";
pub const ONBOARDING_STEP_1_TITLE: &str = "Connect an AI";
pub const ONBOARDING_STEP_1_SUB: &str = "FreeSky works with one you already use. You can change this later.";
pub const ONBOARDING_STEP_1_DONE: &str = "Your AI is connected";
pub const ONBOARDING_STEP_1_DONE_SUB: &str = "You can go on, or connect another.";
pub const ONBOARDING_STEP_2_TITLE: &str = "Let FreeSky see and work";
pub const ONBOARDING_STEP_2_SUB: &str =
    "FreeSky needs permission to see the screen and send clicks or keystrokes. Your system will ask to confirm.";
pub const ONBOARDING_STEP_3_TITLE: &str = "Everything is set up";
pub const ONBOARDING_ALMOST: &str = "Almost set up";
pub const ONBOARDING_ALMOST_SUB: &str = "FreeSky cannot do anything yet without this. You can also see to it later.";
pub const ONBOARDING_NO_AI: &str = "No AI is connected";
pub const ONBOARDING_NOT_ALLOWED: &str = "Not allowed yet";
pub const ONBOARDING_BACK: &str = "Back";
pub const ONBOARDING_CONTINUE: &str = "Continue";
pub const ONBOARDING_SKIP: &str = "Skip for Now";
/// Closes the setup and opens the bar.
pub const ONBOARDING_START: &str = "Start";
pub const ONBOARDING_USAGE_ABOUT: &str = "Only numbers, words from a fixed list and the names of public models: never what you say, \
    type or see. You can change it at any time in the settings, under Privacy.";
pub const ONBOARDING_ALLOW: &str = "Allow";

/// Only to read, as on macOS.
pub const ONBOARDING_EXAMPLES_GROUP: &str = "What you can ask for";
pub const ONBOARDING_EXAMPLES: [&str; 3] = [
    "Show me what is on my screen",
    "Open Calculator and work out 18% of 240",
    "Show me where I can change the wallpaper",
];

/// "Super+Alt+Space" from "super+alt+space", as it stands in the settings.
pub fn keys(shortcut: &str) -> String {
    shortcut.split('+').map(capital).collect::<Vec<_>>().join("+").replace('_', " ")
}

/// What happens next. `by_hand`: this desktop takes shortcuts only from its own configuration.
pub fn onboarding_opens(shortcut: &str, by_hand: bool) -> String {
    let next = "Press Start, then type or say what you want.";
    let keys = keys(shortcut);
    match (keys.is_empty(), by_hand) {
        (true, _) => next.into(),
        (_, false) => format!("{next} Later, {keys} opens FreeSky."),
        (_, true) => format!(
            "{next} To open it with {keys}, add the line from Settings, General to your desktop's configuration."
        ),
    }
}

/// What has been typed so far, with the paths of the files that were dropped on it.
pub fn with_files(text: &str, paths: &[std::path::PathBuf]) -> String {
    let paths = paths.iter().map(|path| format!("\"{}\"", path.display()));
    let words = Some(text.trim_end().to_string()).filter(|text| !text.is_empty());
    words.into_iter().chain(paths).collect::<Vec<_>>().join(" ") + " "
}

pub fn onboarding_step_label(step: usize, total: usize) -> String {
    format!("Step {step} of {total}")
}

pub fn permission_title(permission: Permission) -> &'static str {
    match permission {
        Permission::ScreenCapture => "Screen capture",
        Permission::InputControl => "Input control",
        Permission::Microphone => "Microphone",
        Permission::Accessibility => "Accessibility",
    }
}

pub fn permission_description(permission: Permission) -> &'static str {
    match permission {
        Permission::ScreenCapture => "Lets FreeSky see what is on your displays during a session.",
        Permission::InputControl => "Lets FreeSky move the pointer, click, and type when you ask.",
        Permission::Microphone => "Lets you speak instructions and corrections.",
        Permission::Accessibility => "Reads control names so safety checks work accurately.",
    }
}

/// Below a permission, in place of what it is for.
pub const PERMISSION_DENIED: &str = "Your system refused. Press Allow, and agree in the window that opens.";

pub fn permission_status_label(status: PermissionStatus) -> &'static str {
    match status {
        PermissionStatus::Granted => "Allowed",
        PermissionStatus::Denied => "Denied",
        PermissionStatus::NotDetermined => "Not allowed yet",
        PermissionStatus::Unavailable => "Unavailable on this desktop",
    }
}

// Stub backend notice

// Demo backend strings
pub const DEMO_ACTION_OPEN_FILES: &str = "opening Files";
pub const DEMO_ACTION_SELECT_REPORT: &str = "selecting quarterly report";
pub const DEMO_ACTION_PREPARE_DELETE: &str = "remove old screenshots";
pub const DEMO_ACTION_WAIT_TAKEOVER: &str = "open Files";
pub const DEMO_HIGHLIGHT_LABEL: &str = "Files window";
pub const DEMO_ARROW_LABEL: &str = "Target folder";
pub const DEMO_NOTE_TEXT: &str = "Reviewing recent items before organising.";
pub const DEMO_CONFIRM_DELETE_MSG: &str = "FreeSky wants to delete 14 screenshots in ~/Pictures/Screenshots for good.";
pub const DEMO_ANSWER: &str = "This week in your calendar:\n\n- **Monday 10:00**: planning with Ada\n- **Tuesday**: \
    nothing, a good day to write\n- **Wednesday 14:30**: dentist, Via Roma 12\n- **Friday 18:00**: train to Bologna, \
    platform not known yet";
pub const DEMO_FACT: &str = "21 °C, and dry until Sunday";
pub const DEMO_REASON: &str = "The train is late because **a signal has failed** near Piacenza, and trains can use only one \
    of the two tracks there.\n\nThe railway expects it to be repaired by **18:30**. Until then, trains to Bologna leave up \
    to 40 minutes later than planned.";
pub const DEMO_TABLE: &str = "What the two plans have:\n| | Free | Team |\n|---|---|---|\n| **Price** | 0 € | 12 € a month |\n\
    | **Projects** | 3 | As many as you like |\n| **Support** | Forum | By email, within a day |";
pub const DEMO_WHERE: &str = "**Export** is in the menu File, below Print.";
pub const DEMO_WHERE_LABEL: &str = "Here";
pub const DEMO_CODE: &str = "This shows what takes up the most room:\n```\ndu -h --max-depth=1 ~ | sort -h | tail\n```";
pub const DEMO_QUESTION: &str = "There are two files called \"Report\". Do you want the one from today?";
pub const DEMO_SENT: &str = "The message to Ada is sent.";
pub const DEMO_CONFIRM_SEND_MSG: &str = "Send the draft message to the project channel.";

/// As the core says it.
pub const DEMO_WRONG_KEY: &str = "The provider does not accept this key.";
pub const DEMO_WRONG_KEY_HINT: &str = "Copy it again, from its beginning to its end.";
pub const DEMO_NOBODY_THERE: &str = "Nothing answers at this address.";
pub const DEMO_NOBODY_THERE_HINT: &str =
    "Check the address, that the server is running, and that this computer is in its network.";

pub fn demo_no_key(provider: &str) -> String {
    format!("There is no API key for {provider}.")
}

pub const CLI_ASK_WHILE_WORKING: &str =
    "FreeSky is working. Type the correction in its panel, or run \"freesky stop\" first.";
pub const DESKTOP_UNAVAILABLE_HINT: &str = "FreeSky needs a Wayland session of GNOME, KDE Plasma, Sway or Hyprland.";
pub const SHORTCUTS_UNAVAILABLE_HINT: &str =
    "You can open FreeSky from the applications menu, or bind \"freesky toggle\" to a key in your desktop's settings.";

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;

    fn contains_emoji(s: &str) -> bool {
        s.chars().any(|c| {
            let u = c as u32;
            (0x1F300..=0x1FAFF).contains(&u) || (0x2600..=0x27BF).contains(&u)
        })
    }

    #[test]
    fn numbers_are_written_as_people_read_them() {
        assert_eq!([0.0002, 0.003, 0.0149, 0.05, 0.52, 1.84].map(share), ["0%", "0.3%", "1.5%", "5%", "52%", "184%"]);
        assert_eq!([64 << 20, 1300 << 20].map(memory), ["64 MB", "1.3 GB"]);
        assert_eq!([0, 313, 2090, 62_400].map(time), ["0 ms", "313 ms", "2.1 s", "1 min 2 s"]);
        assert_eq!((times(1, 0), times(128, 2)), ("Once".into(), "128 times, 2 failed".into()));
    }

    #[test]
    fn keys_and_files_are_written_as_people_read_them() {
        assert_eq!(keys("super+alt+page_up"), "Super+Alt+Page up");
        let paths = ["/home/ada/My notes.txt".into(), "/tmp/a".into()];
        assert_eq!(with_files("Print ", &paths), "Print \"/home/ada/My notes.txt\" \"/tmp/a\" ");
        assert_eq!(with_files("", &paths[1..]), "\"/tmp/a\" ");
    }

    #[test]
    fn an_update_says_what_happens_and_what_can_be_done() {
        let at = |minutes: u64| Status::UpToDate {
            checked: Some(SystemTime::now() - Duration::from_secs(minutes * 60 + 5)),
        };
        let says = |status: &Status, automatic| update_status(status, "0.1.1", false, automatic);
        assert_eq!(
            [0, 1, 59, 60, 130, 2880, 9000].map(|minutes| says(&at(minutes), true).replace("Up to date, checked ", "")),
            ["just now", "1 minute ago", "59 minutes ago", "1 hour ago", "2 hours ago", "2 days ago", "6 days ago"]
        );
        assert_eq!(
            says(&Status::UpToDate { checked: Some(SystemTime::now() + Duration::from_secs(900)) }, true),
            "Up to date, checked just now"
        );
        assert_eq!(says(&Status::UpToDate { checked: None }, true), "Not checked yet");
        let load = |waiting| Status::Downloading { version: "0.1.2".into(), done: 5, bytes: 9, waiting };
        assert_eq!(says(&load(false), true), "Downloading 0.1.2");
        assert!(says(&load(true), true).ends_with("It continues when the connection is back."));
        let ready = Status::Ready { version: "0.1.2".into(), notes: String::new() };
        assert_eq!(says(&ready, true), "0.1.2 is ready. It is put in place when you are not using FreeSky.");
        assert_eq!(says(&ready, false), "0.1.2 is ready. FreeSky begins with it the next time it starts.");
        assert_eq!(says(&Status::NotOurs, true), "This is a build of your own. It does not update itself.");
        let faults = [
            Fault::Unreachable,
            Fault::NothingThere,
            Fault::Signature,
            Fault::Unreadable,
            Fault::NoBuild,
            Fault::Damaged,
            Fault::NoRoom { needed: 7 },
            Fault::NotPlaced,
            Fault::DoesNotStart { version: "0.1.2".into() },
        ];
        for why in faults {
            let text = says(&Status::Failed { why }, true);
            assert!(text.ends_with('.') && !text.contains('!') && !contains_emoji(&text), "{text}");
        }
    }

    #[test]
    fn everything_that_can_go_wrong_has_a_sentence() {
        use telemetry::Fault;
        let blank = Incident {
            kind: IncidentKind::Fault,
            held: None,
            part: None,
            fault: None,
            last_action: None,
            count: 1,
            minutes_ago: 0,
        };
        let loop_after_a_drag = Incident {
            kind: IncidentKind::BusyWhileIdle,
            last_action: Some(ActionKind::Drag),
            count: 3,
            minutes_ago: 5,
            ..blank
        };
        assert_eq!(
            incident_about(&loop_after_a_drag),
            "3 times, the last 5 minutes ago. Before that it had dragged something"
        );
        let held = |held: &Held| Incident { kind: IncidentKind::HeldWhileIdle, held: Some(*held), ..blank };
        let fault = |fault: &Fault| Incident { part: Some(Part::Speech), fault: Some(*fault), ..blank };
        let all = Held::ALL.iter().map(held).chain(Fault::ALL.iter().map(fault)).chain([loop_after_a_drag]);
        let mut titles: Vec<_> = all.map(|one| incident(&one)).collect();
        let count = titles.len();
        assert!(titles.iter().all(|title| title != "Something went wrong"));
        titles.sort();
        titles.dedup();
        assert_eq!(titles.len(), count, "Each says something of its own");
    }

    #[test]
    fn ui_strings_follow_tone_rules() {
        let samples = [
            APP_NAME,
            UPDATES_AUTOMATIC_SUB,
            RESTART_QUESTION,
            NOT_OURS,
            PACKAGED,
            CLI_NOT_RUNNING,
            CLI_BAR_CLOSED,
            CLI_ASK_MISSING_TEXT,
            CLI_UNKNOWN_COMMAND,
            HINT_IDLE,
            HINT_TALK,
            HINT_PAUSED,
            HINT_SPEECH,
            HINT_UNDERSTANDING,
            STATUS_WORKING,
            LAB_ABOUT,
            LAB_INSIDE_SUB,
            LAB_INSIDE_HOW,
            LAB_TEXT_FIRST,
            LAB_TEXT_FIRST_SUB,
            BTN_STOP,
            BTN_RESUME,
            GNOME_OVERLAY_NOTICE,
            CAPTURING_SCREEN,
            CAPTURING_MIC,
            CAPTURING_BOTH,
            CONFIRM_TITLE,
            CONFIRM_DENY,
            CONFIRM_ALLOW_ONCE,
            CONFIRM_BY_KEYS,
            FINISHED,
            TASK_ENDED_EARLY,
            SAFETY_ABOUT,
            SHORTCUTS_WM_DESC,
            INSTRUCTIONS_DESC,
            ONBOARDING_STEP_1_SUB,
            ONBOARDING_STEP_2_SUB,
            USAGE_ABOUT,
            SET_BY_ENVIRONMENT,
            usage_level_about(UsageLevel::Off),
            usage_level_about(UsageLevel::Minimal),
            usage_level_about(UsageLevel::Full),
            MEASUREMENTS_ABOUT,
            MEASUREMENTS_KEEP_SUB,
            RECEIVERS_ABOUT,
            TOKEN,
            TOKEN_KEPT,
            TOKEN_ABOUT,
            TOKEN_KEPT_ABOUT,
            DIAGNOSTICS_NOW_ABOUT,
            DIAGNOSTICS_NO_TIMINGS,
            DIAGNOSTICS_NO_INCIDENTS,
            DESKTOP_UNAVAILABLE_HINT,
            SHORTCUTS_UNAVAILABLE_HINT,
            OTHER_MODEL_ABOUT,
            TESTING,
            SERVICE_CHATGPT,
            SERVICE_CLAUDE,
            SERVICE_GEMINI,
            SERVICE_OPENAI,
            SERVICE_OPENROUTER,
            SERVICE_SERVER,
            DISCONNECT_ABOUT,
            SERVER_ABOUT,
            GET_KEY,
            KEY_STAYS,
            INSTRUCTIONS_EXAMPLE,
            CHECKING,
            IN_THE_BROWSER,
            browser_help(freesky_providers::CHATGPT),
            browser_help("openrouter"),
            LISTENING_NOT_CONNECTED,
            LISTENING_NOT_CHOSEN,
            VOICE_LISTENS,
            TURN_ON,
            NOBODY_LISTENS,
            NO_SETUP,
            CONTINUES_BY_ITSELF,
            REMOVE_DOWNLOAD_ABOUT,
            &listen_here(OnDevice::Absent { bytes: 1 }, true),
            NO_BROWSER,
            DEMO_CONFIRM_DELETE_MSG,
            DEMO_CONFIRM_SEND_MSG,
            DEMO_ANSWER,
            DEMO_FACT,
            DEMO_REASON,
            DEMO_TABLE,
            DEMO_QUESTION,
            DEMO_SENT,
        ];
        for risk in [
            Risk::Observe,
            Risk::Navigate,
            Risk::Edit,
            Risk::Communicate,
            Risk::Agree,
            Risk::Delete,
            Risk::Purchase,
            Risk::Credential,
            Risk::Security,
            Risk::Privileged,
        ] {
            for text in [risk_title(risk), risk_explanation(risk)] {
                assert!(!text.contains('!'), "unexpected exclamation mark in: {text}");
                assert!(!text.to_lowercase().contains("oops"), "unexpected 'Oops' in: {text}");
                assert!(!contains_emoji(text), "unexpected emoji in: {text}");
            }
        }
        for text in samples {
            assert!(!text.contains('!'), "unexpected exclamation mark in: {text}");
            assert!(!text.to_lowercase().contains("oops"), "unexpected 'Oops' in: {text}");
            assert!(!contains_emoji(text), "unexpected emoji in: {text}");
        }
    }
}
