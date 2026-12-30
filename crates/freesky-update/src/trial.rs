//! The first start of a new version. The old one starts it and looks on, because a program that does not start
//! cannot bring the old one back.

use std::{
    ffi::OsString,
    io::{self, ErrorKind, Read},
    path::Path,
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

use semver::Version;

use crate::Home;

const LOOK_EVERY: Duration = Duration::from_millis(200);
/// To say its version, which takes a few milliseconds.
const TO_ANSWER: Duration = Duration::from_secs(20);

/// How long a first start may take. The tests are less patient.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
    /// Until it answers.
    pub to_come: Duration,
    /// For so long it has to go on answering.
    pub to_stay: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self { to_come: Duration::from_secs(30), to_stay: Duration::from_secs(10) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trial {
    /// It runs, and is the one from now on.
    Passed,
    /// It has ended with this code before that was clear, and without a fault. It is tried again next time.
    Ended(i32),
    /// It does not run here. The old one goes on, and will not try it again.
    Failed,
    /// Somebody else is at it: another start, or an update.
    Busy,
}

/// Starts the version that waits, and returns once it is clear how that went.
///
/// `answers`: whether the process with this number is FreeSky and reacts. `is_possible`: whether another FreeSky could
/// begin at this moment. If not, the new one is not to blame.
pub fn start(
    home: &Home,
    version: &Version,
    args: &[OsString],
    patience: Patience,
    answers: impl Fn(u32) -> bool,
    is_possible: impl Fn() -> bool,
) -> Trial {
    let Ok(Some(_lock)) = home.lock(false) else { return Trial::Busy };
    let refuse = || {
        if let Err(error) = home.refuse(version) {
            eprintln!("freesky: {version} does not start here, and could not be removed: {error}");
        }
        Trial::Failed
    };
    let Ok(mut child) = Command::new(home.program_of(version)).args(args).spawn() else { return refuse() };
    let begun = Instant::now();
    let (mut came, mut has_answered) = (None::<Instant>, false);
    loop {
        sleep(LOOK_EVERY);
        match child.try_wait() {
            Ok(None) => {}
            // Somebody has quit it.
            Ok(Some(status)) if status.success() && has_answered => return Trial::Ended(0),
            // Such as a desktop that has ended.
            Ok(Some(status)) if !is_possible() => return Trial::Ended(status.code().unwrap_or(1)),
            Ok(Some(_)) | Err(_) => return refuse(),
        }
        if answers(child.id()) {
            has_answered = true;
            let came = *came.get_or_insert_with(Instant::now);
            if came.elapsed() >= patience.to_stay {
                return match home.settle(version) {
                    Ok(()) => Trial::Passed,
                    // It runs, and that is what counts. Next time it is tried again.
                    Err(error) => {
                        eprintln!("freesky: {version} runs, but could not be made the one to start: {error}");
                        Trial::Passed
                    }
                };
            }
        } else {
            came = None;
        }
        if came.is_none() && begun.elapsed() >= patience.to_come + patience.to_stay {
            end(&mut child);
            return if is_possible() { refuse() } else { Trial::Ended(1) };
        }
    }
}

fn end(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Whether a version can be started at all: it finds its libraries, and is what it is said to be.
pub(crate) fn says_its_version(program: &Path, version: &Version) -> io::Result<bool> {
    let run = || {
        Command::new(program).arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
    };
    let mut tries = 0;
    let mut child = loop {
        match run() {
            // Another thread has just started something, which holds the new file open for a moment.
            Err(error) if error.kind() == ErrorKind::ExecutableFileBusy && tries < 20 => {
                tries += 1;
                sleep(Duration::from_millis(50));
            }
            // It is there, but nothing that this computer could run.
            Err(error) if matches!(error.kind(), ErrorKind::StorageFull | ErrorKind::OutOfMemory) => return Err(error),
            Err(_) => return Ok(false),
            Ok(child) => break child,
        }
    };
    let begun = Instant::now();
    let status = loop {
        match child.try_wait()? {
            Some(status) => break status,
            None if begun.elapsed() >= TO_ANSWER => {
                end(&mut child);
                return Ok(false);
            }
            None => sleep(Duration::from_millis(20)),
        }
    };
    let mut said = String::new();
    if let Some(out) = child.stdout.take() {
        out.take(1000).read_to_string(&mut said)?;
    }
    Ok(status.success() && said.trim() == format!("FreeSky {version}"))
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, fs};

    use super::*;
    use crate::home::tests::{add, installed, version, versions};

    const SHORT: Patience = Patience { to_come: Duration::from_millis(600), to_stay: Duration::from_millis(500) };

    struct Bench {
        dir: tempfile::TempDir,
        home: Home,
    }

    fn waiting(does: &str) -> Bench {
        let dir = tempfile::tempdir().unwrap();
        let home = installed(dir.path(), "0.1.0");
        add(dir.path(), "0.1.1", does);
        home.set_next(&version("0.1.1")).unwrap();
        Bench { dir, home }
    }

    impl Bench {
        fn start(&self, answers: impl Fn(u32) -> bool, is_possible: bool) -> Trial {
            let args = ["--background".into()];
            start(&self.home, &version("0.1.1"), &args, SHORT, answers, || is_possible)
        }

        fn stays_at_the_old_one(&self) {
            assert_eq!((self.home.current(), self.home.next()), (Some(version("0.1.0")), None));
            assert_eq!(self.home.refused(), Some(version("0.1.1")));
            assert_eq!(versions(&self.home), ["0.1.0"]);
        }

        fn still_waits(&self) {
            assert_eq!((self.home.current(), self.home.next()), (Some(version("0.1.0")), Some(version("0.1.1"))));
            assert_eq!(self.home.refused(), None);
        }
    }

    #[test]
    fn one_that_runs_is_the_one_from_now_on() {
        let bench = waiting("echo \"$1\" > \"$0.args\"; exec sleep 5");
        let seen = Cell::new(0);
        let answers = |pid| {
            seen.set(pid);
            true
        };
        assert_eq!(bench.start(answers, true), Trial::Passed);
        assert_eq!((bench.home.current(), bench.home.next()), (Some(version("0.1.1")), None));
        let args = bench.dir.path().join("freesky/versions/0.1.1/bin/freesky.args");
        assert_eq!(fs::read_to_string(args).unwrap(), "--background\n", "it gets what the old one was given");
        assert!(fs::exists(format!("/proc/{}", seen.get())).unwrap(), "and goes on");
        let _ = Command::new("kill").arg(seen.get().to_string()).status();
    }

    #[test]
    fn two_starts_at_once_do_not_try_it_twice() {
        let bench = waiting("exec sleep 5");
        let other = bench.home.lock(false).unwrap();
        assert_eq!(bench.start(|_| true, true), Trial::Busy);
        bench.still_waits();
        drop(other);
    }

    #[test]
    fn one_that_falls_over_brings_the_old_one_back() {
        for does in ["exit 1", "sleep 0.3; kill -SEGV $$"] {
            let bench = waiting(does);
            assert_eq!(bench.start(|_| true, true), Trial::Failed, "{does}");
            bench.stays_at_the_old_one();
        }
        let silent = waiting("exit 0");
        assert_eq!(silent.start(|_| false, true), Trial::Failed, "it ends at once, and says that all is well");
        silent.stays_at_the_old_one();
        let bench = waiting("exit 0");
        fs::write(bench.home.program_of(&version("0.1.1")), "not a program").unwrap();
        assert_eq!(bench.start(|_| true, true), Trial::Failed);
        bench.stays_at_the_old_one();
    }

    #[test]
    fn one_that_hangs_is_ended_and_brings_the_old_one_back() {
        let bench = waiting("exec sleep 30");
        let seen = Cell::new(0);
        let answers = |pid| {
            seen.set(pid);
            false
        };
        assert_eq!(bench.start(answers, true), Trial::Failed);
        bench.stays_at_the_old_one();
        assert!(!fs::exists(format!("/proc/{}", seen.get())).unwrap());
    }

    #[test]
    fn it_is_not_blamed_for_what_others_do() {
        let quit = waiting("sleep 0.3");
        assert_eq!(quit.start(|_| true, true), Trial::Ended(0), "the user has quit it");
        quit.still_waits();
        let passed_on = waiting("exit 0");
        assert_eq!(passed_on.start(|_| false, false), Trial::Ended(0), "another FreeSky does it");
        passed_on.still_waits();
        let no_desktop = waiting("exit 7");
        assert_eq!(no_desktop.start(|_| false, false), Trial::Ended(7));
        no_desktop.still_waits();
    }

    #[test]
    fn a_program_has_to_say_who_it_is() {
        let bench = waiting("exit 0");
        let program = bench.home.program_of(&version("0.1.1"));
        assert!(says_its_version(&program, &version("0.1.1")).unwrap());
        assert!(!says_its_version(&program, &version("0.1.2")).unwrap(), "it is another one");
        fs::write(&program, "#!/bin/sh\necho 'libgtk-4.so.1: not found' >&2\nexit 127\n").unwrap();
        assert!(!says_its_version(&program, &version("0.1.1")).unwrap());
        fs::write(&program, "\x7fELF for another processor").unwrap();
        assert!(!says_its_version(&program, &version("0.1.1")).unwrap());
    }
}
