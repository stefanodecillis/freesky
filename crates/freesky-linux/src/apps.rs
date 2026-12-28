//! Finding and starting applications from their `.desktop` files.

use std::{
    collections::{HashMap, HashSet},
    env, fs,
    os::unix::{fs::DirBuilderExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use tokio::sync::oneshot;

use crate::{
    error::{Context, Result, failed},
    session::Session,
};

/// The parts of a desktop entry FreeSky uses.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct App {
    /// File name without `.desktop`, which is also the app id on Wayland.
    pub id: String,
    /// In the user's language.
    pub name: String,
    /// The name in every other language.
    other_names: Vec<String>,
    exec: String,
    icon: Option<String>,
    path: Option<String>,
    wm_class: Option<String>,
    terminal: bool,
    /// Meant for being started by other programs, not chosen from a menu.
    no_display: bool,
    pub dbus_activatable: bool,
    file: PathBuf,
}

/// `None` for entries that are not applications or that the user removed.
fn parse(id: &str, file: &Path, text: &str, locales: &[String]) -> Option<App> {
    let mut fields = HashMap::new();
    let mut names = Vec::new();
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
        } else if inside && !line.starts_with('#') {
            let Some((key, value)) = line.split_once('=') else { continue };
            let (key, value) = (key.trim(), unescape(value.trim()));
            if let Some(locale) = key.strip_prefix("Name[").and_then(|rest| rest.strip_suffix(']')) {
                names.push((locale.to_owned(), value));
            } else {
                fields.entry(key).or_insert(value);
            }
        }
    }
    let flag = |key: &str| fields.get(key).is_some_and(|value| value == "true");
    if fields.get("Type").map(String::as_str) != Some("Application") || flag("Hidden") {
        return None;
    }
    let plain = fields.get("Name")?.clone();
    let name = locales.iter().find_map(|wanted| names.iter().find(|(locale, _)| locale == wanted));
    let name = name.map_or_else(|| plain.clone(), |(_, name)| name.clone());
    let other_names = names.into_iter().map(|(_, name)| name).chain([plain]).filter(|other| *other != name).collect();
    Some(App {
        id: id.to_owned(),
        name,
        other_names,
        exec: fields.get("Exec").cloned().unwrap_or_default(),
        icon: fields.get("Icon").cloned(),
        path: fields.get("Path").filter(|path| !path.is_empty()).cloned(),
        wm_class: fields.get("StartupWMClass").cloned(),
        terminal: flag("Terminal"),
        no_display: flag("NoDisplay"),
        dbus_activatable: flag("DBusActivatable"),
        file: file.to_owned(),
    })
}

fn unescape(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            // The quoting rules of Exec add escapes of their own. Leave those alone.
            Some(other) => out.extend(['\\', other]),
            None => out.push('\\'),
        }
    }
    out
}

/// `it_IT.UTF-8@euro` matches `it_IT@euro`, `it_IT`, `it@euro`, `it`, in that order.
fn locales(value: &str) -> Vec<String> {
    let (base, modifier) = value.split_once('@').map_or((value, None), |(base, modifier)| (base, Some(modifier)));
    let base = base.split('.').next().unwrap_or_default();
    let language = base.split('_').next().unwrap_or_default();
    let mut out = Vec::new();
    for part in [base, language] {
        if let Some(modifier) = modifier {
            out.push(format!("{part}@{modifier}"));
        }
        out.push(part.to_owned());
    }
    out.dedup();
    out
}

pub fn data_dirs() -> Vec<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let mut dirs = vec![env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share"))];
    let system = env::var("XDG_DATA_DIRS").ok().filter(|dirs| !dirs.is_empty());
    dirs.extend(system.as_deref().unwrap_or("/usr/local/share:/usr/share").split(':').map(PathBuf::from));
    // Present even when the login shell never sourced Flatpak's profile script.
    dirs.push(home.join(".local/share/flatpak/exports/share"));
    dirs.push("/var/lib/flatpak/exports/share".into());
    dirs.push("/var/lib/snapd/desktop".into());
    dirs
}

