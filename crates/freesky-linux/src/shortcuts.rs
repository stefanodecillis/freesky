//! Shortcuts that work whatever application has the keyboard.

use ashpd::{
    desktop::{
        ResponseError,
        global_shortcuts::{GlobalShortcuts, NewShortcut},
    },
    zbus,
};
use freesky_api::platform::KEY_NAMES;
use futures_util::StreamExt;
use tokio::sync::mpsc;

use crate::error::{Context, Result, failed, unsupported};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortcut {
    /// Show FreeSky, or hide it.
    Open,
    /// Stop whatever the agent is doing.
    Stop,
    /// Turn the microphone off, or on again.
    Mute,
}

/// "Open", "stop" and "mute", registered with the desktop for as long as this exists.
pub struct Shortcuts {
    presses: mpsc::Receiver<Shortcut>,
    /// What the desktop calls the keys the user ended up with, for the settings page.
    pub open: String,
    pub stop: String,
    pub mute: String,
    task: tokio::task::JoinHandle<()>,
}

impl Shortcuts {
    /// Asks for the three shortcuts, given as in the settings: `super+shift+space`. The
    /// desktop may ask the user, who may choose others. `app_id` must be the name of
    /// FreeSky's installed `.desktop` file.
    ///
    /// Fails with `Unsupported` where there is no portal for it, as on Sway. There the
    /// user binds a key to `freesky toggle` in the compositor's own configuration.
    pub async fn register(app_id: &str, open: &str, stop: &str, mute: &str) -> Result<Self> {
        let (open, stop, mute) = (trigger(open)?, trigger(stop)?, trigger(mute)?);
        let missing = || {
            unsupported(
                "this desktop has no global shortcuts for applications. \
                 Bind a key to `freesky toggle` in its own settings instead",
            )
        };
        let bus = zbus::Connection::session().await.context("could not reach the session bus")?;
        if let Ok(id) = app_id.parse() {
            // Fails for a build that is not installed. The next step then says what is wrong.
            let _ = ashpd::register_host_app_with_connection(bus.clone(), id).await;
        }
        let portal = GlobalShortcuts::with_connection(bus).await.map_err(|_| missing())?;
        let refused = |error: ashpd::Error| match error {
            ashpd::Error::Response(ResponseError::Cancelled) => failed("the shortcuts were not accepted"),
            // It gives no reason, and this is the usual one.
            ashpd::Error::Response(ResponseError::Other) => failed(
                "the desktop refused the shortcuts. It probably uses one of them already. \
                     Choose others, here and in its own settings for FreeSky",
            ),
            other => failed(format!("the desktop did not register the shortcuts: {other}")),
        };
        let session = portal.create_session(Default::default()).await.map_err(refused)?;
        let wanted = [
            NewShortcut::new("open", "Open FreeSky").preferred_trigger(open.as_str()),
            NewShortcut::new("stop", "Stop FreeSky").preferred_trigger(stop.as_str()),
            NewShortcut::new("mute", "Mute or unmute the microphone").preferred_trigger(mute.as_str()),
        ];
        let bound = portal.bind_shortcuts(&session, &wanted, None, Default::default()).await;
        let bound = match bound.and_then(|request| request.response()) {
            Ok(bound) => bound.shortcuts().to_vec(),
            // GNOME 48 forgets to say that it worked, so ask what it has registered.
            Err(ashpd::Error::Response(ResponseError::Other)) => {
                let listed = portal.list_shortcuts(&session, Default::default()).await;
                let listed = listed.and_then(|request| request.response()).map_err(refused)?.shortcuts().to_vec();
                if listed.is_empty() {
                    return Err(failed("the desktop did not register the shortcuts and gave no reason"));
                }
                listed
            }
            Err(error) => return Err(refused(error)),
        };
        let described = |id| {
            let found = bound.iter().find(|shortcut| shortcut.id() == id);
            found.map(|shortcut| shortcut.trigger_description().to_owned()).unwrap_or_default()
        };
        let (open, stop, mute) = (described("open"), described("stop"), described("mute"));

        let (sender, presses) = mpsc::channel(8);
        let (listening, ready) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            // The registration lasts as long as the session does.
            let _session = session;
            let Ok(activated) = portal.receive_activated().await else { return };
            let mut activated = Box::pin(activated);
            let _ = listening.send(());
            while let Some(press) = activated.next().await {
                let shortcut = match press.shortcut_id() {
                    "open" => Shortcut::Open,
                    "stop" => Shortcut::Stop,
                    "mute" => Shortcut::Mute,
                    _ => continue,
                };
                if sender.send(shortcut).await.is_err() {
                    break;
                }
            }
        });
        ready.await.map_err(|_| failed("the desktop does not say when a shortcut is pressed"))?;
        Ok(Self { presses, open, stop, mute, task })
    }

    /// Waits for the next press. `None` once the desktop has taken the shortcuts away.
    pub async fn next(&mut self) -> Option<Shortcut> {
        self.presses.recv().await
    }
}

