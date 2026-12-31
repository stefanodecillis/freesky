//! New versions: what `freesky-update` needs from the application, and the two moments at which one follows the
//! other. Both begin the same way: the old version starts, sees that a new one waits, and watches its first start.

use std::{
    env, fs,
    io::{self, ErrorKind},
    os::unix::{net::UnixStream, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
    thread::sleep,
    time::{Duration, Instant},
};

use freesky_api::{Config, config::Updates, platform::APP_ID};
use freesky_update::{
    Home, Options, Pace, Source, Status, Updater, Version,
    rest::QUIET,
    trial::{self, Patience, Trial},
};
use gtk4::{
    gio,
    glib::{self, variant::ToVariant},
};

use crate::{
    cli::{CliAction, parse_args},
    strings,
};

/// The bus answers at once, and FreeSky as soon as it has drawn what it is drawing.
const TO_ANSWER_MS: i32 = 2000;

/// As it was at the start. Later the file may be gone, because the same version was installed again, and then the
/// system no longer says where this program belongs.
fn program() -> Option<PathBuf> {
    static PROGRAM: OnceLock<Option<PathBuf>> = OnceLock::new();
    PROGRAM.get_or_init(|| env::current_exe().ok()).clone()
}

/// What the tests put in the place of the real page. Only a build for trying something out looks for it.
struct Rehearsal {
    source: Source,
    quiet: Duration,
}

fn rehearsal() -> Option<Rehearsal> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let address = env::var("FREESKY_UPDATE_TEST_PAGE").ok()?;
    let key = glib::base64_decode(&env::var("FREESKY_UPDATE_TEST_KEY").ok()?);
    let quiet = env::var("FREESKY_UPDATE_TEST_QUIET").ok()?.parse().ok()?;
    let feed = |folder| format!("{address}{folder}/latest-linux.json");
    let source = Source { stable: feed(""), nightly: feed("/nightly"), key };
    Some(Rehearsal { source, quiet: Duration::from_secs(quiet) })
}

/// The version that runs. In a rehearsal it is the name of the folder it lies in, so that one build can be two.
pub fn version() -> String {
    let folder = || Some(program()?.parent()?.parent()?.file_name()?.to_str()?.to_string());
    rehearsal().and_then(|_| folder()).unwrap_or_else(|| env!("CARGO_PKG_VERSION").into())
}

/// `None` if this installation is not FreeSky's to change, and in every build for trying something out. Found out
/// once, for the same reason as [`program`].
pub fn home() -> Option<Home> {
    static HOME: OnceLock<Option<Home>> = OnceLock::new();
    let find = || {
        let may_look = !cfg!(debug_assertions) || rehearsal().is_some();
        may_look.then(|| Home::of(&glib::user_data_dir(), &program()?)).flatten()
    };
    HOME.get_or_init(find).clone()
}

/// How to start FreeSky from the configuration of a compositor. That runs a line in a shell, but often knows nothing
/// of `~/.local/bin`.
pub fn command() -> &'static str {
    if home().is_some() { "~/.local/bin/freesky" } else { "freesky" }
}

/// Whether the system has put this program where it is, and not its builder.
pub fn is_packaged() -> bool {
    program().is_some_and(|program| program.starts_with("/usr") && !program.starts_with("/usr/local"))
}

/// What a desktop entry should start. The version that runs now may be gone next week.
pub fn lasting_program() -> io::Result<PathBuf> {
    let gone = || io::Error::new(ErrorKind::NotFound, "nobody knows where it is");
    home().map(|home| home.program()).or_else(program).ok_or_else(gone)
}

pub fn quiet() -> Duration {
    rehearsal().map_or(QUIET, |rehearsal| rehearsal.quiet)
}

pub fn updater() -> io::Result<Updater> {
    let running = Version::parse(&version()).map_err(io::Error::other)?;
    let (source, pace) = match rehearsal() {
        None => (Source::official(), Pace::default()),
        Some(rehearsal) => {
            let short = Duration::from_secs(1);
            (
                rehearsal.source,
                Pace { first: short, every: short * 2, spread: Duration::ZERO, retry: short, pause: short },
            )
        }
    };
    Updater::start(Options { home: home(), running, source, pace })
}

/// For when there is no core that could tell them.
pub fn settings() -> Result<Updates, String> {
    let file = glib::user_config_dir().join("freesky/config.toml");
    let text = match fs::read_to_string(&file) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Updates::default()),
        text => text.map_err(|error| strings::settings_unreadable(&file, &error.to_string()))?,
    };
    let config = toml::from_str::<Config>(&text);
    config.map(|config| config.updates).map_err(|error| strings::settings_unreadable(&file, error.message()))
}

/// The process that is FreeSky now.
fn owner(bus: &gio::DBusConnection) -> Option<u32> {
    let reply = bus.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetConnectionUnixProcessID",
        Some(&(APP_ID,).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        TO_ANSWER_MS,
        gio::Cancellable::NONE,
    );
    reply.ok()?.get::<(u32,)>().map(|(pid,)| pid)
}

fn bus() -> Option<gio::DBusConnection> {
    gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()
}