pub fn installed() -> Vec<App> {
    let locale =
        ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|name| env::var(name).ok().filter(|v| !v.is_empty()));
    scan(&data_dirs(), &locales(&locale.unwrap_or_default()))
}

fn scan(dirs: &[PathBuf], locales: &[String]) -> Vec<App> {
    let (mut seen, mut apps) = (HashSet::new(), Vec::new());
    for dir in dirs {
        let root = dir.join("applications");
        let mut pending = vec![root.clone()];
        while let Some(folder) = pending.pop() {
            for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                    continue;
                }
                let Some(relative) = path.strip_prefix(&root).ok().and_then(Path::to_str) else { continue };
                let Some(id) = relative.strip_suffix(".desktop").map(|id| id.replace('/', "-")) else { continue };
                // An earlier directory wins, even if only to hide the application.
                if seen.insert(id.clone())
                    && let Ok(text) = fs::read_to_string(&path)
                {
                    apps.extend(parse(&id, &path, &text, locales));
                }
            }
        }
    }
    apps
}

/// The part of an id people would recognise: `KeePassXC` in `org.keepassxc.KeePassXC`.
fn short_id(id: &str) -> &str {
    let generic =
        |part: &&str| !["desktop", "application", "app", "client"].iter().any(|word| part.eq_ignore_ascii_case(word));
    id.rsplit('.').find(generic).unwrap_or(id)
}

/// The best match for what a person or a model calls an application.
pub fn find<'a>(apps: &'a [App], wanted: &str) -> Option<&'a App> {
    let wanted = wanted.trim().to_lowercase();
    let wanted = wanted.strip_suffix(".desktop").unwrap_or(&wanted);
    if wanted.is_empty() {
        return None;
    }
    let rank = |app: &App| {
        let is = |value: &str| value.to_lowercase() == wanted;
        let starts = |value: &str| value.to_lowercase().starts_with(wanted);
        if is(&app.id) {
            Some(0)
        } else if app.no_display {
            None
        } else if is(&app.name) {
            Some(1)
        } else if app.other_names.iter().any(|name| is(name)) {
            Some(2)
        } else if is(short_id(&app.id)) || app.wm_class.as_deref().is_some_and(is) {
            Some(3)
        } else if starts(&app.name) {
            Some(4)
        } else if app.other_names.iter().any(|name| starts(name)) {
            Some(5)
        } else {
            starts(short_id(&app.id)).then_some(6)
        }
    };
    let ranked = apps.iter().filter_map(|app| Some((rank(app)?, app.name.chars().count(), &app.id, app)));
    ranked.min_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2))).map(|(.., app)| app)
}

/// The names most like `wanted`, the best first. Speech recognition turns Helium into Iridium.
pub fn similar(apps: &[App], wanted: &str) -> Vec<String> {
    let wanted = wanted.trim().to_lowercase();
    let unlike = |name: &str| {
        let name = name.to_lowercase();
        let longest = name.chars().count().max(wanted.chars().count()).max(1);
        distance(&name, &wanted) * 1000 / longest
    };
    let mut names: Vec<&String> = apps.iter().filter(|app| !app.no_display).map(|app| &app.name).collect();
    names.sort_by_key(|name| (unlike(name), name.to_lowercase()));
    names.dedup();
    names.into_iter().take(5).cloned().collect()
}

