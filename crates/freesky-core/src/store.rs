//! What survives a restart: settings, and what is kept about the user. Keys are not here,
//! they live in the system's credential store.

use std::{
    collections::BTreeMap,
    fs,
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    sync::Mutex,
};

use freesky_api::{
    Config,
    config::{ModelRef, Telemetry, UsageLevel},
    protocol::MemoryEntry,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::consent::on_one_line;

const SETTINGS: &str = "config.toml";
const MEMORY: &str = "memory.toml";
/// Where earlier versions kept notes that nobody could see.
const OLD_NOTES: &str = "memory.md";
/// So many of them are taken over. The others would leave no room for anything new.
const MOST_OLD_NOTES: usize = 20;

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
    memory: Mutex<Kept>,
}

/// As on disk.
#[derive(Default)]
struct Kept {
    entries: Vec<MemoryEntry>,
    /// Never used twice while we run: the agent and the windows may still mean the old one.
    next_id: u64,
    unreadable: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct MemoryFile {
    #[serde(default)]
    entries: Vec<MemoryEntry>,
}

/// What to tell the user, and what they can do.
pub(crate) type Trouble = (String, Option<String>);

struct Loaded<T> {
    /// `None` if there is no such file, or nothing to be made of it.
    value: Option<T>,
    trouble: Option<Trouble>,
    /// Why it must not be replaced.
    unreadable: Option<String>,
}

/// `what`: "The settings".
fn load<T: DeserializeOwned>(path: &Path, what: &str) -> Loaded<T> {
    let text = match fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == ErrorKind::NotFound => return Loaded { value: None, trouble: None, unreadable: None },
        Err(e) => {
            let trouble = format!("{what} in {} could not be read: {e}.", path.display());
            let hint =
                "FreeSky goes on without and saves nothing there until the file is readable and FreeSky restarts.";
            return Loaded {
                value: None,
                trouble: Some((trouble, Some(hint.into()))),
                unreadable: Some(e.to_string()),
            };
        }
    };
    // Only the position and kind of the error: the text around it may be private.
    let reason = match text.and_then(|text| toml::from_str(&text).map_err(|e| e.message().to_string())) {
        Ok(value) => return Loaded { value: Some(value), trouble: None, unreadable: None },
        Err(reason) => reason,
    };
    let (trouble, unreadable) = match set_aside(path) {
        Ok(kept) => {
            let hint = format!("The old file is now {}.", kept.display());
            ((format!("{what} were damaged ({reason}), so FreeSky started without them."), Some(hint)), None)
        }
        Err(e) => {
            let hint = format!("Repair or remove {} and restart FreeSky.", path.display());
            let message = format!("{what} are damaged ({reason}) and could not be moved aside: {e}.");
            ((message, Some(hint)), Some(e.to_string()))
        }
    };
    Loaded { value: None, trouble: Some(trouble), unreadable }
}

impl Store {
    pub fn open(dir: PathBuf) -> (Self, Config, Vec<Trouble>) {
        let settings = load(&dir.join(SETTINGS), "The settings");
        let memory = load::<MemoryFile>(&dir.join(MEMORY), "The entries of the memory");
        let is_new = memory.value.is_none() && memory.trouble.is_none();
        let entries = memory.value.unwrap_or_default().entries;
        let next_id = entries.iter().map(|entry| entry.id).max().unwrap_or(0) + 1;
        let kept = Kept { entries, next_id, unreadable: memory.unreadable };
        let store = Self { dir, unreadable: settings.unreadable, memory: Mutex::new(kept) };
        let mut troubles: Vec<Trouble> = settings.trouble.clone().into_iter().chain(memory.trouble).collect();
        if is_new && let Err(e) = store.take_over_old_notes() {
            troubles.push((format!("The notes of an earlier version could not be taken over. {e}"), None));
        }
        // The user may have said that nothing is to be sent, and that is among what was lost.
        let lost = settings.trouble.is_some();
        let mut config: Config = settings.value.unwrap_or_default();
        if lost {
            config.telemetry = Telemetry { usage: UsageLevel::Off, ..config.telemetry };
        }
        (store, config, troubles)
    }

