//! What survives a restart: settings and the agent's notes. Keys are not here,
//! they live in the system's credential store.

use std::{
    collections::BTreeMap,
    fs,
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

use freesky_api::Config;
use serde::{Deserialize, Serialize};

const MAX_NOTES: usize = 100;
const MAX_NOTE_CHARS: usize = 300;

/// What is known about the user's accounts and is no secret.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Accounts {
    /// Tells this computer from the user's others.
    pub host: String,
    pub registrations: BTreeMap<String, String>,
}

pub(crate) struct Store {
    dir: PathBuf,
    /// Set when the settings on disk could not be read, so that they are not replaced unseen.
    unreadable: Option<String>,
    notes: Mutex<()>,
}

/// What to tell the user, and what they can do.
pub(crate) type Trouble = (String, Option<String>);

impl Store {
    pub fn open(dir: PathBuf) -> (Self, Config, Option<Trouble>) {
        let path = dir.join("config.toml");
        let mut store = Self { dir, unreadable: None, notes: Mutex::default() };
        let text = match fs::read(&path) {
            Ok(bytes) => String::from_utf8(bytes).map_err(|e| e.to_string()),
            Err(e) if e.kind() == ErrorKind::NotFound => return (store, Config::default(), None),
            Err(e) => {
                store.unreadable = Some(e.to_string());
                let trouble = format!("The settings in {} could not be read: {e}.", path.display());
                let hint = "Defaults are used and nothing is saved until the file is readable and FreeSky restarts.";
                return (store, Config::default(), Some((trouble, Some(hint.into()))));
            }
        };
        // Only the position and kind of the error: the text around it may be private.
        match text.and_then(|text| toml::from_str(&text).map_err(|e| e.message().to_string())) {
            Ok(config) => (store, config, None),
            Err(reason) => {
                let trouble = match set_aside(&path) {
                    Ok(kept) => (
                        format!("The settings file was damaged ({reason}), so FreeSky started with defaults."),
                        Some(format!("Your old settings are in {}.", kept.display())),
                    ),
                    Err(e) => {
                        store.unreadable = Some(e.to_string());
                        (
                            format!("The settings file is damaged ({reason}) and could not be moved aside: {e}."),
                            Some(format!("Repair or remove {} and restart FreeSky.", path.display())),
                        )
                    }
                };
                (store, Config::default(), Some(trouble))
            }
        }
    }

    pub fn save(&self, config: &Config) -> Result<(), String> {
        if let Some(reason) = &self.unreadable {
            return Err(format!("the existing settings could not be read ({reason}) and would be lost"));
        }
        let text = toml::to_string_pretty(config).map_err(|e| e.to_string())?;
        self.write("config.toml", &text).map_err(|e| e.to_string())
    }

    pub fn accounts(&self) -> Accounts {
        let text = fs::read_to_string(self.dir.join("accounts.toml")).unwrap_or_default();
        toml::from_str(&text).unwrap_or_default()
    }

    pub fn save_accounts(&self, accounts: &Accounts) -> Result<(), String> {
        let text = toml::to_string_pretty(accounts).map_err(|e| e.to_string())?;
        self.write("accounts.toml", &text).map_err(|e| e.to_string())
    }

    pub fn notes(&self) -> Vec<String> {
        let text = fs::read_to_string(self.dir.join("memory.md")).unwrap_or_default();
        text.lines().filter_map(|line| line.strip_prefix("- ")).map(String::from).collect()
    }

    pub fn remember(&self, note: &str) -> Result<(), String> {
        // One line each: a note must not be able to look like several.
        let note: String = note.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NOTE_CHARS).collect();
        if note.is_empty() {
            return Err("There is nothing to remember.".into());
        }
        let _writing = self.notes.lock().unwrap();
        let mut notes = self.notes();
        notes.retain(|old| *old != note);
        notes.push(note);
        let from = notes.len().saturating_sub(MAX_NOTES);
        let text: String = notes[from..].iter().map(|note| format!("- {note}\n")).collect();
        self.write("memory.md", &text).map_err(|e| format!("The note could not be saved: {e}."))
    }

    pub fn forget_notes(&self) -> Result<(), String> {
        let _writing = self.notes.lock().unwrap();
        match fs::remove_file(self.dir.join("memory.md")) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }

    /// Readers see the old file or the new one, never half of it.
    fn write(&self, name: &str, text: &str) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.dir)?;
        file.write_all(text.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(self.dir.join(name))?;
        Ok(())
    }
}

fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let kept = (1..)
        .map(|n| path.with_file_name(format!("config.damaged-{n}.toml")))
        .find(|path| !path.exists())
        .expect("some number is free");
    fs::rename(path, &kept)?;
    Ok(kept)
}

/// Rejects settings that would later fail in a confusing way.
pub(crate) fn check(config: &Config) -> Result<(), String> {
    for (i, provider) in config.providers.iter().enumerate() {
        if provider.id.trim().is_empty() {
            return Err("A provider has no name.".into());
        }
        if config.providers[..i].iter().any(|other| other.id == provider.id) {
            return Err(format!("Two providers are called \"{}\".", provider.id));
        }
    }
    let chosen = [Some(&config.agent), config.live.as_ref(), config.transcriber.as_ref()];
    for model in chosen.into_iter().flatten().filter(|m| !m.provider.is_empty()) {
        if !config.providers.iter().any(|p| p.id == model.provider) {
            return Err(format!("The provider \"{}\" is selected but not set up.", model.provider));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let (store, mut config, trouble) = Store::open(dir.path().join("new"));
        assert!(trouble.is_none() && config == Config::default());
        config.control.max_turns = 7;
        store.save(&config).unwrap();
        assert_eq!(Store::open(dir.path().join("new")).1, config);
        assert_eq!(fs::read_dir(dir.path().join("new")).unwrap().count(), 1, "no temporary file is left");
    }

    #[test]
    fn a_damaged_file_is_kept_and_reported() {
        let dir = tempfile::tempdir().unwrap();
        for n in 1..=2 {
            fs::write(dir.path().join("config.toml"), format!("broken {n}")).unwrap();
            let (store, config, trouble) = Store::open(dir.path().into());
            assert!(trouble.unwrap().1.unwrap().contains(&format!("config.damaged-{n}.toml")));
            store.save(&config).unwrap();
            assert_eq!(
                fs::read_to_string(dir.path().join(format!("config.damaged-{n}.toml"))).unwrap(),
                format!("broken {n}")
            );
        }
    }

    #[test]
    fn an_unreadable_file_is_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("config.toml")).unwrap();
        let (store, config, trouble) = Store::open(dir.path().into());
        assert!(trouble.is_some());
        assert!(store.save(&config).is_err());
        assert!(dir.path().join("config.toml").is_dir());
    }

    #[test]
    fn notes_are_single_lines_bounded_and_deletable() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().into()).0;
        store.remember("uses\n- dark mode").unwrap();
        store.remember("uses - dark mode").unwrap();
        assert_eq!(store.notes(), ["uses - dark mode"]);
        assert!(store.remember(" \n").is_err());
        for n in 0..MAX_NOTES + 5 {
            store.remember(&format!("{n} {}", "x".repeat(1000))).unwrap();
        }
        assert_eq!(store.notes().len(), MAX_NOTES);
        assert!(store.notes().iter().all(|n| n.chars().count() <= MAX_NOTE_CHARS));
        store.forget_notes().unwrap();
        store.forget_notes().unwrap();
        assert!(store.notes().is_empty());
    }
}