pub fn is_running() -> bool {
    bus().is_some_and(|bus| owner(&bus).is_some())
}

/// GTK answers this where it also draws, so a FreeSky that hangs does not.
fn reacts(bus: &gio::DBusConnection) -> bool {
    let path = format!("/{}", APP_ID.replace('.', "/"));
    let flags = gio::DBusCallFlags::NO_AUTO_START;
    bus.call_sync(
        Some(APP_ID),
        &path,
        "org.gtk.Actions",
        "List",
        None,
        None,
        flags,
        TO_ANSWER_MS,
        gio::Cancellable::NONE,
    )
    .is_ok()
}

fn desktop_is_there() -> bool {
    let name = env::var_os("WAYLAND_DISPLAY").unwrap_or_else(|| "wayland-0".into());
    UnixStream::connect(glib::user_runtime_dir().join(name)).is_ok()
}

/// To be called before anything else. If a new version waits, it is started instead of this one, and this returns
/// what to end with. `None`: this one goes on, because nothing waits, FreeSky runs already, or the new one does
/// not run here.
pub fn start_newer() -> Option<glib::ExitCode> {
    // Before anything can move it away.
    let home = home();
    let args: Vec<_> = env::args_os().collect();
    let words: Vec<_> = args.iter().map(|arg| arg.to_string_lossy()).collect();
    let command = parse_args(&words).ok().filter(|command| !command.demo)?;
    if !matches!(command.action, CliAction::Open | CliAction::Toggle | CliAction::Ask(_) | CliAction::Settings) {
        return None;
    }
    let (home, running) = (home?, Version::parse(&version()).ok()?);
    let next = home.next().filter(|next| next.cmp_precedence(&running).is_gt())?;
    let bus = bus()?;
    let begun = Instant::now();
    while let Some(owner) = owner(&bus) {
        // After a restart the bus takes a moment to notice that this process is somebody else now.
        if owner != std::process::id() || begun.elapsed() > Duration::from_secs(5) {
            return None;
        }
        sleep(Duration::from_millis(20));
    }
    if !desktop_is_there() {
        return None;
    }
    let answers = |pid| owner(&bus) == Some(pid) && reacts(&bus);
    // Where there is one already, a second one only passes on what it was asked for, and ends.
    let is_possible = || desktop_is_there() && owner(&bus).is_none();
    let patience = match rehearsal() {
        None => Patience::default(),
        Some(_) => Patience { to_stay: Duration::from_secs(1), ..Patience::default() },
    };
    match trial::start(&home, &next, &args[1..], patience, answers, is_possible) {
        Trial::Passed => Some(glib::ExitCode::SUCCESS),
        Trial::Ended(code) => Some(glib::ExitCode::from(u8::try_from(code).unwrap_or(1))),
        Trial::Failed => {
            eprintln!("freesky: {}", strings::does_not_start(&next.to_string(), &running.to_string()));
            None
        }
        // The one that is just starting gets what this one was asked for, as always.
        Trial::Busy => None,
    }
}

/// Becomes a fresh FreeSky. Returns only if that fails. Everything has to be closed before.
pub fn restart(args: &[&str]) -> glib::ExitCode {
    let error = match lasting_program() {
        Ok(program) => Command::new(program).args(args).exec(),
        Err(error) => error,
    };
    eprintln!("freesky: {}", strings::restart_failed(&error.to_string()));
    glib::ExitCode::FAILURE
}

/// `freesky update` while FreeSky does not run. The next start is the new version.
pub fn update_here() -> glib::ExitCode {
    let failed = |why: &str| {
        eprintln!("{why}");
        glib::ExitCode::FAILURE
    };
    let updates = match settings() {
        Ok(updates) => updates,
        Err(error) => return failed(&error),
    };
    let updater = match updater() {
        Ok(updater) => updater,
        Err(error) => return failed(&strings::updates_unavailable(&error.to_string())),
    };
    updater.follow(Updates { automatic: false, ..updates });
    let status = glib::MainContext::default().block_on(look(&updater, |line| println!("{line}")));
    let (line, is_good) = strings::update_in_terminal(&status, is_packaged(), strings::Then::StartsLater);
    if !is_good {
        return failed(&line);
    }
    println!("{line}");
    glib::ExitCode::SUCCESS
}

/// Asks for a new version, and returns once there is an answer. `tell` hears what takes long.
pub async fn look(updater: &Updater, tell: impl Fn(String)) -> Status {
    updater.look();
    let mut status = updater.status();
    let mut told = false;
    loop {
        let now = status.borrow_and_update().clone();
        if let Status::Downloading { version, .. } = &now
            && !std::mem::replace(&mut told, true)
        {
            tell(strings::downloading(version));
        }
        if now.is_final() || status.changed().await.is_err() {
            return now;
        }
    }
}

/// How a desktop entry has to write a path.
pub fn quoted(program: &Path) -> String {
    freesky_update::quoted(program)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_for_trying_something_out_never_looks() {
        assert!(home().is_none());
        assert_eq!(version(), env!("CARGO_PKG_VERSION"));
        assert_eq!(quiet(), QUIET);
        assert_eq!(*updater().unwrap().status().borrow(), Status::NotOurs);
    }
}