    pub fn save(&self, config: &Config) -> Result<(), String> {
        if let Some(reason) = &self.unreadable {
            return Err(format!("the existing settings could not be read ({reason}) and would be lost"));
        }
        let text = toml::to_string_pretty(config).map_err(|e| e.to_string())?;
        self.write(SETTINGS, &text).map_err(|e| e.to_string())
    }

    pub fn accounts(&self) -> Accounts {
        let text = fs::read_to_string(self.dir.join("accounts.toml")).unwrap_or_default();
        toml::from_str(&text).unwrap_or_default()
    }

    pub fn save_accounts(&self, accounts: &Accounts) -> Result<(), String> {
        let text = toml::to_string_pretty(accounts).map_err(|e| e.to_string())?;
        self.write("accounts.toml", &text).map_err(|e| e.to_string())
    }

    pub fn memory(&self) -> Vec<MemoryEntry> {
        self.memory.lock().unwrap().entries.clone()
    }

    /// A new entry, or another text for an old one, which stays in its place.
    pub fn save_memory(&self, id: Option<u64>, text: &str, learned: bool) -> Result<(), String> {
        // One line without unseen characters: an entry must not look like several, or like another.
        let text = on_one_line(text, usize::MAX);
        if text.is_empty() {
            return Err("There is nothing to remember.".into());
        }
        if text.chars().count() > MemoryEntry::LONGEST {
            return Err(format!("An entry of the memory can have {} characters at most.", MemoryEntry::LONGEST));
        }
        self.change_memory(|entries, next_id| {
            let place = match id {
                Some(id) => Some(entries.iter().position(|entry| entry.id == id).ok_or("This entry is gone.")?),
                None => None,
            };
            if entries.iter().enumerate().any(|(n, entry)| Some(n) != place && entry.text == text) {
                return Err("The memory holds that already.".into());
            }
            match place {
                Some(place) => (entries[place].text, entries[place].learned) = (text, learned),
                None if entries.len() >= MemoryEntry::MOST => {
                    return Err(format!("The memory is full: {} entries. Remove one first.", MemoryEntry::MOST));
                }
                None => {
                    entries.push(MemoryEntry { id: *next_id, text, learned });
                    *next_id += 1;
                }
            }
            Ok(())
        })
    }

    pub fn remove_memory(&self, id: u64) -> Result<(), String> {
        self.change_memory(|entries, _| {
            entries.retain(|entry| entry.id != id);
            Ok(())
        })
    }

    pub fn clear_memory(&self) -> Result<(), String> {
        self.change_memory(|entries, _| {
            entries.clear();
            Ok(())
        })
    }

    fn change_memory(
        &self,
        change: impl FnOnce(&mut Vec<MemoryEntry>, &mut u64) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut kept = self.memory.lock().unwrap();
        if let Some(reason) = &kept.unreadable {
            return Err(format!("The memory could not be read ({reason}), and changing it would lose what it holds."));
        }
        let (mut entries, mut next_id) = (kept.entries.clone(), kept.next_id);
        change(&mut entries, &mut next_id)?;
        let file = MemoryFile { entries };
        let failed = |e: String| format!("The memory could not be saved: {e}.");
        let text = toml::to_string_pretty(&file).map_err(|e| failed(e.to_string()))?;
        self.write(MEMORY, &text).map_err(|e| failed(e.to_string()))?;
        (kept.entries, kept.next_id) = (file.entries, next_id);
        Ok(())
    }

    /// The user can see and remove them now, and none is used before they switch the memory on.
    fn take_over_old_notes(&self) -> Result<(), String> {
        let path = self.dir.join(OLD_NOTES);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("{e}.")),
        };
        let mut notes: Vec<String> = Vec::new();
        for note in text.lines().filter_map(|line| line.strip_prefix("- ")) {
            let note = on_one_line(note, MemoryEntry::LONGEST);
            notes.retain(|old| *old != note);
            notes.extend(Some(note).filter(|note| !note.is_empty()));
        }
        notes.drain(..notes.len().saturating_sub(MOST_OLD_NOTES));
        self.change_memory(|entries, next_id| {
            entries.extend((*next_id..).zip(notes).map(|(id, text)| MemoryEntry { id, text, learned: true }));
            *next_id += entries.len() as u64;
            Ok(())
        })?;
        fs::remove_file(path).map_err(|e| format!("{e}."))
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

