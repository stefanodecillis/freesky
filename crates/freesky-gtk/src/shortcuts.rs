//! Generates copy-pasteable global keybinding lines for Sway and Hyprland.

use freesky_api::config::General;

/// Whether shortcuts have to be written into the configuration of Sway, and into that of Hyprland. GNOME and
/// KDE Plasma take them from FreeSky itself. Whoever has another desktop sees both, as one of them may be alike.
pub fn files_for(desktop: &str) -> (bool, bool) {
    let desktop = desktop.to_lowercase();
    match () {
        () if desktop.contains("sway") => (true, false),
        () if desktop.contains("hyprland") => (false, true),
        () if desktop.contains("gnome") || desktop.contains("kde") => (false, false),
        () => (true, true),
    }
}

/// On the desktop this runs on.
pub fn files_here() -> (bool, bool) {
    files_for(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default())
}

/// Converts a canonical FreeSky shortcut string (e.g. `super+shift+space`) into
/// Sway's `bindsym` syntax (e.g. `Mod4+Shift+space`).
pub fn format_sway_binding(shortcut: &str, command: &str) -> String {
    let parts: Vec<String> = shortcut
        .split('+')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|part| match part.to_ascii_lowercase().as_str() {
            "super" => "$mod".to_string(),
            "ctrl" | "mod" => "Control".to_string(),
            "alt" => "Mod1".to_string(),
            "shift" => "Shift".to_string(),
            "escape" => "Escape".to_string(),
            "enter" => "Return".to_string(),
            "space" => "space".to_string(),
            "tab" => "Tab".to_string(),
            "backspace" => "BackSpace".to_string(),
            "delete" => "Delete".to_string(),
            "up" => "Up".to_string(),
            "down" => "Down".to_string(),
            "left" => "Left".to_string(),
            "right" => "Right".to_string(),
            other => other.to_string(),
        })
        .collect();
    let combo = if parts.is_empty() { "$mod+Shift+space".to_string() } else { parts.join("+") };
    format!("bindsym {combo} exec {command}")
}

/// Converts a canonical FreeSky shortcut string into Hyprland's `bind` syntax.
pub fn format_hyprland_binding(shortcut: &str, command: &str) -> String {
    let tokens: Vec<String> =
        shortcut.split('+').map(str::trim).filter(|s| !s.is_empty()).map(|s| s.to_ascii_lowercase()).collect();

    if tokens.is_empty() {
        return format!("bind = SUPER SHIFT, SPACE, exec, {command}");
    }

    let mut mods = Vec::new();
    let mut key = String::new();
    for (idx, tok) in tokens.iter().enumerate() {
        let is_last = idx + 1 == tokens.len();
        if !is_last {
            let m = match tok.as_str() {
                "super" => "SUPER",
                "ctrl" | "mod" => "CTRL",
                "alt" => "ALT",
                "shift" => "SHIFT",
                other => {
                    mods.push(other.to_ascii_uppercase());
                    continue;
                }
            };
            mods.push(m.to_string());
        } else {
            key = match tok.as_str() {
                "escape" => "ESCAPE".to_string(),
                "enter" => "RETURN".to_string(),
                "space" => "SPACE".to_string(),
                "tab" => "TAB".to_string(),
                "backspace" => "BACKSPACE".to_string(),
                "delete" => "DELETE".to_string(),
                other => other.to_ascii_uppercase(),
            };
        }
    }

    format!("bind = {}, {}, exec, {command}", mods.join(" "), key)
}

/// `command`: how FreeSky is started there.
pub fn sway_snippet(general: &General, command: &str) -> String {
    format!(
        "{}\n{}\n{}",
        format_sway_binding(&general.shortcut, &format!("{command} toggle")),
        format_sway_binding(&general.stop_shortcut, &format!("{command} stop")),
        format_sway_binding(&general.mute_shortcut, &format!("{command} mute")),
    )
}

pub fn hyprland_snippet(general: &General, command: &str) -> String {
    format!(
        "{}\n{}\n{}",
        format_hyprland_binding(&general.shortcut, &format!("{command} toggle")),
        format_hyprland_binding(&general.stop_shortcut, &format!("{command} stop")),
        format_hyprland_binding(&general.mute_shortcut, &format!("{command} mute")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_those_who_need_lines_for_a_file_see_them() {
        assert_eq!(files_for("sway"), (true, false));
        assert_eq!(files_for("Hyprland"), (false, true));
        assert_eq!(files_for("ubuntu:GNOME"), (false, false));
        assert_eq!(files_for("KDE"), (false, false));
        assert_eq!(files_for("niri"), (true, true));
    }

    #[test]
    fn formats_default_sway_and_hyprland_bindings() {
        assert_eq!(
            format_sway_binding("super+shift+space", "freesky toggle"),
            "bindsym $mod+Shift+space exec freesky toggle"
        );
        assert_eq!(
            format_sway_binding("ctrl+alt+escape", "freesky stop"),
            "bindsym Control+Mod1+Escape exec freesky stop"
        );
        assert_eq!(
            format_hyprland_binding("super+shift+space", "freesky toggle"),
            "bind = SUPER SHIFT, SPACE, exec, freesky toggle"
        );
        assert_eq!(
            format_hyprland_binding("ctrl+alt+escape", "freesky stop"),
            "bind = CTRL ALT, ESCAPE, exec, freesky stop"
        );
    }

    #[test]
    fn the_lines_to_copy_hold_every_shortcut() {
        let general = General::default();
        assert_eq!(
            sway_snippet(&general, "freesky"),
            "bindsym $mod+Mod1+space exec freesky toggle\n\
             bindsym $mod+Mod1+Escape exec freesky stop\n\
             bindsym $mod+Mod1+Shift+space exec freesky mute"
        );
        assert_eq!(
            hyprland_snippet(&general, "~/.local/bin/freesky"),
            "bind = SUPER ALT, SPACE, exec, ~/.local/bin/freesky toggle\n\
             bind = SUPER ALT, ESCAPE, exec, ~/.local/bin/freesky stop\n\
             bind = SUPER ALT SHIFT, SPACE, exec, ~/.local/bin/freesky mute"
        );
    }
}