/// How many letters have to be changed, added or left out to turn one into the other.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let changed = corner + usize::from(x != *y);
            corner = row[j + 1];
            row[j + 1] = changed.min(corner + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

impl App {
    /// The program it starts, unless that is only something that starts another.
    fn program(&self) -> Option<&str> {
        const LAUNCHERS: [&str; 12] = [
            "env",
            "sh",
            "bash",
            "flatpak",
            "snap",
            "python",
            "python3",
            "java",
            "electron",
            "wine",
            "gapplication",
            "gjs",
        ];
        let first = self.exec.split_whitespace().next()?.trim_matches('"');
        Some(first.rsplit('/').next().unwrap_or(first)).filter(|name| !LAUNCHERS.contains(name))
    }
}

/// Whether a window belongs to an application the user named by id. X11 programs and
/// some packagers use another spelling, and a missed match would leak a password
/// manager's window, so this is generous.
pub fn same_app(id: &str, window: &str, apps: &[App]) -> bool {
    if id.is_empty() || window.is_empty() {
        return false;
    }
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    same(id, window)
        || same(short_id(id), short_id(window))
        || apps.iter().find(|app| same(&app.id, id)).is_some_and(|app| {
            app.wm_class.iter().map(String::as_str).chain(app.program()).any(|name| same(name, window))
        })
}

/// Browsers, by the name of their program. A second one with the same profile only tells the first to open a
/// window, and that one is on the user's desktop. So on the agent's own each has a profile of its own there.
const CHROMIUMS: &[&str] = &[
    "brave",
    "brave-browser",
    "chrome",
    "chromium",
    "chromium-browser",
    "google-chrome",
    "google-chrome-beta",
    "google-chrome-stable",
    "helium",
    "helium-browser",
    "microsoft-edge",
    "microsoft-edge-stable",
    "opera",
    "thorium-browser",
    "vivaldi",
    "vivaldi-stable",
];
const FIREFOXES: &[&str] =
    &["firefox", "firefox-esr", "floorp", "icecat", "librewolf", "waterfox", "zen", "zen-browser"];

/// So that it opens with a page, not with questions.
const FIREFOX_SETTINGS: &str = r#"user_pref("browser.aboutwelcome.enabled", false);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("browser.startup.homepage_override.mstone", "ignore");
"#;

impl App {
    /// Its files are elsewhere, and so is its bus.
    pub fn is_boxed(&self) -> bool {
        let mut words = self.exec.split_whitespace().map(|word| word.trim_matches('"'));
        words.any(|word| ["flatpak", "snap"].iter().any(|name| word == *name || word.ends_with(&format!("/{name}"))))
            || self.file.starts_with("/var/lib/snapd")
    }

    /// What it has to be started with to keep out of the user's way, if anything. `home` is where the agent's
    /// own profiles lie.
    pub fn apart(&self, home: &Path) -> Result<Vec<String>> {
        let command = arguments(self)?;
        let program = program_in(&command).map(|place| command[place].rsplit('/').next().unwrap_or_default());
        let program = program.unwrap_or_default();
        let folder = home.join(&self.id);
        let path = folder.to_string_lossy().into_owned();
        let words: &[&str] = if CHROMIUMS.contains(&program) {
            // Without the last one it would ask for the user's passwords.
            &[
                &format!("--user-data-dir={path}"),
                "--no-first-run",
                "--no-default-browser-check",
                "--password-store=basic",
            ]
        } else if FIREFOXES.contains(&program) {
            &["--new-instance", "--profile", &path]
        } else {
            return Ok(Vec::new());
        };
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder).context("could not make a profile")?;
        if FIREFOXES.contains(&program) {
            fs::write(folder.join("user.js"), FIREFOX_SETTINGS).context("could not make a profile")?;
        }
        Ok(words.iter().map(|word| (*word).to_owned()).collect())
    }
}

/// Where the program itself stands in a command, behind what `env` is told.
fn program_in(words: &[String]) -> Option<usize> {
    if words.first()?.rsplit('/').next() != Some("env") {
        return Some(0);
    }
    let mut value_follows = false;
    let after = words[1..].iter().position(|word| {
        let is_program = !value_follows && !word.starts_with('-') && !word.contains('=');
        value_follows = ["-u", "-C", "-S"].contains(&word.as_str());
        is_program
    })?;
    Some(after + 1)
}

/// The entry a window's app id refers to.
pub fn of_window<'a>(apps: &'a [App], app_id: &str) -> Option<&'a App> {
    apps.iter().find(|app| app.id == app_id).or_else(|| apps.iter().find(|app| same_app(&app.id, app_id, apps)))
}

