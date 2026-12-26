//! All user-visible strings in one place so they can be translated later.
//!
//! Style rule: plain, short, specific. No exclamation marks, no "Oops", no emoji.

use freesky_api::{
    Risk,
    config::{ActionSpeed, ApiStyle, Decision, ModelSpeed},
    platform::{Permission, PermissionStatus},
};

pub const APP_NAME: &str = "FreeSky";
pub const APP_ID: &str = "io.github.freesky.FreeSky";

// CLI
pub const CLI_HELP: &str = "\
Usage: freesky [OPTIONS] [COMMAND]

Commands:
  toggle         Show or hide the floating bar
  stop           Stop the running task
  ask <TEXT>     Open the bar and run an instruction
  settings       Open settings

Options:
  --demo         Run with the built-in scripted demo core
  --background   Start in the background without showing the bar
  -h, --help     Show this help text
  -V, --version  Show the version
";
pub const CLI_NOT_RUNNING: &str = "FreeSky is not running.";
pub const CLI_ASK_MISSING_TEXT: &str = "Provide an instruction after ask, for example: freesky ask \"Open Files\"";
pub const CLI_UNKNOWN_COMMAND: &str = "Unknown command. Run freesky --help for usage.";

// Panel header & controls
pub const HINT_IDLE: &str = "Ask FreeSky";
pub const HINT_LISTENING: &str = "Talk or type";
pub const STATUS_WORKING: &str = "Working";
pub const STATUS_HUMAN_CONTROL: &str = "You have control";
pub const STATUS_AWAITING_CONFIRMATION: &str = "Waiting for your answer";

/// "opening Files" becomes "Opening Files".
pub fn working(summary: &str) -> String {
    let mut letters = summary.trim().chars();
    letters.next().map_or(STATUS_WORKING.into(), |first| first.to_uppercase().chain(letters).collect())
}

pub fn action_on_hold(summary: &str) -> String {
    let trimmed = summary.trim();
    if trimmed.is_empty() { ON_HOLD_PAUSED.to_string() } else { format!("On hold: {trimmed}") }
}

pub const ON_HOLD_PAUSED: &str = "Paused while you use the desktop";

pub fn status_human_control_resuming(secs: u32) -> String {
    format!("Paused for {secs} s")
}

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
pub const A11Y_SEND: &str = "Send instruction";
pub const A11Y_STOP: &str = "Stop the running task";
pub const A11Y_RESUME: &str = "Resume the paused task";
pub const A11Y_MINIMISE: &str = "Minimise panel";
pub const A11Y_CAPTURE_PILL: &str = "Capture status indicator";
pub const A11Y_CAPTURE_STOP: &str = "Stop capture and active task";

pub const SPEAKER_USER: &str = "You";
pub const SPEAKER_AGENT: &str = "FreeSky";

pub const MENU_SHOW: &str = "Show FreeSky";
pub const MENU_HIDE: &str = "Hide FreeSky";
pub const MENU_STOP: &str = "Stop session";
pub const MENU_LAST_ANSWER: &str = "Show last answer";
pub const MENU_SETTINGS: &str = "Settings";
pub const MENU_FIRST_RUN: &str = "First-run setup";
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

pub const CONFIRM_TITLE: &str = "Approval required";
pub const CONFIRM_DENY: &str = "Don't allow";
pub const CONFIRM_ALLOW_ONCE: &str = "Allow once";
pub const CONFIRM_GUARD_HINT: &str = "Review the action before responding";
pub const CONFIRM_BY_VOICE: &str = "Say yes or no, or choose here.";
pub const A11Y_CONFIRM_WINDOW: &str = "Action approval request";

