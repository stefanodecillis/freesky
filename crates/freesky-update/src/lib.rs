//! How a new version of FreeSky gets onto a Linux computer: it is looked for, fetched, checked, and lies ready
//! beside the one that runs. Whoever owns the windows decides when to restart ([`rest`]), and the first start is
//! watched by the old version ([`trial`]).
//!
//! Only an installation in the user's own folder is touched ([`Home::of`]). `docs/linux.md` describes the whole way.

use std::{
    cell::Cell,
    fs::{self, File},
    future::pending,
    io::{self, ErrorKind},
    pin::pin,
    sync::Arc,
    thread,
    time::{Duration, SystemTime},
};

use freesky_api::config::{UpdateChannel, Updates};
use rustix::fs::statvfs;
use tokio::{
    sync::{mpsc, watch},
    task::spawn_blocking,
    time::sleep,
};

mod download;
mod feed;
mod home;
pub mod rest;
pub mod trial;
mod unpack;

pub use feed::{Source, notes_of};
pub use home::{Home, quoted};
pub use semver::Version;

use download::Halt;
use feed::{Refusal, Release};

/// A feed is a few hundred bytes.
const MOST_FEED: usize = 64 << 10;
/// Stays free. A full disk is trouble for everybody.
const SPARE: u64 = 100 << 20;
/// What a version takes on the disk, in archives of it.
const UNPACKED: u64 = 4;

/// What the user is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Somebody else puts this program in place: a package, or whoever has built it.
    NotOurs,
    /// `None` if nobody has looked since the start.
    UpToDate {
        checked: Option<SystemTime>,
    },
    Checking,
    /// `waiting`: the connection is lost. It goes on by itself.
    Downloading {
        version: String,
        done: u64,
        bytes: u64,
        waiting: bool,
    },
    /// The next start is this version.
    Ready {
        version: String,
        notes: String,
    },
    Failed {
        why: Fault,
    },
}

impl Status {
    /// Nothing is under way.
    pub fn is_final(&self) -> bool {
        !matches!(self, Self::Checking | Self::Downloading { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    Unreachable,
    /// The page has no versions of the chosen kind.
    NothingThere,
    /// Not signed by FreeSky's makers.
    Signature,
    /// It is signed, but this version of FreeSky does not understand it.
    Unreadable,
    NoBuild,
    Damaged,
    /// So many bytes have to be freed first.
    NoRoom {
        needed: u64,
    },
    /// It could not be saved or unpacked.
    NotPlaced,
    /// It was tried, and the old one had to come back.
    DoesNotStart {
        version: String,
    },
}

/// How often things happen. The tests have less time.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// After the start, which has enough to do.
    pub first: Duration,
    pub every: Duration,
    /// Up to so much later, or everybody would come at the same time.
    pub spread: Duration,
    /// After the page could not be reached.
    pub retry: Duration,
    /// Before a download goes on. Doubles each time.
    pub pause: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        let minutes = |minutes: u64| Duration::from_secs(minutes * 60);
        Self {
            first: Duration::from_secs(30),
            every: minutes(6 * 60),
            spread: minutes(60),
            retry: minutes(30),
            pause: Duration::from_secs(2),
        }
    }
}

pub struct Options {
    /// `None` if this installation is not FreeSky's to change.
    pub home: Option<Home>,
    pub running: Version,
    pub source: Source,
    pub pace: Pace,
}

enum Order {
    Follow(Updates),
    Look,
}

/// Works on a thread of its own, and ends with this. What it has fetched so far stays for the next time.
pub struct Updater {
    orders: mpsc::UnboundedSender<Order>,
    told: Arc<watch::Sender<Status>>,
}

impl Updater {
    /// Does nothing until it knows the settings.
    pub fn start(options: Options) -> io::Result<Self> {
        let Options { home, running, source, pace } = options;
        let Some(home) = home else {
            let told = Arc::new(watch::channel(Status::NotOurs).0);
            return Ok(Self { orders: mpsc::unbounded_channel().0, told });
        };
        let client = download::client(&running.to_string()).map_err(io::Error::other)?;
        let told = Arc::new(watch::channel(Status::UpToDate { checked: None }).0);
        let work = Work { home, running, source, pace, client, told: told.clone() };
        told.send_replace(work.at_rest(None, None));
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        let (orders, inbox) = mpsc::unbounded_channel();
        thread::Builder::new().name("updates".into()).spawn(move || {
            runtime.block_on(work.run(inbox));
            runtime.shutdown_background();
        })?;
        Ok(Self { orders, told })
    }