/// Splits an Exec line by the rules of the Desktop Entry specification. No shell is
/// involved, here or later.
fn arguments(app: &App) -> Result<Vec<String>> {
    let broken = || failed(format!("{} has a broken launch command in {}", app.name, app.file.display()));
    let (mut words, mut word, mut quoted, mut started) = (Vec::new(), String::new(), false, false);
    let mut chars = app.exec.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => (quoted, started) = (!quoted, true),
            '\\' if quoted => word.push(chars.next().ok_or_else(broken)?),
            ' ' | '\t' if !quoted => {
                if started {
                    words.push(std::mem::take(&mut word));
                }
                started = false;
            }
            '%' => {
                started = true;
                match chars.next().ok_or_else(broken)? {
                    '%' => word.push('%'),
                    'c' => word += &app.name,
                    'k' => word += &app.file.to_string_lossy(),
                    'i' => {
                        if let Some(icon) = &app.icon {
                            words.extend(["--icon".to_owned(), icon.clone()]);
                        }
                        started = !word.is_empty();
                    }
                    // Files and links to open: there are none.
                    _ => started = !word.is_empty(),
                }
            }
            other => {
                word.push(other);
                started = true;
            }
        }
    }
    if quoted {
        return Err(broken());
    }
    if started {
        words.push(word);
    }
    if words.is_empty() { Err(broken()) } else { Ok(words) }
}

const TERMINALS: &[(&str, &[&str])] = &[
    ("xdg-terminal-exec", &[]),
    ("foot", &[]),
    ("kitty", &[]),
    ("ghostty", &["-e"]),
    ("alacritty", &["-e"]),
    ("konsole", &["-e"]),
    ("gnome-terminal", &["--"]),
    ("kgx", &["--"]),
    ("xterm", &["-e"]),
];