pub fn risk_title(risk: Risk) -> &'static str {
    match risk {
        Risk::Observe => "Observation",
        Risk::Navigate => "Navigation",
        Risk::Edit => "Edit",
        Risk::Communicate => "Communication — confirmation required",
        Risk::Agree => "Agreement — confirmation required",
        Risk::Delete => "Delete action — high risk",
        Risk::Purchase => "Purchase — high risk",
        Risk::Credential => "Credentials — high risk",
        Risk::Security => "Security setting — high risk",
        Risk::Privileged => "Administrator action — high risk",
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
pub const NAV_MODELS: &str = "Models";
pub const NAV_CONTROL: &str = "Control";
pub const NAV_VOICE: &str = "Voice";
pub const NAV_PRIVACY: &str = "Privacy";
pub const NAV_SAFETY: &str = "Safety";
pub const NAV_SHORTCUTS: &str = "Shortcuts";
pub const NAV_INSTRUCTIONS: &str = "Instructions";

// Settings -> Models
pub const MODELS_PROVIDERS_GROUP: &str = "Providers";
pub const MODELS_PROVIDERS_DESC: &str = "Add a model provider from a preset or enter a custom endpoint.";
pub const MODELS_ADD_PROVIDER: &str = "Add provider";
pub const MODELS_ADD_CUSTOM: &str = "Custom URL";
pub const MODELS_PROVIDER_ID: &str = "Provider name";
pub const MODELS_API_STYLE: &str = "API format";
pub const MODELS_BASE_URL: &str = "Base URL";
pub const MODELS_KEYLESS: &str = "No API key required (local server)";
pub const MODELS_API_KEY: &str = "API key";
pub const MODELS_SAVE_KEY: &str = "Save key";
pub const MODELS_CLEAR_KEY: &str = "Clear";
pub const MODELS_REMOVE_PROVIDER: &str = "Remove";
pub const MODELS_ADD_CONFIRM: &str = "Add";
pub const MODELS_CANCEL: &str = "Cancel";
pub const MODELS_KEY_PRESENT: &str = "Key saved in credential store";
pub const MODELS_KEY_MISSING: &str = "No key saved";
pub const MODELS_KEY_NONE_NEEDED: &str = "Local provider, no key needed";
pub const MODELS_ROLES_GROUP: &str = "Model roles";
pub const MODELS_ROLES_DESC: &str = "Choose which model handles screen actions, live voice, and transcription.";
pub const MODELS_ROLE_AGENT: &str = "Agent model";
pub const MODELS_ROLE_AGENT_SUB: &str = "Sees the screen and controls the desktop";
pub const MODELS_ROLE_VOICE: &str = "Voice model (optional)";
pub const MODELS_ROLE_VOICE_SUB: &str = "Speaks with you if replies are spoken, see Voice";
pub const MODELS_ROLE_TRANSCRIPTION: &str = "Transcription model (optional)";
pub const MODELS_ROLE_TRANSCRIPTION_SUB: &str = "Writes down what you say, for the agent";
pub const MODELS_PROVIDER_LABEL: &str = "Provider";
pub const MODELS_MODEL_NAME: &str = "Model name";
pub const MODELS_SUGGESTIONS: &str = "Suggestions";
pub const MODELS_NONE: &str = "None";
pub const MODELS_TEST: &str = "Test";
pub const MODELS_TESTING: &str = "Testing connection...";
pub const MODELS_GET_KEY: &str = "Get API key";
pub const MODELS_REFRESH_LIST: &str = "Refresh models";
pub const MODELS_LISTING: &str = "Loading models...";

pub fn models_listed_count(count: usize) -> String {
    format!("Loaded {count} models from provider")
}

pub fn models_key_env(var: &str) -> String {
    format!("Read from environment variable {var}")
}

pub fn models_test_ok(model: &str, latency_ms: u32) -> String {
    format!("{model} responded in {latency_ms} ms")
}

pub fn models_test_err(model: &str, err: &str, latency_ms: u32) -> String {
    format!("{model} failed after {latency_ms} ms: {err}")
}

pub fn api_style_label(style: ApiStyle) -> &'static str {
    match style {
        ApiStyle::OpenaiChat => "OpenAI-compatible (/chat/completions)",
        ApiStyle::Openai => "OpenAI (/responses and /realtime)",
        ApiStyle::Anthropic => "Anthropic",
        ApiStyle::Gemini => "Google Gemini",
    }
}

// Settings -> Control
pub const CONTROL_GROUP: &str = "Execution control";
pub const CONTROL_ACTION_SPEED: &str = "Action speed";
pub const CONTROL_ACTION_SPEED_SUB: &str = "How fast the agent moves and clicks";
pub const CONTROL_MODEL_SPEED: &str = "Model speed";
pub const CONTROL_MODEL_SPEED_SUB: &str = "Trade deeper reasoning for faster responses";
pub const CONTROL_KEEP_FOCUS: &str = "Keep keyboard focus in FreeSky";
pub const CONTROL_KEEP_FOCUS_SUB: &str =
    "Type corrections while the agent works. It then has to click into a field before it can type.";
pub const CONTROL_RESUME_AFTER: &str = "Resume after manual input";
pub const CONTROL_RESUME_AFTER_SUB: &str = "How long to wait after you stop touching the mouse or keyboard";
pub const CONTROL_LONG_TASKS: &str = "Long tasks";
pub const CONTROL_LONG_TASKS_SUB: &str = "Work on without stopping at the limit below, and keep the computer awake and unlocked meanwhile. Uses more of your model's limit. FreeSky still asks after 1,000 turns.";
pub const LONG_TASK_RUNS: &str = "FreeSky is working on a long task";
pub const CONTROL_MAX_TURNS: &str = "Maximum turns per task";
pub const CONTROL_MAX_TURNS_SUB: &str = "Stop and ask if a task takes more model turns than this";
pub const RESUME_MANUAL: &str = "Wait for manual resume";