    pub fn status(&self) -> watch::Receiver<Status> {
        self.told.subscribe()
    }

    /// The settings, whenever they change.
    pub fn follow(&self, updates: Updates) {
        let _ = self.orders.send(Order::Follow(updates));
    }

    /// The user wants to know now, whatever the settings say.
    pub fn look(&self) {
        if self.orders.send(Order::Look).is_ok() {
            // At once, so that whoever has asked does not take the old answer for the new one.
            self.told.send_if_modified(|status| {
                let is_idle = status.is_final() && *status != Status::NotOurs;
                if is_idle {
                    *status = Status::Checking;
                }
                is_idle
            });
        }
    }
}

struct Work {
    home: Home,
    running: Version,
    source: Source,
    pace: Pace,
    client: reqwest::Client,
    told: Arc<watch::Sender<Status>>,
}

/// The clock goes on while the computer sleeps, and a timer does not.
async fn until(due: Option<SystemTime>, longest: Duration) {
    const GLANCE: Duration = Duration::from_secs(5 * 60);
    let Some(due) = due else { return pending().await };
    while let Ok(left) = due.duration_since(SystemTime::now()) {
        if left > longest {
            // Somebody has set the clock back.
            return;
        }
        sleep(left.min(GLANCE)).await;
    }
}

impl Work {
    async fn run(self, mut orders: mpsc::UnboundedReceiver<Order>) {
        let longest = self.pace.first + self.pace.every + self.pace.spread;
        let mut updates: Option<Updates> = None;
        let (mut due, mut checked, mut fault) = (None, None, None);
        loop {
            let asked = Cell::new(false);
            tokio::select! {
                order = orders.recv() => match order {
                    None => return,
                    Some(Order::Look) => asked.set(true),
                    Some(Order::Follow(new)) => {
                        let old = updates.replace(new.clone());
                        if old.as_ref() == Some(&new) {
                            continue;
                        }
                        self.give_up_nightly(new.channel);
                        self.told.send_if_modified(|status| {
                            // Otherwise the user has asked meanwhile, and gets the answer next.
                            let is_idle = status.is_final();
                            if is_idle {
                                *status = self.at_rest(checked, fault.clone());
                            }
                            is_idle
                        });
                        let wait = if old.is_none() { self.spread(self.pace.first) } else { Duration::ZERO };
                        due = new.automatic.then(|| SystemTime::now() + wait);
                        continue;
                    }
                },
                () = until(due, longest) => {}
            }
            let channel = updates.as_ref().map(|updates| updates.channel).unwrap_or_default();
            let found = {
                let mut look = pin!(self.look(channel, &asked));
                loop {
                    tokio::select! {
                        biased;
                        order = orders.recv() => match order {
                            None => return,
                            Some(Order::Look) => asked.set(true),
                            Some(Order::Follow(new)) => {
                                let goes_on = new.channel == channel && (new.automatic || asked.get());
                                updates = Some(new);
                                if !goes_on {
                                    break None;
                                }
                            }
                        },
                        found = &mut look => break Some(found),
                    }
                }
            };
            let is_automatic = updates.as_ref().is_some_and(|updates| updates.automatic);
            let wait = match found {
                // The user has changed their mind.
                None => {
                    self.give_up_nightly(updates.as_ref().map(|updates| updates.channel).unwrap_or_default());
                    Duration::ZERO
                }
                Some(Ok(())) => {
                    (checked, fault) = (Some(SystemTime::now()), None);
                    self.spread(self.pace.every)
                }
                // A page that is just being renewed looks like one that somebody has tampered with.
                Some(Err(Fault::Unreachable | Fault::Signature)) if !asked.get() => self.pace.retry,
                Some(Err(why)) => {
                    let is_passing = matches!(why, Fault::Unreachable | Fault::Signature);
                    let wait = if is_passing { self.pace.retry } else { self.spread(self.pace.every) };
                    fault = Some(why);
                    wait
                }
            };
            due = is_automatic.then(|| SystemTime::now() + wait);
            self.told.send_replace(self.at_rest(checked, fault.clone()));
        }
    }