/// `config.toml` becomes `config.damaged-1.toml`.
fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let kept = (1..)
        .map(|n| path.with_file_name(format!("{name}.damaged-{n}.toml")))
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
        if provider.id == ModelRef::ON_DEVICE {
            return Err(format!("A provider cannot be called \"{}\".", provider.id));
        }
        if config.providers[..i].iter().any(|other| other.id == provider.id) {
            return Err(format!("Two providers are called \"{}\".", provider.id));
        }
    }
    // This computer listens, and does nothing else by itself.
    let transcriber = config.transcriber.as_ref().filter(|model| !model.is_on_device());
    let chosen = [Some(&config.agent), config.live.as_ref(), transcriber];
    for model in chosen.into_iter().flatten().filter(|m| !m.provider.is_empty()) {
        if !config.providers.iter().any(|p| p.id == model.provider) {
            return Err(format!("The provider \"{}\" is selected but not set up.", model.provider));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use freesky_api::config::{UpdateChannel, WorkingAnimation};

    use super::*;

    #[test]
    fn settings_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let (store, mut config, trouble) = Store::open(dir.path().join("new"));
        assert!(trouble.is_empty() && config == Config::default());
        config.control.max_turns = 7;
        store.save(&config).unwrap();
        assert_eq!(Store::open(dir.path().join("new")).1, config);
        assert_eq!(fs::read_dir(dir.path().join("new")).unwrap().count(), 1, "no temporary file is left");
    }

    #[test]
    fn what_a_newer_version_has_written_costs_one_choice_and_not_all() {
        let dir = tempfile::tempdir().unwrap();
        let write = |text: &str| fs::write(dir.path().join("config.toml"), text).unwrap();
        write(
            "[general]\nonboarded = true\nworking_animation = \"comet\"\n[control]\naction_speed = \"warp\"\n\
             model_speed = \"warp\"\nmax_turns = 7\n[updates]\nautomatic = false\nchannel = \"hourly\"\n",
        );
        let (_, config, trouble) = Store::open(dir.path().into());
        assert!(trouble.is_empty(), "{trouble:?}");
        let mut expected = Config::default();
        (expected.general.onboarded, expected.control.max_turns, expected.updates.automatic) = (true, 7, false);
        assert_eq!(config, expected);
        write("[general]\nworking_animation = \"eye\"\n[updates]\nchannel = \"nightly\"\n");
        let config = Store::open(dir.path().into()).1;
        assert_eq!(
            (config.general.working_animation, config.updates.channel),
            (WorkingAnimation::Eye, UpdateChannel::Nightly)
        );
        // What FreeSky may do without a question is not guessed.
        write("[telemetry]\nusage = \"some\"\n");
        assert_eq!(Store::open(dir.path().into()).2.len(), 1);
    }

    #[test]
    fn a_damaged_file_is_kept_and_reported() {
        let dir = tempfile::tempdir().unwrap();
        for n in 1..=2 {
            fs::write(dir.path().join("config.toml"), format!("broken {n}")).unwrap();
            let (store, config, trouble) = Store::open(dir.path().into());
            assert!(trouble[0].1.as_ref().unwrap().contains(&format!("config.damaged-{n}.toml")));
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
        assert!(!trouble.is_empty());
        assert!(store.save(&config).is_err());
        assert!(dir.path().join("config.toml").is_dir());
    }

    fn texts(store: &Store) -> Vec<String> {
        store.memory().into_iter().map(|entry| entry.text).collect()
    }

    #[test]
    fn entries_can_be_added_changed_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().into()).0;
        store.save_memory(None, "Uses\n- Chrome \u{202e}", true).unwrap();
        store.save_memory(None, "Name: Ada", false).unwrap();
        assert_eq!(texts(&store), ["Uses - Chrome", "Name: Ada"]);
        let [first, second] = store.memory().try_into().unwrap();
        assert!(first.learned && !second.learned);
        // Whoever changes it has written it.
        store.save_memory(Some(first.id), "Uses Helium", false).unwrap();
        assert_eq!(store.memory()[0], MemoryEntry { id: first.id, text: "Uses Helium".into(), learned: false });
        assert!(store.save_memory(None, "Name:  Ada", true).is_err() && store.save_memory(None, " \n", false).is_err());
        assert!(store.save_memory(None, &"x".repeat(MemoryEntry::LONGEST + 1), false).is_err());
        assert_eq!(Store::open(dir.path().into()).0.memory(), store.memory(), "it survives a restart");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.path().join(MEMORY)).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "nobody else on this computer can read it");
        }

        store.remove_memory(second.id).unwrap();
        store.save_memory(None, "Name: Eva", false).unwrap();
        assert_ne!(store.memory()[1].id, second.id);
        assert!(store.save_memory(Some(second.id), "Name: Ida", false).is_err(), "it means the one that is gone");
        store.clear_memory().unwrap();
        assert!(store.memory().is_empty() && Store::open(dir.path().into()).0.memory().is_empty());
    }

    #[test]
    fn a_full_memory_loses_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path().into()).0;
        for n in 0..MemoryEntry::MOST {
            store.save_memory(None, &format!("Entry {n}"), true).unwrap();
        }
        assert!(store.save_memory(None, "One more", false).unwrap_err().contains("full"));
        let last = store.memory().last().unwrap().id;
        store.save_memory(Some(last), "Another", false).unwrap();
        assert_eq!((texts(&store).len(), texts(&store)[0].as_str()), (MemoryEntry::MOST, "Entry 0"));
    }

    #[test]
    fn a_damaged_memory_is_kept_and_an_unreadable_one_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(MEMORY), "Name: Ada").unwrap();
        let (store, _, trouble) = Store::open(dir.path().into());
        assert!(trouble[0].1.as_ref().unwrap().contains("memory.damaged-1.toml"));
        store.save_memory(None, "Name: Eva", false).unwrap();
        assert_eq!(fs::read_to_string(dir.path().join("memory.damaged-1.toml")).unwrap(), "Name: Ada");

        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(MEMORY)).unwrap();
        let (store, _, trouble) = Store::open(dir.path().into());
        assert_eq!(trouble.len(), 1);
        assert!(store.save_memory(None, "Name: Eva", false).is_err() && store.memory().is_empty());
    }

    #[test]
    fn notes_of_an_earlier_version_are_taken_over_once() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join(OLD_NOTES);
        let notes: String = (1..=100).map(|n| format!("- Note {n}\n")).collect();
        fs::write(&old, notes).unwrap();
        let store = Store::open(dir.path().into()).0;
        assert_eq!(texts(&store).len(), MOST_OLD_NOTES, "there is room for more");
        assert_eq!(texts(&store).last().unwrap(), "Note 100");
        assert!(store.memory().iter().all(|entry| entry.learned) && !old.exists());
        store.clear_memory().unwrap();
        assert!(Store::open(dir.path().into()).0.memory().is_empty());
    }

    #[test]
    #[cfg(unix)]
    fn notes_that_cannot_be_taken_over_stay_where_they_are() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(OLD_NOTES), "- Note\n").unwrap();
        let may_write = |yes| fs::Permissions::from_mode(if yes { 0o700 } else { 0o500 });
        fs::set_permissions(dir.path(), may_write(false)).unwrap();
        let (store, _, trouble) = Store::open(dir.path().into());
        fs::set_permissions(dir.path(), may_write(true)).unwrap();
        // Whoever may do everything can write there all the same.
        if store.memory().is_empty() {
            assert!(trouble[0].0.contains("could not be taken over") && dir.path().join(OLD_NOTES).exists());
        }
    }
}
