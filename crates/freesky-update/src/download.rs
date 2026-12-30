//! Gets files from FreeSky's page. A download goes on where it has stopped, also after a restart.

use std::{
    fs::File,
    io::{self, ErrorKind, Read},
    path::Path,
    time::Duration,
};

use aws_lc_rs::digest::{Context, SHA256};
use reqwest::{Client, Response, StatusCode, header, redirect::Policy};
use tokio::{
    io::AsyncWriteExt,
    task::spawn_blocking,
    time::{Instant, sleep},
};

use crate::feed::Release;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// So long without a byte is a lost connection.
const SILENCE: Duration = Duration::from_secs(30);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
const TELL_EVERY: Duration = Duration::from_millis(500);
/// So often in a row without a single byte. Then the page may have something else by now.
const TRIES: u32 = 8;

/// Why nothing more arrives.
#[derive(Debug)]
pub(crate) enum Halt {
    /// It is worth trying again in a while.
    Lost,
    /// There is no such file.
    Gone,
    /// Something else has arrived than what should have.
    Damaged,
    Disk(io::Error),
}

impl From<io::Error> for Halt {
    fn from(error: io::Error) -> Self {
        Self::Disk(error)
    }
}

/// Says which version asks, and nothing else.
pub(crate) fn client(version: &str) -> reqwest::Result<Client> {
    Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(SILENCE)
        // GitHub sends every download on to another server. The signature and the hash tell whether that was right.
        .redirect(Policy::custom(|attempt| {
            let opens = attempt.previous().iter().any(|url| url.scheme() == "https");
            match attempt.url().scheme() {
                "http" if opens => attempt.error("it leads to an open connection"),
                _ if attempt.previous().len() >= 5 => attempt.error("it leads in circles"),
                _ => attempt.follow(),
            }
        }))
        .user_agent(format!("freesky/{version}"))
        .build()
}

/// A small file as a whole.
pub(crate) async fn get(client: &Client, url: &str, most: usize) -> Result<Vec<u8>, Halt> {
    let mut response = client.get(url).send().await.map_err(|_| Halt::Lost)?;
    match response.status() {
        StatusCode::OK => {}
        StatusCode::NOT_FOUND | StatusCode::GONE => return Err(Halt::Gone),
        _ => return Err(Halt::Lost),
    }
    let mut content = Vec::new();
    while let Some(piece) = response.chunk().await.map_err(|_| Halt::Lost)? {
        content.extend_from_slice(&piece);
        if content.len() > most {
            return Err(Halt::Damaged);
        }
    }
    Ok(content)
}

/// What has arrived so far, and the hash of it.
struct Part {
    file: tokio::fs::File,
    hash: Context,
    done: u64,
}

impl Part {
    /// Goes on where an earlier attempt has ended.
    async fn open(path: &Path) -> io::Result<Self> {
        let path = path.to_path_buf();
        let read = move || {
            let mut file = File::options().read(true).append(true).create(true).open(path)?;
            let (mut hash, mut done, mut piece) = (Context::new(&SHA256), 0, vec![0; 1 << 20]);
            loop {
                match file.read(&mut piece) {
                    Ok(0) => return Ok((file, hash, done)),
                    Ok(n) => {
                        hash.update(&piece[..n]);
                        done += n as u64;
                    }
                    Err(error) if error.kind() == ErrorKind::Interrupted => {}
                    Err(error) => return Err(error),
                }
            }
        };
        let (file, hash, done) = spawn_blocking(read).await.map_err(io::Error::other)??;
        Ok(Self { file: tokio::fs::File::from_std(file), hash, done })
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
}

/// Returns once `path` holds exactly what the release says. `tell`: how much there is, and whether the connection is
/// waited for. After [`Halt::Lost`] what has arrived stays for the next time.
pub(crate) async fn fetch(
    client: &Client,
    release: &Release,
    path: &Path,
    first_pause: Duration,
    tell: impl Fn(u64, bool),
) -> Result<(), Halt> {
    let mut part = Part::open(path).await?;
    if part.done > release.bytes {
        part.begin_again().await?;
    }
    let (mut pause, mut tries) = (first_pause, 0);
    while part.done < release.bytes {
        let before = part.done;
        match receive(client, release, &mut part, &tell).await {
            Ok(()) => {}
            Err(Halt::Lost) => {
                if part.done > before {
                    (pause, tries) = (first_pause, 0);
                }
                tries += 1;
                if tries == TRIES {
                    return Err(Halt::Lost);
                }
                tell(part.done, true);
                sleep(pause).await;
                pause = (pause * 2).min(LONGEST_PAUSE);
            }
            Err(halt) => return Err(halt),
        }
    }
    let hash: String = part.hash.finish().as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
    if hash != release.sha256 {
        tokio::fs::remove_file(path).await?;
        return Err(Halt::Damaged);
    }
    Ok(())
}

fn is_page(response: &Response) -> bool {
    let kind = response.headers().get(header::CONTENT_TYPE).and_then(|kind| kind.to_str().ok());
    kind.is_some_and(|kind| kind.starts_with("text/html"))
}

async fn receive(client: &Client, release: &Release, part: &mut Part, tell: &impl Fn(u64, bool)) -> Result<(), Halt> {
    let bytes = release.bytes;
    let mut request = client.get(&release.url);
    if part.done > 0 {
        request = request.header(header::RANGE, format!("bytes={}-", part.done));
    }
    let mut response = request.send().await.map_err(|_| Halt::Lost)?;
    match response.status() {
        StatusCode::NOT_FOUND | StatusCode::GONE => return Err(Halt::Gone),
        StatusCode::RANGE_NOT_SATISFIABLE => {
            part.begin_again().await?;
            return Err(Halt::Lost);
        }
        StatusCode::PARTIAL_CONTENT => {
            let range = response.headers().get(header::CONTENT_RANGE).and_then(|range| range.to_str().ok());
            if range != Some(format!("bytes {}-{}/{bytes}", part.done, bytes - 1).as_str()) {
                part.begin_again().await?;
                return Err(Halt::Lost);
            }
        }
        // The page on which a hotel wants to know the number of the room.
        _ if is_page(&response) => return Err(Halt::Lost),
        // It does not know how to go on in the middle. Not everybody says how much there is.
        StatusCode::OK if response.content_length().is_none_or(|length| length == bytes) => part.begin_again().await?,
        _ => return Err(Halt::Lost),
    }
    let is_measured = response.content_length().is_some();
    tell(part.done, false);
    let mut told_at = Instant::now();
    while part.done < bytes {
        let Some(piece) = response.chunk().await.map_err(|_| Halt::Lost)? else {
            if !is_measured && response.status() == StatusCode::OK {
                // It was all there is, so it was something else.
                part.begin_again().await?;
            }
            return Err(Halt::Lost);
        };
        let missing = usize::try_from(bytes - part.done).unwrap_or(usize::MAX);
        part.add(&piece[..piece.len().min(missing)]).await?;
        if told_at.elapsed() >= TELL_EVERY {
            told_at = Instant::now();
            tell(part.done, false);
        }
    }
    Ok(())
}