    /// `from`, and a part of what lies between everybody.
    fn spread(&self, from: Duration) -> Duration {
        let mut random = [0; 2];
        let _ = aws_lc_rs::rand::fill(&mut random);
        let part = f64::from(u16::from_be_bytes(random)) / f64::from(u16::MAX);
        from + self.pace.spread.min(from).mul_f64(part)
    }

    /// Whoever wants finished versions only does not want the one that waits, either.
    fn give_up_nightly(&self, channel: UpdateChannel) {
        if channel == UpdateChannel::Stable && self.home.next().is_some_and(|version| !version.pre.is_empty()) {
            self.home.drop_next();
        }
    }

    /// What the next start brings, if that is newer: one that was fetched, or that `install.sh` has put there.
    fn waiting(&self) -> Option<Version> {
        let newer = |version: &Version| version.cmp_precedence(&self.running).is_gt();
        self.home.next().filter(newer).or_else(|| self.home.current().filter(newer))
    }

    fn at_rest(&self, checked: Option<SystemTime>, fault: Option<Fault>) -> Status {
        if let Some(version) = self.waiting() {
            return Status::Ready { notes: notes_of(&version), version: version.to_string() };
        }
        let refused = self.home.refused().filter(|version| version.cmp_precedence(&self.running).is_gt());
        let refused = || refused.map(|version| Fault::DoesNotStart { version: version.to_string() });
        match fault.or_else(refused) {
            Some(why) => Status::Failed { why },
            None => Status::UpToDate { checked },
        }
    }

    /// Returns when there is nothing new, or when it lies ready.
    async fn look(&self, channel: UpdateChannel, asked: &Cell<bool>) -> Result<(), Fault> {
        // What has been signed may be replaced while it is downloaded. Then its page says so the second time.
        for is_last in [false, true] {
            if self.waiting().is_none() || asked.get() {
                self.told.send_replace(Status::Checking);
            }
            if asked.get() && self.home.left().is_some() {
                self.home.forgive();
            }
            let Some(release) = self.ask(channel).await? else { return Ok(()) };
            if self.home.refused().as_ref() == Some(&release.version) {
                if !asked.get() {
                    return Err(Fault::DoesNotStart { version: release.version.to_string() });
                }
                self.home.forgive();
            }
            match self.fetch(&release).await {
                Err(Fault::Damaged | Fault::NothingThere) if !is_last => sleep(self.pace.pause).await,
                result => return result,
            }
        }
        unreachable!("the last time returns")
    }

    async fn ask(&self, channel: UpdateChannel) -> Result<Option<Release>, Fault> {
        // Whoever has gone back from a version waits for the next one.
        let newest = [self.waiting(), self.home.left(), Some(self.running.clone())].into_iter().flatten();
        let newest = newest.max_by(Version::cmp_precedence).expect("one runs");
        let (url, most) = (self.source.of(channel), MOST_FEED);
        let mut refusal = Refusal::Signature;
        // The two files are replaced one after the other, and somebody may come between.
        for _ in 0..2 {
            let feed = download::get(&self.client, url, most).await.map_err(fault_of)?;
            refusal = match download::get(&self.client, &format!("{url}.sig"), most).await {
                Ok(signature) => match feed::read(&feed, &signature, &self.source, channel, &newest) {
                    Ok(release) => return Ok(release),
                    Err(why) => why,
                },
                Err(Halt::Gone) => Refusal::Signature,
                Err(halt) => return Err(fault_of(halt)),
            };
            if refusal != Refusal::Signature {
                break;
            }
            sleep(self.pace.pause).await;
        }
        Err(match refusal {
            Refusal::Signature => Fault::Signature,
            Refusal::Nonsense => Fault::Unreadable,
            Refusal::NoBuild => Fault::NoBuild,
        })
    }

