//! Command-line argument parsing for single-instance GApplication invocations.

use crate::strings;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliAction {
    Open,
    Toggle,
    Stop,
    Mute,
    Ask(String),
    Settings,
    Update,
    Help,
    Version,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliCommand {
    pub action: CliAction,
    pub demo: bool,
    pub background: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliError(pub String);

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Parses `argv` (with `argv[0]` being the program name).
pub fn parse_args<I, S>(args: I) -> Result<CliCommand, CliError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut demo = false;
    let mut background = false;
    let mut positional: Vec<String> = Vec::new();
    let mut after_double_dash = false;

    for raw in args.into_iter().skip(1) {
        let arg = raw.as_ref();
        if !after_double_dash {
            match arg {
                "--" => {
                    after_double_dash = true;
                    continue;
                }
                "--demo" => {
                    demo = true;
                    continue;
                }
                "--background" => {
                    background = true;
                    continue;
                }
                "-h" | "--help" => {
                    return Ok(CliCommand { action: CliAction::Help, demo, background });
                }
                "-V" | "--version" => {
                    return Ok(CliCommand { action: CliAction::Version, demo, background });
                }
                _ if arg.starts_with('-') && positional.is_empty() => {
                    return Err(CliError(strings::CLI_UNKNOWN_COMMAND.to_string()));
                }
                _ => {}
            }
        }
        positional.push(arg.to_string());
    }

    let action = match positional.first().map(String::as_str) {
        None => CliAction::Open,
        Some("toggle") if positional.len() == 1 => CliAction::Toggle,
        Some("stop") if positional.len() == 1 => CliAction::Stop,
        Some("mute") if positional.len() == 1 => CliAction::Mute,
        Some("settings") if positional.len() == 1 => CliAction::Settings,
        Some("update") if positional.len() == 1 => CliAction::Update,
        Some("ask") => {
            let text = positional[1..].join(" ").trim().to_string();
            if text.is_empty() {
                return Err(CliError(strings::CLI_ASK_MISSING_TEXT.to_string()));
            }
            CliAction::Ask(text)
        }
        Some(_) => return Err(CliError(strings::CLI_UNKNOWN_COMMAND.to_string())),
    };

    Ok(CliCommand { action, demo, background })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_open_default() {
        let cmd = parse_args(["freesky"]).unwrap();
        assert_eq!(cmd, CliCommand { action: CliAction::Open, demo: false, background: false });
    }

    #[test]
    fn parses_subcommands() {
        assert_eq!(parse_args(["freesky", "toggle"]).unwrap().action, CliAction::Toggle);
        assert_eq!(parse_args(["freesky", "stop"]).unwrap().action, CliAction::Stop);
        assert_eq!(parse_args(["freesky", "mute"]).unwrap().action, CliAction::Mute);
        assert_eq!(parse_args(["freesky", "settings"]).unwrap().action, CliAction::Settings);
        assert_eq!(parse_args(["freesky", "update"]).unwrap().action, CliAction::Update);
        assert_eq!(parse_args(["freesky", "ask", "Open Files"]).unwrap().action, CliAction::Ask("Open Files".into()));
        assert_eq!(
            parse_args(["freesky", "ask", "Open", "Files"]).unwrap().action,
            CliAction::Ask("Open Files".into())
        );
    }

    #[test]
    fn parses_demo_and_background_flags() {
        let cmd = parse_args(["freesky", "--demo", "--background"]).unwrap();
        assert_eq!(cmd, CliCommand { action: CliAction::Open, demo: true, background: true });

        let cmd = parse_args(["freesky", "--demo", "ask", "Check screen"]).unwrap();
        assert_eq!(cmd, CliCommand { action: CliAction::Ask("Check screen".into()), demo: true, background: false });
    }

    #[test]
    fn rejects_empty_ask_and_unknown_command() {
        assert!(parse_args(["freesky", "ask"]).is_err());
        assert!(parse_args(["freesky", "ask", "   "]).is_err());
        assert!(parse_args(["freesky", "bogus"]).is_err());
        assert!(parse_args(["freesky", "--nope"]).is_err());
    }
}
