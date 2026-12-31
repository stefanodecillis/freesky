//! A row that shows a shortcut, and takes the next keys pressed for a new one.

use std::{cell::RefCell, rc::Rc};

use gtk4::{gdk, glib, prelude::*};
use libadwaita::prelude::*;

use crate::strings;

pub struct ShortcutRow {
    pub row: libadwaita::ActionRow,
    keys: gtk4::Label,
    shortcut: Rc<RefCell<String>>,
}

impl ShortcutRow {
    /// `refused`: why these keys cannot be had, if so.
    pub fn new(
        title: &str,
        refused: impl Fn(&str) -> Option<&'static str> + 'static,
        on_change: impl Fn(String) + 'static,
    ) -> Self {
        let keys = gtk4::Label::new(None);
        keys.add_css_class("freesky-keys");
        keys.set_valign(gtk4::Align::Center);
        let row = libadwaita::ActionRow::builder().title(title).activatable(true).build();
        row.set_tooltip_text(Some(strings::SHORTCUTS_CHANGE));
        row.add_suffix(&keys);
        let (refused, on_change) = (Rc::new(refused), Rc::new(on_change));
        row.connect_activated(move |row| ask(row, refused.clone(), on_change.clone()));
        Self { row, keys, shortcut: Rc::default() }
    }

    pub fn show(&self, shortcut: &str) {
        if self.shortcut.replace(shortcut.into()) != shortcut {
            self.keys.set_text(&strings::keys(shortcut));
        }
    }
}

fn ask(
    row: &libadwaita::ActionRow,
    refused: Rc<impl Fn(&str) -> Option<&'static str> + 'static>,
    on_change: Rc<impl Fn(String) + 'static>,
) {
    let dialog = libadwaita::AlertDialog::new(Some(&row.title()), Some(strings::SHORTCUTS_PRESS));
    dialog.add_response("cancel", strings::CANCEL);
    let pressed = gtk4::EventControllerKey::new();
    pressed.set_propagation_phase(gtk4::PropagationPhase::Capture);
    pressed.connect_key_pressed({
        let dialog = dialog.downgrade();
        move |_, key, code, held| {
            let Some(dialog) = dialog.upgrade() else { return glib::Propagation::Proceed };
            // The sign on the key itself: with Shift a digit would be another.
            let level =
                |(place, key): (gdk::KeymapKey, gdk::Key)| (place.group() == 0 && place.level() == 0).then_some(key);
            let plain = dialog.display().map_keycode(code).into_iter().flatten().find_map(level);
            match shortcut_of(plain.unwrap_or(key), held) {
                Some(shortcut) => match refused(&shortcut) {
                    Some(why) => {
                        dialog.set_body(why);
                        dialog.upcast_ref::<gtk4::Widget>().announce(why, gtk4::AccessibleAnnouncementPriority::High);
                    }
                    None => {
                        on_change(shortcut);
                        dialog.close();
                    }
                },
                // It gives up without closing anything else.
                None if key == gdk::Key::Escape => {
                    dialog.close();
                }
                // A modifier on its way to a shortcut, or a letter that would only be typed.
                None => {
                    let is_sign = key.to_unicode().is_some_and(|sign| !sign.is_control());
                    if is_sign && key != gdk::Key::space {
                        dialog.set_body(strings::SHORTCUTS_NEEDS);
                        let words = strings::SHORTCUTS_NEEDS;
                        dialog.upcast_ref::<gtk4::Widget>().announce(words, gtk4::AccessibleAnnouncementPriority::High);
                    }
                    return glib::Propagation::Proceed;
                }
            }
            glib::Propagation::Stop
        }
    });
    dialog.add_controller(pressed);
    dialog.present(Some(row));
}

/// GNOME accepts these without an error and then never reports a press, see `docs/linux.md`.
pub fn is_kept_by_gnome(shortcut: &str) -> bool {
    let is_gnome = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|name| name.to_uppercase().contains("GNOME"));
    let kept = [
        "super+space",
        "super+shift+space",
        "ctrl+alt+escape",
        "super+tab",
        "super+shift+tab",
        "alt+tab",
        "alt+shift+tab",
        "alt+escape",
        "alt+space",
        "alt+f2",
        "alt+f4",
        "ctrl+alt+delete",
        "super+l",
        "super+d",
        "super+a",
        "super+v",
        "super+s",
    ];
    is_gnome && kept.contains(&shortcut)
}

/// As it stands in the settings. `None` if it would type something: a shortcut for the whole desktop needs
/// Super, Control or Alt.
fn shortcut_of(key: gdk::Key, held: gdk::ModifierType) -> Option<String> {
    let modifiers = [
        (gdk::ModifierType::SUPER_MASK, "super"),
        (gdk::ModifierType::CONTROL_MASK, "ctrl"),
        (gdk::ModifierType::ALT_MASK, "alt"),
        (gdk::ModifierType::SHIFT_MASK, "shift"),
    ];
    let mut parts: Vec<String> =
        modifiers.iter().filter(|(mask, _)| held.contains(*mask)).map(|(_, name)| name.to_string()).collect();
    if parts.iter().all(|name| name == "shift") {
        return None;
    }
    let name = match key.name()?.as_str() {
        "Return" | "KP_Enter" => "enter".into(),
        "ISO_Left_Tab" => "tab".into(),
        "Page_Up" => "page_up".into(),
        "Page_Down" => "page_down".into(),
        name @ ("space" | "Escape" | "Tab" | "BackSpace" | "Delete" | "Up" | "Down" | "Left" | "Right" | "Home"
        | "End") => name.to_lowercase(),
        name if name.strip_prefix('F').is_some_and(|n| n.parse::<u8>().is_ok()) => name.to_lowercase(),
        // It separates the keys in the settings file. What has no letter is a modifier.
        _ => key
            .to_lower()
            .to_unicode()
            .filter(|sign| !sign.is_control() && !sign.is_whitespace() && *sign != '+')?
            .into(),
    };
    parts.push(name);
    Some(parts.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_become_a_shortcut_as_it_stands_in_the_settings() {
        use gdk::{Key, ModifierType as Held};
        let (sup, alt, shift) = (Held::SUPER_MASK, Held::ALT_MASK, Held::SHIFT_MASK);
        for (key, held, wanted) in [
            (Key::space, sup | alt, Some("super+alt+space")),
            (Key::K, Held::CONTROL_MASK | shift, Some("ctrl+shift+k")),
            (Key::ISO_Left_Tab, alt | shift, Some("alt+shift+tab")),
            (Key::F5, sup, Some("super+f5")),
            (Key::k, shift, None),
            (Key::Escape, Held::empty(), None),
            (Key::Super_L, sup, None),
            (Key::plus, sup, None),
        ] {
            assert_eq!(shortcut_of(key, held).as_deref(), wanted, "{key:?}");
        }
    }
}
