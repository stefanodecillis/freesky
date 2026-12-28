//! Which browsers let others in. Those of the Chromium family do once the user has switched that on, under
//! `chrome://inspect/#remote-debugging`, and then ask at every new connection.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use crate::apps::App;

/// Where in the user's folder browsers keep their profiles, each `*` one level.
const PLACES: &[&str] = &[
    ".config/*",
    ".config/*/*",
    ".var/app/*/config/*",
    ".var/app/*/config/*/*",
    "snap/*/common/*",
    "snap/*/current/.config/*",
];

/// Browsers of this family, by the name of their program or their entry.
const FAMILY: &[&str] =
    &["brave", "chrome", "chromium", "edge", "helium", "iridium", "opera", "thorium", "vivaldi", "yandex"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Door {
    pub port: u16,
    pub path: String,
    /// What it may be called: the folder of its profile, its program.
    names: Vec<String>,
}

impl Door {
    pub fn belongs_to(&self, app: &App) -> bool {
        let theirs = app.names();
        let same = |ours: &str, theirs: &str| {
            let (ours, theirs) = (plain(ours), plain(theirs));
            ours == theirs || theirs.starts_with(&format!("{ours}-"))
        };
        self.names.iter().any(|ours| theirs.iter().any(|theirs| same(ours, theirs)))
    }
}

/// Chrome's folder is `google-chrome`, Brave's `Brave-Browser`, and its entry `brave-browser`.
fn plain(name: &str) -> String {
    let name = name.to_lowercase().replace([' ', '_'], "-");
    let name = name.trim_end_matches("-stable").trim_end_matches("-browser");
    name.to_owned()
}

pub fn is_of_the_family(app: &App) -> bool {
    let word = |name: &str| {
        let name = name.to_lowercase();
        name.split(['-', '_', '.', ' ']).any(|word| FAMILY.contains(&word))
    };
    app.names().iter().any(|name| word(name))
}

/// Of the browsers that run now.
pub fn open() -> Vec<Door> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let mut folders: BTreeSet<PathBuf> = PLACES.iter().flat_map(|place| matching(&home, place)).collect();
    if let Some(config) = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
        folders.extend(["*", "*/*"].iter().flat_map(|place| matching(&config, place)));
    }
    folders.extend(given_folders(Path::new("/proc")));
    folders.iter().filter_map(|folder| door(folder, Path::new("/proc"))).collect()
}

fn matching(from: &Path, place: &str) -> Vec<PathBuf> {
    place.split('/').fold(vec![from.to_path_buf()], |folders, part| {
        if part != "*" {
            return folders.into_iter().map(|folder| folder.join(part)).collect();
        }
        let inside = folders.iter().filter_map(|folder| fs::read_dir(folder).ok()).flatten().flatten();
        inside.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())).map(|entry| entry.path()).collect()
    })
}

/// Profiles that a browser was told to use when it was started.
fn given_folders(proc: &Path) -> Vec<PathBuf> {
    let lines = fs::read_dir(proc).into_iter().flatten().flatten();
    let lines = lines.filter_map(|process| fs::read(process.path().join("cmdline")).ok());
    let lines = lines.map(|line| String::from_utf8_lossy(&line).into_owned());
    lines.filter(|line| !line.contains("--type=")).filter_map(|line| given_folder(&line)).collect()
}

/// Browsers write their command line anew, with spaces between the words. So a path ends where one exists.
fn given_folder(line: &str) -> Option<PathBuf> {
    let (_, rest) = line.split_once("--user-data-dir=")?;
    let mut path = rest.split('\0').next()?.split(" --").next()?.trim_end();
    while !Path::new(path).is_dir() {
        path = path.rsplit_once(' ')?.0;
    }
    Some(path.into())
}

