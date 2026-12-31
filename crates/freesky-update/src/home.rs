//! Where the versions lie:
//!
//! ```text
//! ~/.local/share/freesky/versions/0.1.0/bin/freesky
//!                        current -> versions/0.1.0    has run well
//!                        next -> versions/0.1.1       is complete, and has not been started yet
//!                        refused                      the version that did not start here
//!                        left                         the version that somebody has gone back from
//! ~/.local/bin/freesky -> ~/.local/share/freesky/current/bin/freesky
//! ```
//!
//! `scripts/install.sh` makes the same.

use std::{
    fs::{self, File},
    io::{self, ErrorKind, Write},
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

use rustix::fs::{FlockOperation, flock};
use semver::Version;

const VERSIONS: &str = "versions";
const CURRENT: &str = "current";
const NEXT: &str = "next";
const REFUSED: &str = "refused";
const LEFT: &str = "left";
const APP: &str = "dev.freesky.FreeSky";

/// An installation that FreeSky may change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    /// Where the menu and the icons are, too. The folder in it may lead to another disk.
    data: PathBuf,
    root: PathBuf,
}

impl Home {
    /// `data` is normally `~/.local/share`. `None` if the program that runs is not in there: a package or its
    /// builder has put it where it is, and only they replace it.
    pub fn of(data: &Path, program: &Path) -> Option<Self> {
        let root = data.join("freesky").canonicalize().ok()?;
        let inside = program.canonicalize().ok()?.strip_prefix(root.join(VERSIONS)).ok()?.to_path_buf();
        let mut parts = inside.iter();
        let is_version = parts.next().and_then(|name| name.to_str()).is_some_and(|name| Version::parse(name).is_ok());
        (is_version && parts.as_path() == Path::new("bin/freesky")).then(|| Self { data: data.to_path_buf(), root })
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn dir(&self, version: &Version) -> PathBuf {
        self.root.join(VERSIONS).join(version.to_string())
    }

    pub(crate) fn program_of(&self, version: &Version) -> PathBuf {
        self.dir(version).join("bin/freesky")
    }

    /// Stays the same from version to version, for whoever writes down how to start FreeSky.
    pub fn program(&self) -> PathBuf {
        self.data.join("freesky").join(CURRENT).join("bin/freesky")
    }

    /// Whoever changes something here holds this, `scripts/install.sh` too. `None` if somebody else does and
    /// `waits` is false.
    pub(crate) fn lock(&self, waits: bool) -> io::Result<Option<File>> {
        let file = File::options().create(true).append(true).open(self.root.join("update.lock"))?;
        let how = if waits { FlockOperation::LockExclusive } else { FlockOperation::NonBlockingLockExclusive };
        match flock(&file, how) {
            Err(rustix::io::Errno::WOULDBLOCK) => Ok(None),
            locked => Ok(locked.map(|()| Some(file))?),
        }
    }

    fn link(&self, name: &str) -> Option<Version> {
        let target = fs::read_link(self.root.join(name)).ok()?;
        Version::parse(target.file_name()?.to_str()?).ok().filter(|version| self.program_of(version).is_file())
    }

    pub fn current(&self) -> Option<Version> {
        self.link(CURRENT)
    }

    /// Complete, and waits for its first start.
    pub fn next(&self) -> Option<Version> {
        self.link(NEXT)
    }

    /// Whoever looks sees the old one or the new one, and never nothing.
    fn point(&self, name: &str, version: &Version) -> io::Result<()> {
        let new = self.root.join(format!(".{name}-{}", std::process::id()));
        let _ = fs::remove_file(&new);
        symlink(Path::new(VERSIONS).join(version.to_string()), &new)?;
        fs::rename(new, self.root.join(name))
    }

    pub(crate) fn set_next(&self, version: &Version) -> io::Result<()> {
        self.point(NEXT, version)
    }

    pub(crate) fn drop_next(&self) {
        let _ = fs::remove_file(self.root.join(NEXT));
    }

    /// It has run well. Another one may have been fetched meanwhile, and goes on waiting.
    pub(crate) fn settle(&self, version: &Version) -> io::Result<()> {
        if !self.program_of(version).is_file() {
            return Err(io::Error::new(ErrorKind::NotFound, "it is gone"));
        }
        self.point(CURRENT, version)?;
        self.forgive();
        if self.next().as_ref() == Some(version) {
            self.drop_next();
        }
        self.show_in_menu()
    }

    pub(crate) fn refuse(&self, version: &Version) -> io::Result<()> {
        write_anew(&self.root.join(REFUSED), format!("{version}\n").as_bytes())?;
        if self.next().as_ref() == Some(version) {
            self.drop_next();
        }
        match fs::remove_dir_all(self.dir(version)) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    pub(crate) fn refused(&self) -> Option<Version> {
        Version::parse(fs::read_to_string(self.root.join(REFUSED)).ok()?.trim()).ok()
    }

    /// Written by `scripts/install.sh`, if it is told to install an older one.
    pub(crate) fn left(&self) -> Option<Version> {
        Version::parse(fs::read_to_string(self.root.join(LEFT)).ok()?.trim()).ok()
    }

    /// Also what was left may come again.
    pub(crate) fn forgive(&self) {
        let _ = fs::remove_file(self.root.join(REFUSED));
        let _ = fs::remove_file(self.root.join(LEFT));
    }

    /// Removes every version but these. What else lies there is somebody else's.
    pub(crate) fn tidy(&self, keep: &[&Version]) -> io::Result<()> {
        for entry in fs::read_dir(self.root.join(VERSIONS))? {
            let entry = entry?;
            let version = entry.file_name().to_str().and_then(|name| Version::parse(name).ok());
            if entry.file_type()?.is_dir() && version.is_some_and(|version| !keep.contains(&&version)) {
                fs::remove_dir_all(entry.path())?;
            }
        }
        Ok(())
    }

    /// The entry in the menu of applications and its icons may be others in a new version.
    fn show_in_menu(&self) -> io::Result<()> {
        let data = &self.data;
        let (from, entry) = (self.root.join(CURRENT).join("share"), format!("applications/{APP}.desktop"));
        // Whoever has taken it away does not want it back.
        if !data.join(&entry).is_file() {
            return Ok(());
        }
        let text = fs::read_to_string(from.join(&entry))?;
        write_anew(&data.join(&entry), with_program(&text, &self.program()).as_bytes())?;
        let icons = ["scalable/apps/{}.svg", "symbolic/apps/{}-symbolic.svg", "symbolic/apps/{}-update-symbolic.svg"];
        for icon in icons.map(|icon| icon.replace("{}", APP)) {
            let icon = Path::new("icons/hicolor").join(icon);
            match fs::read(from.join(&icon)) {
                Ok(content) => write_anew(&data.join(&icon), &content)?,
                // A later version may have other icons than this one knows.
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

/// A desktop looks for `freesky` where it likes, and that is not always `~/.local/bin`.
fn with_program(entry: &str, program: &Path) -> String {
    let program = quoted(program);
    let line = |line: &str| match line.strip_prefix("Exec=freesky") {
        Some(rest) => format!("Exec={program}{rest}\n"),
        None => format!("{line}\n"),
    };
    entry.lines().map(line).collect()
}

/// As a desktop entry wants a path: inside quotes these four are special, and % everywhere. `as_command` in
/// `scripts/install.sh` writes the same.
pub fn quoted(program: &Path) -> String {
    let program = program.to_string_lossy();
    // Some desktops do not find a program with one of these in its path: GLib looks for it before it turns %% into %,
    // KDE takes what has a = for a variable, and systemd, which starts it at login, wants no quotes in there. All of
    // them find nice, which with 0 changes nothing. env would take the = for a variable, too.
    let is_odd = |c: char| matches!(c, '%' | '=' | '\'' | '"') || c.is_ascii_control();
    let mut path = String::from(if program.contains(is_odd) { "nice -n 0 \"" } else { "\"" });
    for c in program.chars() {
        match c {
            // Once for the entry, and once more for the quotes.
            '\\' => path.push_str(r"\\\\"),
            '"' | '`' | '$' => path.extend(['\\', '\\', c]),
            '%' => path.push_str("%%"),
            '\n' => path.push_str(r"\n"),
            '\r' => path.push_str(r"\r"),
            c => path.push(c),
        }
    }
    path.push('"');
    path
}

/// Whoever looks sees the old content or the new one, also after the power was gone.
fn write_anew(file: &Path, content: &[u8]) -> io::Result<()> {
    if fs::read(file).is_ok_and(|old| old == content) {
        return Ok(());
    }
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.new", std::process::id()));
    let new = file.with_file_name(name);
    let write = || {
        let mut to = File::create(&new)?;
        to.write_all(content)?;
        to.sync_all()?;
        fs::rename(&new, file)
    };
    write().inspect_err(|_| drop(fs::remove_file(&new)))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    pub fn version(text: &str) -> Version {
        text.parse().unwrap()
    }

    /// An installation as `install.sh` leaves it, with a script for a program.
    pub fn installed(data: &Path, at: &str) -> Home {
        add(data, at, "exit 0");
        symlink(format!("versions/{at}"), data.join("freesky/current")).unwrap();
        Home::of(data, &data.join("freesky/current/bin/freesky")).unwrap()
    }

    pub fn add(data: &Path, at: &str, does: &str) {
        let dir = data.join("freesky/versions").join(at);
        fs::create_dir_all(dir.join("bin")).unwrap();
        let program = dir.join("bin/freesky");
        fs::write(
            &program,
            format!("#!/bin/sh\n[ \"$1\" != --version ] || {{ echo \"FreeSky {at}\"; exit; }}\n{does}\n"),
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        for (file, text) in [
            (format!("applications/{APP}.desktop"), format!("Name=FreeSky {at}\nExec=freesky %U\nExec=freesky stop\n")),
            (format!("icons/hicolor/scalable/apps/{APP}.svg"), at.into()),
            (format!("icons/hicolor/symbolic/apps/{APP}-symbolic.svg"), at.into()),
            (format!("icons/hicolor/symbolic/apps/{APP}-update-symbolic.svg"), at.into()),
        ] {
            write_anew(&dir.join("share").join(file), text.as_bytes()).unwrap();
        }
    }

    pub fn versions(home: &Home) -> Vec<String> {
        let names = fs::read_dir(home.root.join(VERSIONS)).unwrap();
        let mut names: Vec<_> = names.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn only_an_installation_of_ours_is_ours() {
        let dir = tempfile::tempdir().unwrap();
        let home = installed(dir.path(), "0.1.0");
        let link = dir.path().join("freesky-link");
        symlink(home.program(), &link).unwrap();
        assert_eq!(Home::of(dir.path(), &link), Some(home.clone()), "however it was started");
        for other in ["freesky/versions/mine/bin/freesky", "freesky/bin/freesky", "freesky/versions/0.1.0/freesky"] {
            write_anew(&dir.path().join(other), b"").unwrap();
            assert_eq!(Home::of(dir.path(), &dir.path().join(other)), None, "{other}");
        }
        assert_eq!(Home::of(dir.path(), Path::new("/bin/sh")), None);
        assert_eq!(Home::of(&dir.path().join("nowhere"), &home.program()), None);
    }

    #[test]
    fn a_version_waits_until_it_has_run_well() {
        let dir = tempfile::tempdir().unwrap();
        let home = installed(dir.path(), "0.1.0");
        assert_eq!((home.current(), home.next()), (Some(version("0.1.0")), None));
        add(dir.path(), "0.1.1", "exit 0");
        home.set_next(&version("0.1.1")).unwrap();
        assert_eq!((home.current(), home.next()), (Some(version("0.1.0")), Some(version("0.1.1"))));
        home.settle(&version("0.1.1")).unwrap();
        assert_eq!((home.current(), home.next()), (Some(version("0.1.1")), None));
        assert_eq!(versions(&home), ["0.1.0", "0.1.1"], "the old one is still there");

        add(dir.path(), "0.1.2", "exit 1");
        fs::write(dir.path().join("freesky/versions/notes"), "of the user's own").unwrap();
        fs::create_dir(dir.path().join("freesky/versions/my copy")).unwrap();
        home.tidy(&[&version("0.1.1"), &version("0.1.2")]).unwrap();
        assert_eq!(versions(&home), ["0.1.1", "0.1.2", "my copy", "notes"], "never more than two of ours");
        fs::remove_file(dir.path().join("freesky/versions/notes")).unwrap();
        fs::remove_dir(dir.path().join("freesky/versions/my copy")).unwrap();
        home.set_next(&version("0.1.2")).unwrap();
        home.refuse(&version("0.1.2")).unwrap();
        assert_eq!((home.current(), home.next()), (Some(version("0.1.1")), None));
        assert_eq!((home.refused(), versions(&home)), (Some(version("0.1.2")), vec!["0.1.1".to_string()]));
        add(dir.path(), "0.1.3", "exit 0");
        home.settle(&version("0.1.3")).unwrap();
        assert_eq!(home.refused(), None, "that is over");
    }

    #[test]
    fn the_menu_follows_and_nothing_appears_that_was_taken_away() {
        let dir = tempfile::tempdir().unwrap();
        // On another disk, as far as this can tell.
        let data = dir.path().join("my $data\\ 100%");
        fs::create_dir_all(&data).unwrap();
        fs::create_dir(dir.path().join("elsewhere")).unwrap();
        symlink(dir.path().join("elsewhere"), data.join("freesky")).unwrap();
        let home = installed(&data, "0.1.0");
        let entry = data.join(format!("applications/{APP}.desktop"));
        add(&data, "0.1.1", "exit 0");
        home.settle(&version("0.1.1")).unwrap();
        assert!(!entry.exists(), "there was none");
        write_anew(&entry, b"old").unwrap();
        home.settle(&version("0.1.1")).unwrap();
        let root = data.display().to_string().replace('\\', r"\\\\").replace('$', r"\\$").replace('%', "%%");
        let program = format!("nice -n 0 \"{root}/freesky/current/bin/freesky\"");
        assert_eq!(
            fs::read_to_string(entry).unwrap(),
            format!("Name=FreeSky 0.1.1\nExec={program} %U\nExec={program} stop\n")
        );
        assert_eq!(fs::read_to_string(data.join(format!("icons/hicolor/scalable/apps/{APP}.svg"))).unwrap(), "0.1.1");
    }

    #[test]
    fn the_installer_writes_a_path_as_the_updater_does() {
        let script = include_str!("../../../scripts/install.sh");
        let from = script.find("as_command() {").unwrap();
        let to = from + script[from..].find("\n}\n").unwrap() + 3;
        let of_the_installer = |path: &str| {
            let script = format!("{}as_command \"$1\"", &script[from..to]);
            let output = std::process::Command::new("sh").args(["-c", &script, "sh", path]).output().unwrap();
            String::from_utf8(output.stdout).unwrap()
        };
        for (path, wanted) in [
            ("/home/ada/.local/share/freesky", r#""/home/ada/.local/share/freesky""#),
            ("/my apps/À è, (1) & more", r#""/my apps/À è, (1) & more""#),
            (r"/$a/`b`/c\d", r#""/\\$a/\\`b\\`/c\\\\d""#),
            ("/100%", r#"nice -n 0 "/100%%""#),
            ("/a=b", r#"nice -n 0 "/a=b""#),
            ("/100% a=b/%U", r#"nice -n 0 "/100%% a=b/%%U""#),
            ("/ada's", r#"nice -n 0 "/ada's""#),
            ("/two\nlines\r", r#"nice -n 0 "/two\nlines\r""#),
            (r#"/"mine""#, r#"nice -n 0 "/\\"mine\\"""#),
        ] {
            assert_eq!((quoted(Path::new(path)), of_the_installer(path)), (wanted.into(), wanted.into()), "{path}");
        }
    }

    #[test]
    fn nobody_starts_what_is_gone_and_one_at_a_time_changes_something() {
        let dir = tempfile::tempdir().unwrap();
        let home = installed(dir.path(), "0.1.0");
        assert!(home.settle(&version("0.1.1")).is_err());
        assert_eq!(home.current(), Some(version("0.1.0")), "what runs stays what starts");
        home.refuse(&version("0.1.1")).unwrap();
        assert_eq!(home.refused(), Some(version("0.1.1")), "somebody else has removed it already");
        let first = home.lock(false).unwrap();
        assert!(first.is_some() && home.lock(false).unwrap().is_none());
        drop(first);
        assert!(home.lock(false).unwrap().is_some());
    }
}