    async fn fetch(&self, release: &Release) -> Result<(), Fault> {
        // Another FreeSky may be at it, such as `freesky update` in a terminal.
        let home = self.home.clone();
        let lock = spawn_blocking(move || home.lock(true)).await.map_err(|_| Fault::NotPlaced)?;
        let lock = lock.map_err(|error| disk(&error, 0))?;
        if self.waiting().as_ref() == Some(&release.version) {
            return Ok(());
        }
        let folder = self.home.root().join("download");
        fs::create_dir_all(&folder).map_err(|error| disk(&error, 0))?;
        let part = folder.join(format!("{}.part", &release.sha256[..16]));
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            if entry.path() != part {
                let _ = fs::remove_file(entry.path());
            }
        }
        let had = fs::metadata(&part).map_or(0, |part| part.len());
        let needed =
            (release.bytes.saturating_sub(had) + release.bytes * UNPACKED + SPARE).saturating_sub(self.room()?);
        if needed > 0 {
            return Err(Fault::NoRoom { needed });
        }
        let tell = |done, waiting| {
            let (version, bytes) = (release.version.to_string(), release.bytes);
            self.told.send_replace(Status::Downloading { version, done, bytes, waiting });
        };
        tell(had.min(release.bytes), false);
        download::fetch(&self.client, release, &part, self.pace.pause, tell).await.map_err(fault_of)?;
        let (home, running, version) = (self.home.clone(), self.running.clone(), release.version.clone());
        // This ends at once when the user changes their mind, and what puts it in place does not. So that has the lock,
        // and sees by this whether somebody still waits for it.
        let waits = Arc::new(());
        let waiting = Arc::downgrade(&waits);
        let placed = spawn_blocking(move || {
            let _lock = lock;
            place(&home, &running, &version, &part, || waiting.strong_count() > 0)
        });
        let placed = placed.await.map_err(|_| Fault::NotPlaced)?;
        drop(waits);
        placed.map_err(|error| disk(&error, SPARE))?.then_some(()).ok_or_else(|| {
            let version = release.version.to_string();
            Fault::DoesNotStart { version }
        })
    }

    fn room(&self) -> Result<u64, Fault> {
        let disk = statvfs(self.home.root()).map_err(|_| Fault::NotPlaced)?;
        Ok(disk.f_bavail.saturating_mul(disk.f_frsize))
    }
}

/// Unpacks what has been checked, and lets the next start take it. `false` if it cannot be started here.
fn place(
    home: &Home,
    running: &Version,
    version: &Version,
    archive: &std::path::Path,
    is_wanted: impl Fn() -> bool,
) -> io::Result<bool> {
    let dir = home.dir(version);
    let new = dir.with_file_name(".new");
    // Left behind by somebody who was interrupted.
    for old in [&new, &dir] {
        if old.exists() {
            fs::remove_dir_all(old)?;
        }
    }
    if let Err(error) = unpack::unpack(archive, &new) {
        let _ = fs::remove_dir_all(&new);
        if error.kind() != ErrorKind::StorageFull {
            let _ = fs::remove_file(archive);
        }
        return Err(error);
    }
    fs::rename(&new, &dir)?;
    File::open(dir.with_file_name("."))?.sync_all()?;
    fs::remove_file(archive)?;
    // What waited before goes on waiting until this one is known to be good.
    if !trial::says_its_version(&home.program_of(version), version)? {
        home.refuse(version)?;
        return Ok(false);
    }
    if is_wanted() {
        home.set_next(version)?;
    }
    // Also if that was at this very moment: whoever gives up a nightly looks for it only once.
    if !is_wanted() {
        if home.next().as_ref() == Some(version) {
            home.drop_next();
        }
        return fs::remove_dir_all(dir).map(|()| true);
    }
    let current = home.current();
    home.tidy(&[Some(running), Some(version), current.as_ref()].into_iter().flatten().collect::<Vec<_>>())?;
    Ok(true)
}

/// `lacks`: what to free if the disk is full.
fn disk(error: &io::Error, lacks: u64) -> Fault {
    match error.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Fault::NoRoom { needed: lacks.max(1) },
        _ => Fault::NotPlaced,
    }
}

fn fault_of(halt: Halt) -> Fault {
    match halt {
        Halt::Lost => Fault::Unreachable,
        Halt::Gone => Fault::NothingThere,
        Halt::Damaged => Fault::Damaged,
        Halt::Disk(error) => disk(&error, SPARE),
    }
}

#[cfg(test)]
mod tests;