fn door(folder: &Path, proc: &Path) -> Option<Door> {
    let text = fs::read_to_string(folder.join("DevToolsActivePort")).ok()?;
    let mut lines = text.lines();
    let (port, path) = (lines.next()?.trim().parse().ok()?, lines.next()?.trim().to_owned());
    if !path.starts_with("/devtools/browser") {
        return None;
    }
    // The file outlives the browser. The lock names its process, though not always one of ours: a Flatpak
    // counts its own.
    let lock = fs::read_link(folder.join("SingletonLock")).ok()?;
    let pid = lock.to_str()?.rsplit('-').next()?.parse::<u32>().ok()?;
    let program = fs::read_link(proc.join(pid.to_string()).join("exe")).ok();
    let is_boxed = folder.components().any(|part| part.as_os_str() == ".var");
    if program.is_none() && !is_boxed {
        return None;
    }
    let name = |path: &Path| path.file_name().map(|name| name.to_string_lossy().trim_end_matches(" (deleted)").into());
    let mut names: Vec<String> = name(folder).into_iter().collect();
    names.extend(program.as_deref().and_then(name));
    // `.var/app/org.chromium.Chromium/config/chromium`
    names.extend(folder.ancestors().filter_map(name).filter(|name: &String| name.matches('.').count() >= 2));
    Some(Door { port, path, names })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_is_found_by_its_profile_while_it_runs() {
        let root = std::env::temp_dir().join(format!("freesky-doors-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let proc = root.join("proc");
        fs::create_dir_all(proc.join("77")).unwrap();
        std::os::unix::fs::symlink("/usr/lib/chromium/chromium", proc.join("77/exe")).unwrap();
        let elsewhere = root.join("some where");
        fs::create_dir_all(&elsewhere).unwrap();
        let given = |line: &str| given_folder(&line.replace("DIR", elsewhere.to_str().unwrap()));
        for line in [
            "chromium\0--user-data-dir=DIR\0x\0",
            "chromium --user-data-dir=DIR --other x",
            "chromium --user-data-dir=DIR about:blank ",
        ] {
            assert_eq!(given(line).as_ref(), Some(&elsewhere), "{line}");
        }
        assert_eq!((given("chromium --user-data-dir=/none/such x"), given("chromium")), (None, None));

        let profile = |place: &str, pid: u32| {
            let folder = root.join(place);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("DevToolsActivePort"), "9222\n/devtools/browser/abc").unwrap();
            std::os::unix::fs::symlink(format!("host-{pid}"), folder.join("SingletonLock")).unwrap();
            folder
        };
        let found = door(&profile("config/chromium", 77), &proc).unwrap();
        assert_eq!((found.port, &*found.path), (9222, "/devtools/browser/abc"));
        assert_eq!(door(&profile("config/brave", 99), &proc), None, "it has ended");
        let boxed = door(&profile(".var/app/org.chromium.Chromium/config/chromium", 2), &proc).unwrap();
        assert!(boxed.names.iter().any(|name| name == "org.chromium.Chromium"));
        assert_eq!(matching(&root, "config/*").len(), 2);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_door_is_matched_to_its_application() {
        let door = |names: &[&str]| Door {
            port: 1,
            path: String::new(),
            names: names.iter().map(|name| name.to_string()).collect(),
        };
        let app = |id: &str, exec: &str| App::named(id, id, exec);
        let chrome = app("google-chrome", "/usr/bin/google-chrome-stable %U");
        let chromium = app("chromium", "/usr/bin/chromium %U");
        let brave = app("brave-browser", "/usr/bin/brave-browser-stable %U");
        let of_chrome = door(&["google-chrome", "chrome"]);
        assert!(of_chrome.belongs_to(&chrome) && !of_chrome.belongs_to(&chromium));
        let of_chromium = door(&["chromium", "chromium"]);
        assert!(of_chromium.belongs_to(&chromium) && !of_chromium.belongs_to(&chrome));
        assert!(door(&["Brave-Browser", "brave"]).belongs_to(&brave));
        assert!(is_of_the_family(&chrome) && is_of_the_family(&brave));
        assert!(!is_of_the_family(&app("firefox", "firefox")));
        assert!(!is_of_the_family(&app("org.gnome.TextEditor", "gnome-text-editor")));
    }
}