pub fn resume_after_seconds(secs: u32) -> String {
    format!("After {secs} s")
}

pub fn action_speed_label(speed: ActionSpeed) -> &'static str {
    match speed {
        ActionSpeed::Deliberate => "Deliberate",
        ActionSpeed::Balanced => "Balanced",
        ActionSpeed::Fast => "Fast",
    }
}

pub fn model_speed_label(speed: ModelSpeed) -> &'static str {
    match speed {
        ModelSpeed::Default => "Default",
        ModelSpeed::Fastest => "Fastest",
    }
}

// Settings -> Voice
pub const VOICE_GROUP: &str = "Voice input and replies";
pub const VOICE_LISTEN_ON_OPEN: &str = "Listen when bar opens";
pub const VOICE_LISTEN_ON_OPEN_SUB: &str = "Turn on the microphone immediately when you open FreeSky";
pub const VOICE_SPEAK_REPLIES: &str = "Speak replies aloud";
pub const VOICE_SPEAK_REPLIES_SUB: &str = "Off: FreeSky only listens, and what you wanted to know appears on the screen. On: the voice \
    model tells you answers and asks you questions, and you can answer and approve by voice";
pub const VOICE_NAME: &str = "Voice name";
pub const VOICE_NAME_PLACEHOLDER: &str = "Provider default";

// Settings -> Privacy
pub const PRIVACY_EXCLUDED_GROUP: &str = "Excluded applications";
pub const PRIVACY_EXCLUDED_DESC_BLANK: &str = "These applications are blanked from screenshots and never typed into.";
pub const PRIVACY_EXCLUDED_DESC_PAUSE: &str =
    "On this desktop, capture pauses completely while any of these applications is in front.";
pub const PRIVACY_ADD_APP: &str = "Application ID (for example org.keepassxc.KeePassXC)";
pub const PRIVACY_ADD_BTN: &str = "Add";
pub const PRIVACY_REMOVE_APP: &str = "Remove application";
pub const PRIVACY_MEMORY_GROUP: &str = "Memory";
pub const PRIVACY_REMEMBER: &str = "Remember task preferences";
pub const PRIVACY_REMEMBER_SUB: &str = "Keep short notes from past sessions locally";
pub const PRIVACY_RESET_MEMORY: &str = "Reset memory";
pub const PRIVACY_RESET_MEMORY_SUB: &str = "Delete all saved session notes";
pub const PRIVACY_MEMORY_CLEARED: &str = "Saved memory has been cleared.";

// Settings -> Safety
pub const SAFETY_LEGEND_GROUP: &str = "Policy levels";
pub const SAFETY_LEGEND_ALLOW: &str = "Allow: the agent performs the action without asking.";
pub const SAFETY_LEGEND_AUTOMATIC: &str =
    "Automatic: the agent goes ahead with what you asked for in your own words, and asks about everything else.";
pub const SAFETY_LEGEND_ASK: &str = "Ask: the agent pauses and waits for your approval.";
pub const SAFETY_LEGEND_DENY: &str = "Deny: the agent is blocked from performing the action.";
pub const SAFETY_ACTIONS_GROUP: &str = "Actions requiring approval";
pub const SAFETY_COMMUNICATE: &str = "Send messages or emails";
pub const SAFETY_AGREE: &str = "Accept terms, sign or give consent";
pub const SAFETY_DELETE: &str = "Delete files or data";
pub const SAFETY_PURCHASE: &str = "Make purchases";
pub const SAFETY_CREDENTIAL: &str = "Enter passwords or read secrets";
pub const SAFETY_SECURITY: &str = "Change security settings";
pub const SAFETY_PRIVILEGED: &str = "Run administrator commands";
pub const SAFETY_UNKNOWN_TARGETS: &str = "Ask before clicking unlabelled controls";
pub const SAFETY_UNKNOWN_TARGETS_SUB: &str = "Confirm when a button or control has no accessible name";

pub fn decision_label(decision: Decision) -> &'static str {
    match decision {
        Decision::Deny => "Deny",
        Decision::Confirm => "Ask",
        Decision::Automatic => "Automatic",
        Decision::Allow => "Allow",
    }
}