pub fn on_path(program: &str) -> bool {
    env::var_os("PATH").is_some_and(|path| env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// Starts an application so that it outlives us, and says when what was started has ended. The window may
/// well be that of another process.
pub fn launch(
    app: &App,
    more: &[String],
    session: &Session,
    activation_token: Option<&str>,
) -> Result<oneshot::Receiver<()>> {
    let mut words = arguments(app)?;
    // Right behind the program: after a "--" they would be taken for addresses.
    let behind = program_in(&words).map_or(words.len(), |place| place + 1);
    words.splice(behind..behind, more.iter().cloned());
    if app.terminal {
        let (terminal, flags) = TERMINALS
            .iter()
            .find(|(program, _)| on_path(program))
            .ok_or_else(|| failed(format!("{} runs in a terminal, and none is installed", app.name)))?;
        words.splice(0..0, [*terminal].iter().chain(*flags).map(|word| (*word).to_owned()));
    }
    let mut command = Command::new(&words[0]);
    command.args(&words[1..]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command.env("GIO_LAUNCHED_DESKTOP_FILE", &app.file);
    match activation_token {
        Some(token) => command.env("XDG_ACTIVATION_TOKEN", token).env("DESKTOP_STARTUP_ID", token),
        None => command.env_remove("XDG_ACTIVATION_TOKEN").env_remove("DESKTOP_STARTUP_ID"),
    };
    session.lead(&mut command);
    if let Some(dir) = app.path.as_ref().map(PathBuf::from).or_else(|| env::var_os("HOME").map(PathBuf::from)) {
        command.current_dir(dir);
    }
    // SAFETY: setsid is async-signal-safe and touches no memory of ours.
    unsafe { command.pre_exec(|| rustix::process::setsid().map(|_| ()).map_err(Into::into)) };
    let mut child = command.spawn().context(&format!("could not start {}", app.name))?;
    // Someone has to collect the exit status while we are still running.
    let (over, ended) = oneshot::channel();
    std::thread::spawn(move || {
        let _ = child.wait();
        let _ = over.send(());
    });
    Ok(ended)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, body: &str) -> App {
        let text = format!("# comment\n[Desktop Entry]\nType=Application\n{body}\n[Desktop Action new]\nName=Wrong\n");
        parse(id, Path::new("/x/app.desktop"), &text, &locales("it_IT.UTF-8")).unwrap()
    }

    #[test]
    fn names_that_sound_alike_are_suggested() {
        let named = |name: &str| entry(&format!("test.{name}"), &format!("Name={name}\nExec=x"));
        let apps: Vec<App> = ["Files", "Helium", "Calendar", "Calculator", "Settings", "Terminal"].map(named).into();
        let similar = |wanted: &str| similar(&apps, wanted);
        assert_eq!(similar("Iridium")[0], "Helium");
        assert_eq!(similar("calculater")[0], "Calculator");
        assert_eq!(similar("x").len(), 5);
        assert_eq!((distance("", "abc"), distance("kitten", "sitting"), distance("è", "e")), (3, 3, 1));
    }

    fn catalogue() -> Vec<App> {
        vec![
            entry("org.gnome.TextEditor", "Name=Text Editor\nName[it]=Editor di testo\nName[de]=Texteditor\nExec=x"),
            entry("org.gnome.Calculator", "Name=Calculator\nName[it]=Calcolatrice\nExec=x"),
            entry("libreoffice-calc", "Name=LibreOffice Calc\nExec=x"),
            entry("firefox", "Name=Firefox Web Browser\nExec=x\nStartupWMClass=firefox-esr"),
            entry("firefox-helper", "Name=Firefox\nNoDisplay=true\nExec=x"),
            entry("com.bitwarden.desktop", "Name=Bitwarden\nExec=x\nStartupWMClass=Bitwarden"),
        ]
    }

    #[test]
    fn browsers_are_kept_apart_from_the_users_however_they_are_started() {
        let home = std::env::temp_dir().join(format!("freesky-apart-{}", std::process::id()));
        let apart = |exec: &str| entry("browser", &format!("Name=Browser\nExec={exec}")).apart(&home).unwrap();
        for exec in
            ["chromium %U", "/usr/bin/chromium -- %U", "env A=b -u C /usr/bin/brave %U", "\"/opt/My Apps/chrome\" %U"]
        {
            assert!(apart(exec)[0].starts_with("--user-data-dir="), "{exec}: {:?}", apart(exec));
        }
        for exec in ["firefox %u", "env MOZ_ENABLE_WAYLAND=1 /usr/lib/firefox/firefox %u"] {
            assert_eq!(apart(exec)[..2], ["--new-instance", "--profile"], "{exec}");
        }
        assert!(home.join("browser/user.js").exists());
        assert!(apart("gnome-text-editor %U").is_empty() && apart("env").is_empty());
        fs::remove_dir_all(home).unwrap();
        let place = |words: &[&str]| program_in(&words.iter().map(|word| word.to_string()).collect::<Vec<_>>());
        assert_eq!(place(&["env", "A=b", "-i", "firefox", "x=y"]), Some(3));
        assert_eq!((place(&["firefox", "--", "x"]), place(&["env", "A=b"]), place(&[])), (Some(0), None, None));
    }

    #[test]
    fn applications_are_found_by_id_name_or_translation() {
        let apps = catalogue();
        let found = |wanted| find(&apps, wanted).map(|app| app.id.as_str());
        assert_eq!(found("org.gnome.TextEditor"), Some("org.gnome.TextEditor"));
        assert_eq!(found("org.gnome.texteditor.desktop"), Some("org.gnome.TextEditor"));
        assert_eq!(found("Calcolatrice"), Some("org.gnome.Calculator"));
        assert_eq!(found("calculator"), Some("org.gnome.Calculator"));
        assert_eq!(found("Texteditor"), Some("org.gnome.TextEditor"), "any translation");
        assert_eq!(found("Firefox"), Some("firefox"), "not the hidden helper of that name");
        assert_eq!(found("bitwarden"), Some("com.bitwarden.desktop"));
        assert_eq!(found("nothing like it"), None);
        assert_eq!(found("  "), None);
    }

    #[test]
    fn an_exact_name_beats_a_prefix() {
        let mut apps = catalogue();
        assert_eq!(find(&apps, "calc").unwrap().id, "org.gnome.Calculator");
        apps.push(entry("calc", "Name=Something else\nExec=x"));
        assert_eq!(find(&apps, "calc").unwrap().id, "calc");
        assert_eq!(find(&apps, "libre").unwrap().id, "libreoffice-calc");
    }

    #[test]
    fn names_use_the_users_language() {
        assert_eq!(catalogue()[0].name, "Editor di testo");
        assert_eq!(locales("it_IT.UTF-8@euro"), ["it_IT@euro", "it_IT", "it@euro", "it"]);
        assert_eq!(locales("C"), ["C"]);
    }

    #[test]
    fn removed_and_foreign_entries_are_ignored() {
        let parse = |body: &str| parse("x", Path::new("/x"), &format!("[Desktop Entry]\n{body}"), &[]);
        assert!(parse("Type=Application\nName=A\nHidden=true").is_none());
        assert!(parse("Type=Link\nName=A").is_none());
        assert!(parse("Type=Application").is_none());
    }

    #[test]
    fn launch_commands_are_split_without_a_shell() {
        let words = |exec: &str| arguments(&entry("a", &format!("Name=My App\nIcon=ico\nExec={exec}"))).ok();
        let expect = |exec, wanted: &[&str]| assert_eq!(words(exec).unwrap(), wanted, "{exec}");
        expect("app --new-window %U", &["app", "--new-window"]);
        expect(r#""/opt/My App/run" "a b" --x="1 2" %f"#, &["/opt/My App/run", "a b", "--x=1 2"]);
        expect("app %i --title %c 100%%", &["app", "--icon", "ico", "--title", "My App", "100%"]);
        expect(r"app $(reboot) ; `id` | cat", &["app", "$(reboot)", ";", "`id`", "|", "cat"]);
        expect(r#"app "\\$HOME" """#, &["app", "$HOME", ""]);
        assert_eq!(words("app \"open"), None);
        assert_eq!(words(""), None);
    }

    #[test]
    fn excluded_applications_match_the_spelling_windows_use() {
        let apps = catalogue();
        assert!(same_app("org.keepassxc.KeePassXC", "org.keepassxc.KeePassXC", &apps));
        assert!(same_app("org.keepassxc.KeePassXC", "keepassxc", &apps), "X11 class");
        assert!(same_app("com.1password.1password", "1Password", &apps));
        assert!(same_app("com.bitwarden.desktop", "Bitwarden", &apps));
        assert!(same_app("firefox", "firefox-esr", &apps), "from StartupWMClass");
        let program = [entry("org.gnome.Calculator", "Name=Calculator\nExec=/usr/bin/gnome-calculator %U")];
        assert!(same_app("org.gnome.Calculator", "gnome-calculator", &program), "from Exec");
        assert!(!same_app("tool", "python3", &[entry("tool", "Name=Tool\nExec=python3 tool.py")]));
        assert!(!same_app("com.bitwarden.desktop", "org.telegram.desktop", &apps));
        assert!(!same_app("org.gnome.seahorse.Application", "org.gnome.Calculator", &apps));
        assert!(!same_app("firefox", "", &apps));
    }

    #[test]
    fn user_entries_replace_system_ones() {
        let root = env::temp_dir().join(format!("freesky-apps-{}", std::process::id()));
        let (user, system) = (root.join("user"), root.join("system"));
        for (dir, name) in [(&user, "Mine"), (&system, "Theirs")] {
            fs::create_dir_all(dir.join("applications/kde")).unwrap();
            let text = format!("[Desktop Entry]\nType=Application\nName={name}\nExec=x");
            fs::write(dir.join("applications/kde/tool.desktop"), text).unwrap();
        }
        let apps = scan(&[user, system], &[]);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(apps.iter().map(|app| (&*app.id, &*app.name)).collect::<Vec<_>>(), [("kde-tool", "Mine")]);
    }
}
