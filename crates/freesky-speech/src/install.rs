//! The one download that listening here needs. One task owns the folder and takes one order at a time, so there is
//! never more than one, and what is being written nobody else touches.

use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read},
    path::{Path, PathBuf},
    time::Duration,
};

use aws_lc_rs::digest::{Context, SHA256};
use freesky_api::speech::{OnDevice, SetupFault};
use reqwest::{StatusCode, header, redirect::Policy};
use tokio::{
    io::AsyncWriteExt,
    sync::{mpsc, oneshot, watch},
    task::spawn_blocking,
    time::{Instant, sleep},
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// So long without a byte is a lost connection.
const SILENCE: Duration = Duration::from_secs(30);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
const TELL_EVERY: Duration = Duration::from_millis(500);
/// Stays free. A full disk is trouble for everybody.
const SPARE: u64 = 100 << 20;

/// What is downloaded.
#[derive(Clone)]
pub(crate) struct Pack {
    pub url: String,
    pub sha256: String,
    pub bytes: u64,
    /// Another version gets another name.
    pub file: String,
}

/// How things are here. The tests have other circumstances.
#[derive(Clone)]
pub(crate) struct Site {
    pub dir: PathBuf,
    /// Doubles each time.
    pub first_pause: Duration,
    /// Bytes that can still be written.
    pub room: fn(&Path) -> io::Result<u64>,
}

impl Site {
    pub fn at(dir: PathBuf) -> Self {
        let room = |dir: &Path| Ok(rustix::fs::statvfs(dir).map(|disk| disk.f_bavail.saturating_mul(disk.f_frsize))?);
        Self { dir, first_pause: Duration::from_secs(2), room }
    }
}

enum Order {
    Install,
    Cancel,
    Remove,
    /// Whether the file is still what it was. If not it goes, and the user hears of it.
    Check(oneshot::Sender<bool>),
}

/// The task ends with this, and leaves what it has so far for the next time.
pub(crate) struct Installer {
    orders: mpsc::UnboundedSender<Order>,
    state: watch::Receiver<OnDevice>,
    file: PathBuf,
}

impl Installer {
    /// Must be called inside a tokio runtime.
    pub fn start(pack: Pack, site: Site) -> Self {
        let file = site.dir.join(&pack.file);
        // It got this name only after it had been checked.
        let is_there = fs::metadata(&file).is_ok_and(|file| file.len() == pack.bytes);
        let bytes = pack.bytes;
        let (told, state) =
            watch::channel(if is_there { OnDevice::Ready { bytes } } else { OnDevice::Absent { bytes } });
        let (orders, inbox) = mpsc::unbounded_channel();
        let part = site.dir.join(format!("{}.part", pack.file));
        tokio::spawn(Work { pack, site, file: file.clone(), part, told }.run(inbox));
        Self { orders, state, file }
    }

    pub fn state(&self) -> watch::Receiver<OnDevice> {
        self.state.clone()
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    pub fn install(&self) {
        let _ = self.orders.send(Order::Install);
    }

    pub fn cancel(&self) {
        let _ = self.orders.send(Order::Cancel);
    }

    pub fn remove(&self) {
        let _ = self.orders.send(Order::Remove);
    }

    pub async fn is_whole(&self) -> bool {
        let (reply, answer) = oneshot::channel();
        let _ = self.orders.send(Order::Check(reply));
        answer.await.unwrap_or(false)
    }
}

struct Work {
    pack: Pack,
    site: Site,
    file: PathBuf,
    part: PathBuf,
    told: watch::Sender<OnDevice>,
}

/// The hash of a file so far, and how long it is.
fn read_through(file: &mut File) -> io::Result<(Context, u64)> {
    let (mut hash, mut length, mut piece) = (Context::new(&SHA256), 0, vec![0; 1 << 20]);
    loop {
        match file.read(&mut piece) {
            Ok(0) => return Ok((hash, length)),
            Ok(n) => {
                hash.update(&piece[..n]);
                length += n as u64;
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

/// What has arrived so far, and the hash of it.
struct Part {
    file: tokio::fs::File,
    hash: Context,
    done: u64,
}

impl Part {
    /// Goes on where an earlier attempt has ended.
    async fn open(path: PathBuf, bytes: u64) -> io::Result<Self> {
        let read = move || {
            let mut file = File::options().read(true).append(true).create(true).open(path)?;
            read_through(&mut file).map(|(hash, done)| (file, hash, done))
        };
        let (file, hash, done) = spawn_blocking(read).await.map_err(io::Error::other)??;
        let mut part = Self { file: tokio::fs::File::from_std(file), hash, done };
        if part.done > bytes {
            part.begin_again().await?;
        }
        Ok(part)
    }

    async fn begin_again(&mut self) -> io::Result<()> {
        self.file.set_len(0).await?;
        (self.hash, self.done) = (Context::new(&SHA256), 0);
        Ok(())
    }

    /// Only what has been written counts, or a full disk would be noticed too late.
    async fn add(&mut self, piece: &[u8]) -> io::Result<()> {
        self.file.write_all(piece).await?;
        self.file.flush().await?;
        self.hash.update(piece);
        self.done += piece.len() as u64;
        Ok(())
    }

    /// `true` if it is what it should be. Then it is safely on the disk.
    async fn finish(self, sha256: &str) -> io::Result<bool> {
        let is_right = in_hex(self.hash.finish().as_ref()) == sha256;
        if is_right {
            self.file.sync_all().await?;
        }
        Ok(is_right)
    }
}

fn in_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Why nothing more arrives.
enum Halt {
    /// It is worth trying again in a while.
    Lost,
    Fault(SetupFault),
}

impl From<io::Error> for Halt {
    fn from(error: io::Error) -> Self {
        Self::Fault(fault_of(&error))
    }
}

fn fault_of(error: &io::Error) -> SetupFault {
    match error.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => SetupFault::NoRoom,
        _ => SetupFault::Disk,
    }
}

impl Work {
    async fn run(self, mut orders: mpsc::UnboundedReceiver<Order>) {
        let mut next = orders.recv().await;
        while let Some(order) = next.take() {
            let mut state = *self.told.borrow();
            let mut checked = None;
            match order {
                Order::Install if state.is_ready() => {}
                Order::Install => {
                    let download = self.download();
                    tokio::pin!(download);
                    state = loop {
                        tokio::select! {
                            biased;
                            order = orders.recv() => match order {
                                // It is under way.
                                Some(Order::Install) => {}
                                // There is nothing yet that could be whole.
                                Some(Order::Check(reply)) => drop(reply.send(false)),
                                Some(order) => {
                                    next = Some(order);
                                    break *self.told.borrow();
                                }
                                None => return,
                            },
                            state = &mut download => break state,
                        }
                    };
                }
                Order::Cancel if state.is_ready() => {}
                Order::Cancel => {
                    let _ = fs::remove_file(&self.part);
                    state = self.absent();
                }
                Order::Remove => {
                    let _ = fs::remove_file(&self.part);
                    state = match fs::remove_file(&self.file) {
                        Err(error) if error.kind() != ErrorKind::NotFound => state,
                        _ => self.absent(),
                    };
                }
                Order::Check(reply) => {
                    let path = self.file.clone();
                    let read = spawn_blocking(move || read_through(&mut File::open(path)?)).await;
                    let is_right = |(hash, _): (Context, u64)| in_hex(hash.finish().as_ref()) == self.pack.sha256;
                    let is_whole = read.is_ok_and(|read| read.is_ok_and(is_right));
                    if !is_whole && state.is_ready() {
                        let _ = fs::remove_file(&self.file);
                        state = self.failed(SetupFault::Damaged, 0);
                    }
                    checked = Some((reply, is_whole));
                }
            }
            self.told.send_if_modified(|told| std::mem::replace(told, state) != state);
            // Last, so that whoever has asked finds the state that goes with it.
            if let Some((reply, is_whole)) = checked {
                let _ = reply.send(is_whole);
            }
            if next.is_none() {
                next = orders.recv().await;
            }
        }
    }

    fn absent(&self) -> OnDevice {
        OnDevice::Absent { bytes: self.pack.bytes }
    }

    fn failed(&self, why: SetupFault, needed: u64) -> OnDevice {
        OnDevice::Failed { why, needed, bytes: self.pack.bytes }
    }

    fn progress(&self, done: u64, waiting: bool) {
        self.told.send_replace(OnDevice::Downloading { done, bytes: self.pack.bytes, waiting });
    }

    /// Lasts until it is there, or until the user has to do something.
    async fn download(&self) -> OnDevice {
        // What has been damaged on the way may arrive well the second time.
        for _ in 0..2 {
            match self.fetch().await {
                Ok(true) => return OnDevice::Ready { bytes: self.pack.bytes },
                Ok(false) => {}
                Err(SetupFault::NoRoom) => {
                    let done = fs::metadata(&self.part).map_or(0, |part| part.len());
                    return self.failed(SetupFault::NoRoom, self.lacking(done).unwrap_or(0).max(1));
                }
                Err(why) => return self.failed(why, 0),
            }
        }
        self.failed(SetupFault::Damaged, 0)
    }

    /// So many bytes have to be freed first.
    fn lacking(&self, done: u64) -> io::Result<u64> {
        let missing = self.pack.bytes.saturating_sub(done);
        Ok(if missing == 0 { 0 } else { (missing + SPARE).saturating_sub((self.site.room)(&self.site.dir)?) })
    }

    /// `false` if something else has arrived than what should have.
    async fn fetch(&self) -> Result<bool, SetupFault> {
        let had = fs::metadata(&self.part).map_or(0, |part| part.len());
        self.progress(had.min(self.pack.bytes), false);
        let bytes = self.pack.bytes;
        fs::create_dir_all(&self.site.dir).map_err(|error| fault_of(&error))?;
        if self.lacking(had).map_err(|error| fault_of(&error))? > 0 {
            return Err(SetupFault::NoRoom);
        }
        let mut part = Part::open(self.part.clone(), bytes).await.map_err(|error| fault_of(&error))?;
        let client = self.client().map_err(|_| SetupFault::Disk)?;
        let mut pause = self.site.first_pause;
        while part.done < bytes {
            let before = part.done;
            match self.receive(&client, &mut part).await {
                Ok(()) => {}
                Err(Halt::Fault(why)) => return Err(why),
                Err(Halt::Lost) => {
                    if part.done > before {
                        pause = self.site.first_pause;
                    }
                    self.progress(part.done, true);
                    sleep(pause).await;
                    pause = (pause * 2).min(LONGEST_PAUSE);
                }
            }
        }
        let is_right = part.finish(&self.pack.sha256).await.map_err(|error| fault_of(&error))?;
        let moved = if is_right { fs::rename(&self.part, &self.file) } else { fs::remove_file(&self.part) };
        moved.map_err(|error| fault_of(&error))?;
        Ok(is_right)
    }

    /// Without any key, so unlike the client for the providers it may be sent on to another server: the hash
    /// tells whether that has given us the right thing.
    fn client(&self) -> reqwest::Result<reqwest::Client> {
        reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(SILENCE)
            .redirect(Policy::custom(|attempt| {
                let opens = attempt.previous().iter().any(|url| url.scheme() == "https");
                match attempt.url().scheme() {
                    "http" if opens => attempt.error("it leads to an open connection"),
                    _ if attempt.previous().len() >= 5 => attempt.error("it leads in circles"),
                    _ => attempt.follow(),
                }
            }))
            .user_agent(concat!("freesky/", env!("CARGO_PKG_VERSION")))
            .build()
    }

    async fn receive(&self, client: &reqwest::Client, part: &mut Part) -> Result<(), Halt> {
        let bytes = self.pack.bytes;
        let mut request = client.get(&self.pack.url);
        if part.done > 0 {
            request = request.header(header::RANGE, format!("bytes={}-", part.done));
        }
        let mut response = request.send().await.map_err(|_| Halt::Lost)?;
        match response.status() {
            // The first is what Hugging Face answers for a page that is gone.
            StatusCode::UNAUTHORIZED | StatusCode::NOT_FOUND | StatusCode::GONE => {
                return Err(Halt::Fault(SetupFault::Gone));
            }
            StatusCode::RANGE_NOT_SATISFIABLE => {
                part.begin_again().await?;
                return Err(Halt::Lost);
            }
            StatusCode::PARTIAL_CONTENT => {
                let range = response.headers().get(header::CONTENT_RANGE).and_then(|range| range.to_str().ok());
                let wanted = format!("bytes {}-{}/{bytes}", part.done, bytes - 1);
                if range != Some(wanted.as_str()) {
                    part.begin_again().await?;
                    return Err(Halt::Lost);
                }
            }
            // It does not know how to go on in the middle.
            StatusCode::OK if response.content_length() == Some(bytes) => part.begin_again().await?,
            // Such as the page on which a hotel wants to know the number of the room.
            _ => return Err(Halt::Lost),
        }
        self.progress(part.done, false);
        let mut told_at = Instant::now();
        while part.done < bytes {
            let piece = response.chunk().await.map_err(|_| Halt::Lost)?.ok_or(Halt::Lost)?;
            let missing = usize::try_from(bytes - part.done).unwrap_or(usize::MAX);
            part.add(&piece[..piece.len().min(missing)]).await?;
            if told_at.elapsed() >= TELL_EVERY {
                told_at = Instant::now();
                self.progress(part.done, false);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