// Settings -> Shortcuts
pub const SHORTCUTS_GROUP: &str = "Keyboard shortcuts";
pub const SHORTCUTS_TOGGLE: &str = "Toggle bar";
pub const SHORTCUTS_STOP: &str = "Stop task";
pub const SHORTCUTS_LAUNCH_AT_LOGIN: &str = "Start FreeSky at login";
pub const SHORTCUTS_LAUNCH_AT_LOGIN_SUB: &str = "Run in the background so the shortcut opens instantly";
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

// First run
pub const ONBOARDING_TITLE: &str = "Set up FreeSky";
pub const ONBOARDING_STEP_1_TITLE: &str = "Choose a model and key";
pub const ONBOARDING_STEP_1_SUB: &str = "Select a provider and enter your API key. Local servers do not need a key.";
pub const ONBOARDING_STEP_2_TITLE: &str = "Allow screen and input control";
pub const ONBOARDING_STEP_2_SUB: &str =
    "FreeSky needs permission to see the screen and send clicks or keystrokes. Your system will ask to confirm.";
pub const ONBOARDING_STEP_3_TITLE: &str = "Try a first task";
pub const ONBOARDING_STEP_3_SUB: &str = "Pick an example or type a short request.";
pub const ONBOARDING_BACK: &str = "Back";
pub const ONBOARDING_CONTINUE: &str = "Continue";
pub const ONBOARDING_SKIP: &str = "Skip for now";
pub const ONBOARDING_RUN_TASK: &str = "Run task";
pub const ONBOARDING_FINISH: &str = "Open bar";
pub const ONBOARDING_ALLOW: &str = "Allow";
pub const ONBOARDING_FIRST_TASK_PLACEHOLDER: &str = "For example: Open Calculator";

pub const ONBOARDING_EXAMPLES: &[&str] =
    &["Open Calculator", "Check what is on my screen", "Organise recent downloads"];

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
pub const DEMO_SHORT_ANSWER: &str = "It is **21 °C** in Milan, and it stays dry until Sunday.";
pub const DEMO_QUESTION: &str = "There are two files called \"Report\". Do you want the one from today?";
pub const DEMO_SENT: &str = "The message to Ada is sent.";
pub const DEMO_CONFIRM_SEND_MSG: &str = "Send the draft message to the project channel.";

pub const CLI_ASK_WHILE_WORKING: &str =
    "FreeSky is working. Type the correction in its panel, or run \"freesky stop\" first.";
pub const DESKTOP_UNAVAILABLE_HINT: &str = "FreeSky needs a Wayland session of GNOME, KDE Plasma, Sway or Hyprland.";
pub const SHORTCUTS_UNAVAILABLE_HINT: &str =
    "You can open FreeSky from the applications menu, or bind \"freesky toggle\" to a key in your desktop's settings.";

#[cfg(test)]
mod tests {
    use super::*;

    fn contains_emoji(s: &str) -> bool {
        s.chars().any(|c| {
            let u = c as u32;
            (0x1F300..=0x1FAFF).contains(&u) || (0x2600..=0x27BF).contains(&u)
        })
    }

    #[test]
    fn ui_strings_follow_tone_rules() {
        let samples = [
            APP_NAME,
            CLI_NOT_RUNNING,
            CLI_ASK_MISSING_TEXT,
            CLI_UNKNOWN_COMMAND,
            HINT_IDLE,
            HINT_LISTENING,
            STATUS_WORKING,
            STATUS_HUMAN_CONTROL,
            STATUS_AWAITING_CONFIRMATION,
            BTN_STOP,
            BTN_RESUME,
            GNOME_OVERLAY_NOTICE,
            CAPTURING_SCREEN,
            CAPTURING_MIC,
            CAPTURING_BOTH,
            CONFIRM_TITLE,
            CONFIRM_DENY,
            CONFIRM_ALLOW_ONCE,
            CONFIRM_GUARD_HINT,
            MODELS_PROVIDERS_DESC,
            MODELS_ROLES_DESC,
            SAFETY_LEGEND_ALLOW,
            SAFETY_LEGEND_ASK,
            SAFETY_LEGEND_AUTOMATIC,
            SAFETY_LEGEND_DENY,
            SHORTCUTS_WM_DESC,
            INSTRUCTIONS_DESC,
            ONBOARDING_STEP_1_SUB,
            ONBOARDING_STEP_2_SUB,
            ONBOARDING_STEP_3_SUB,
            DESKTOP_UNAVAILABLE_HINT,
            SHORTCUTS_UNAVAILABLE_HINT,
            ON_HOLD_PAUSED,
            MODELS_GET_KEY,
            MODELS_REFRESH_LIST,
            MODELS_LISTING,
            DEMO_CONFIRM_DELETE_MSG,
            DEMO_CONFIRM_SEND_MSG,
            DEMO_ANSWER,
            DEMO_SHORT_ANSWER,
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
