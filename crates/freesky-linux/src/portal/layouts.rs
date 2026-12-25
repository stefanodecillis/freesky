//! Which of the user's keyboard layouts is active. The portals do not say.

use std::{
    process::Command,
    sync::Mutex,
    time::{Duration, Instant},
};

use super::Desktop;
use crate::keys::UserLayout;

pub struct Layouts {
    desktop: Desktop,
    bus: zbus::Connection,
    /// The last answer, for a short while: a sentence is many characters.
    known: Mutex<Option<(Instant, Option<u32>)>>,
}

impl Layouts {
    pub fn new(desktop: Desktop, bus: zbus::Connection) -> Self {
        Self { desktop, bus, known: Mutex::default() }
    }

    pub async fn active(&self, layout: &UserLayout) -> Option<u32> {
        if layout.group_count() <= 1 {
            return Some(0);
        }
        if let Some((when, group)) = *self.known.lock().unwrap()
            && when.elapsed() < Duration::from_secs(1)
        {
            return group;
        }
        let group = match self.desktop {
            Desktop::Gnome { .. } => {
                let source = tokio::task::spawn_blocking(gnome_source).await.ok().flatten();
                source.and_then(|(layout_name, variant)| layout.group_of(&layout_name, &variant))
            }
            Desktop::Kde => {
                let answer = self
                    .bus
                    .call_method(
                        Some("org.kde.keyboard"),
                        "/Layouts",
                        Some("org.kde.KeyboardLayouts"),
                        "getLayout",
                        &(),
                    )
                    .await;
                answer.ok().and_then(|answer| answer.body().deserialize().ok())
            }
            Desktop::Other => None,
        };
        *self.known.lock().unwrap() = Some((Instant::now(), group));
        group
    }
}

/// GNOME keeps its input sources in order of use, so the first is the active one.
fn gnome_source() -> Option<(String, String)> {
    let read = |key| {
        let output = Command::new("gsettings").args(["get", "org.gnome.desktop.input-sources", key]).output().ok()?;
        first_source(&String::from_utf8(output.stdout).ok()?)
    };
    read("mru-sources").or_else(|| read("sources"))
}

/// From `[('xkb', 'us+intl'), ('ibus', 'libpinyin')]`.
fn first_source(text: &str) -> Option<(String, String)> {
    let mut quoted = text.split('\'').skip(1).step_by(2);
    let (kind, id) = (quoted.next()?, quoted.next()?);
    let (layout, variant) = id.split_once('+').unwrap_or((id, ""));
    (kind == "xkb").then(|| (layout.to_owned(), variant.to_owned()))
}

/// The keyboard light is the only place an ordinary program can see Caps Lock.
pub fn caps_lock() -> bool {
    let lights = std::fs::read_dir("/sys/class/leds").into_iter().flatten().flatten();
    lights
        .filter(|light| light.file_name().to_string_lossy().ends_with("::capslock"))
        .any(|light| std::fs::read_to_string(light.path().join("brightness")).is_ok_and(|value| !value.trim().eq("0")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_input_source_is_the_active_one() {
        let source = |text| first_source(text).map(|(layout, variant)| format!("{layout}/{variant}"));
        assert_eq!(source("[('xkb', 'us+intl'), ('xkb', 'it')]").as_deref(), Some("us/intl"));
        assert_eq!(source("[('xkb', 'it')]").as_deref(), Some("it/"));
        assert_eq!(source("[('ibus', 'libpinyin')]"), None);
        assert_eq!(source("@a(ss) []"), None);
    }
}