impl Drop for Shortcuts {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// From the names FreeSky uses to those of the shortcuts specification.
fn trigger(shortcut: &str) -> Result<String> {
    let bad = |what: &str| failed(format!("{shortcut} is not a shortcut: {what}"));
    let names: Vec<_> = shortcut.split('+').map(str::trim).collect();
    let (key, modifiers) = names.split_last().expect("splitting gives at least one part");
    let mut parts = Vec::new();
    for modifier in modifiers {
        parts.push(match *modifier {
            "ctrl" | "mod" => "CTRL",
            "alt" => "ALT",
            "shift" => "SHIFT",
            "super" => "LOGO",
            other => return Err(bad(&format!("{other} cannot be held"))),
        });
    }
    let key = match *key {
        "enter" => "Return".into(),
        "tab" => "Tab".into(),
        "escape" => "Escape".into(),
        "backspace" => "BackSpace".into(),
        "delete" => "Delete".into(),
        "insert" => "Insert".into(),
        "up" => "Up".into(),
        "down" => "Down".into(),
        "left" => "Left".into(),
        "right" => "Right".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        "page_up" => "Page_Up".into(),
        "page_down" => "Page_Down".into(),
        "print_screen" => "Print".into(),
        "menu" => "Menu".into(),
        "space" => "space".into(),
        "mod" | "ctrl" | "alt" | "shift" | "super" | "caps_lock" => return Err(bad("it needs a key as well")),
        function if KEY_NAMES.contains(&function) => function.to_uppercase(),
        other => {
            let mut chars = other.chars();
            match (chars.next(), chars.next()) {
                (Some(ch), None) if !ch.is_whitespace() => {
                    let sym = xkbcommon::xkb::utf32_to_keysym(ch.to_ascii_lowercase().into());
                    xkbcommon::xkb::keysym_get_name(sym)
                }
                _ => return Err(bad(&format!("there is no key called {other}"))),
            }
        }
    };
    let mut parts: Vec<String> = parts.into_iter().map(str::to_owned).collect();
    parts.push(key);
    Ok(parts.join("+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_are_translated_for_the_portal() {
        let general = freesky_api::config::General::default();
        assert_eq!(trigger(&general.shortcut).unwrap(), "LOGO+ALT+space");
        assert_eq!(trigger(&general.stop_shortcut).unwrap(), "LOGO+ALT+Escape");
        assert_eq!(trigger(&general.mute_shortcut).unwrap(), "LOGO+ALT+SHIFT+space");
        assert_eq!(trigger("ctrl + F".to_lowercase().as_str()).unwrap(), "CTRL+f");
        assert_eq!(trigger("super+f11").unwrap(), "LOGO+F11");
        assert_eq!(trigger("ctrl+.").unwrap(), "CTRL+period");
        for wrong in ["", "ctrl+shift", "hyper+a", "ctrl+nothing", "a+b"] {
            assert!(trigger(wrong).is_err(), "{wrong}");
        }
    }
}
