use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering::SeqCst},
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};

use super::*;

const BYTES: usize = 300_000;
const PAUSE: Duration = Duration::from_millis(40);

fn content() -> Vec<u8> {
    (0..BYTES as u64).map(|n| (n * n % 251) as u8).collect()
}

/// What the server does with one request.
#[derive(Clone, Copy, Debug)]
enum Does {
    /// What was asked for.
    Serve,
    /// The same, but the connection breaks after so many bytes.
    Break(usize),
    /// After so many bytes nothing more comes.
    Stall(usize),
    /// Everything, whatever part was asked for.
    IgnoreRange,
    /// Another part than the one that was asked for.
    WrongRange,
    /// Something else of the same length.
    Damaged,
    /// A page with which a network greets its guests.
    Page,
    Status(u16),
}

struct Server {
    url: String,
    /// Where each request has begun.
    asked: Arc<Mutex<Vec<usize>>>,
}

/// Does the last thing for ever.
async fn server(does: &[Does]) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    let (asked, does) = (Arc::new(Mutex::new(vec![])), does.to_vec());
    let seen = asked.clone();
    tokio::spawn(async move {
        'next: loop {
            let (mut connection, _) = listener.accept().await.unwrap();
            let mut request = vec![];
            while !request.ends_with(b"\r\n\r\n") {
                // Whoever has given up says nothing.
                let Ok(byte) = connection.read_u8().await else { continue 'next };
                request.push(byte);
            }
            let request = String::from_utf8(request).unwrap().to_lowercase();
            let range = request.split_once("range: bytes=").and_then(|(_, range)| range.split_once('-'));
            let from: usize = range.map_or(0, |(from, _)| from.parse().unwrap());
            let turn = {
                let mut seen = seen.lock().unwrap();
                seen.push(from);
                seen.len() - 1
            };
            let does = does[turn.min(does.len() - 1)];
            tokio::spawn(async move {
                let content = content();
                let (status, range, body) = match does {
                    Does::Status(status) => (status, None, b"no".to_vec()),
                    Does::Page => (200, None, b"<html>Welcome! Which room?</html>".to_vec()),
                    Does::IgnoreRange => (200, None, content),
                    Does::Damaged => (200, None, vec![7; BYTES]),
                    Does::WrongRange => (206, Some(from + 1), content[from + 1..].to_vec()),
                    _ if from > 0 => (206, Some(from), content[from..].to_vec()),
                    _ => (200, None, content),
                };
                let range =
                    range.map(|at| format!("content-range: bytes {at}-{}/{BYTES}\r\n", BYTES - 1)).unwrap_or_default();
                let head = format!(
                    "HTTP/1.1 {status} X\r\n{range}content-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let end = if let Does::Break(n) | Does::Stall(n) = does { n } else { body.len() };
                // The other side may have gone.
                let _ = connection.write_all(head.as_bytes()).await;
                let _ = connection.write_all(&body[..end]).await;
                let _ = connection.flush().await;
                if matches!(does, Does::Stall(_)) {
                    sleep(Duration::from_secs(60)).await;
                }
            });
        }
    });
    Server { url, asked }
}

struct Bench {
    dir: tempfile::TempDir,
    pack: Pack,
    installer: Installer,
    server: Server,
}

const PLENTY: fn(&Path) -> io::Result<u64> = |_| Ok(u64::MAX);

fn installer(dir: &Path, pack: &Pack, room: fn(&Path) -> io::Result<u64>) -> Installer {
    Installer::start(pack.clone(), Site { dir: dir.into(), first_pause: PAUSE, room })
}

async fn bench_with(does: &[Does], room: fn(&Path) -> io::Result<u64>) -> Bench {
    let server = server(does).await;
    let mut hash = Context::new(&SHA256);
    hash.update(&content());
    let sha256 = in_hex(hash.finish().as_ref());
    let pack = Pack { url: server.url.clone(), sha256, bytes: BYTES as u64, file: "ear.gguf".into() };
    let dir = tempfile::tempdir().unwrap();
    let installer = installer(&dir.path().join("speech"), &pack, room);
    Bench { dir, pack, installer, server }
}

async fn bench(does: &[Does]) -> Bench {
    bench_with(does, PLENTY).await
}

impl Bench {
    /// The state once it is one that lasts, or is what is looked for.
    async fn until(&self, what: impl Fn(&OnDevice) -> bool) -> OnDevice {
        let mut state = self.installer.state();
        let found = timeout(Duration::from_secs(10), state.wait_for(what)).await;
        *found.unwrap_or_else(|_| panic!("still {:?}", *self.installer.state().borrow())).unwrap()
    }

    async fn ready(&self) {
        self.until(|state| state.is_ready()).await;
        assert_eq!(fs::read(self.installer.file()).unwrap(), content());
        assert_eq!(self.files(), ["ear.gguf"], "nothing else is left");
    }

    async fn failed(&self) -> (SetupFault, u64) {
        match self.until(|state| matches!(state, OnDevice::Failed { .. })).await {
            OnDevice::Failed { why, needed, .. } => (why, needed),
            _ => unreachable!(),
        }
    }

    fn files(&self) -> Vec<String> {
        let dir = fs::read_dir(self.dir.path().join("speech")).into_iter().flatten();
        dir.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect()
    }

    fn asked(&self) -> Vec<usize> {
        self.server.asked.lock().unwrap().clone()
    }

    fn part(&self) -> u64 {
        fs::metadata(self.dir.path().join("speech/ear.gguf.part")).map_or(0, |part| part.len())
    }

    /// Another start of FreeSky.
    async fn restart(&mut self) {
        let next = installer(&self.dir.path().join("speech"), &self.pack, PLENTY);
        let before = std::mem::replace(&mut self.installer, next);
        let mut state = before.state();
        drop(before);
        while state.changed().await.is_ok() {}
    }
}

#[tokio::test]
async fn it_is_downloaded_once_and_only_when_asked_for() {
    let mut bench = bench(&[Does::Serve]).await;
    let bytes = BYTES as u64;
    assert_eq!(*bench.installer.state().borrow(), OnDevice::Absent { bytes });
    sleep(PAUSE).await;
    assert_eq!((bench.asked().len(), bench.files().len()), (0, 0), "nobody has asked for it");
    for _ in 0..3 {
        bench.installer.install();
    }
    bench.ready().await;
    bench.installer.install();
    bench.restart().await;
    assert_eq!(*bench.installer.state().borrow(), OnDevice::Ready { bytes });
    bench.installer.install();
    sleep(PAUSE).await;
    assert_eq!(bench.asked(), [0]);
}

#[tokio::test]
async fn a_broken_connection_goes_on_where_it_was() {
    let bench = bench(&[Does::Break(100_000), Does::Break(50_000), Does::Status(503), Does::Serve]).await;
    bench.installer.install();
    let waiting = bench.until(|state| matches!(state, OnDevice::Downloading { waiting: true, .. })).await;
    assert_eq!(waiting, OnDevice::Downloading { done: 100_000, bytes: BYTES as u64, waiting: true });
    bench.ready().await;
    assert_eq!(bench.asked(), [0, 100_000, 150_000, 150_000]);
}

#[tokio::test]
async fn a_restart_goes_on_where_it_was() {
    let mut bench = bench(&[Does::Stall(120_000), Does::Serve]).await;
    bench.installer.install();
    while bench.part() < 120_000 {
        sleep(Duration::from_millis(5)).await;
    }
    bench.restart().await;
    assert_eq!(bench.part(), 120_000, "it is still there");
    assert_eq!(*bench.installer.state().borrow(), OnDevice::Absent { bytes: BYTES as u64 });
    bench.installer.install();
    bench.ready().await;
    assert_eq!(bench.asked(), [0, 120_000]);
}

#[tokio::test]
async fn a_server_that_cannot_go_on_begins_again() {
    let bench = bench(&[Does::Break(100_000), Does::IgnoreRange]).await;
    bench.installer.install();
    bench.ready().await;
    assert_eq!(bench.asked(), [0, 100_000]);
}

#[tokio::test]
async fn another_part_than_the_one_asked_for_is_not_taken() {
    for answer in [Does::WrongRange, Does::Status(416)] {
        let bench = bench(&[Does::Break(100_000), answer, Does::Serve]).await;
        bench.installer.install();
        bench.ready().await;
        assert_eq!(bench.asked(), [0, 100_000, 0]);
    }
}

#[tokio::test]
async fn what_arrives_damaged_is_fetched_once_more() {
    let bench = bench(&[Does::Damaged, Does::Serve]).await;
    bench.installer.install();
    bench.ready().await;
    assert_eq!(bench.asked(), [0, 0]);
}

#[tokio::test]
async fn what_is_damaged_twice_is_given_up_until_the_user_tries_again() {
    let bench = bench(&[Does::Damaged, Does::Damaged, Does::Serve]).await;
    bench.installer.install();
    assert_eq!(bench.failed().await, (SetupFault::Damaged, 0));
    assert_eq!((bench.asked().len(), bench.files().len()), (2, 0));
    bench.installer.install();
    bench.ready().await;
}

#[tokio::test]
async fn nobody_offers_it_any_more() {
    for status in [401, 404, 410] {
        let bench = bench(&[Does::Status(status)]).await;
        bench.installer.install();
        assert_eq!(bench.failed().await.0, SetupFault::Gone);
    }
}

#[tokio::test]
async fn a_network_that_wants_something_first_is_waited_for() {
    let bench = bench(&[Does::Page, Does::Status(403), Does::Status(429), Does::Page, Does::Serve]).await;
    let begun = Instant::now();
    bench.installer.install();
    bench.ready().await;
    // Longer each time: 1, 2, 4 and 8 pauses.
    assert!(begun.elapsed() >= PAUSE * 15, "{:?}", begun.elapsed());
}

#[tokio::test]
async fn without_room_nothing_is_fetched() {
    let bench = bench_with(&[Does::Serve], |_| Ok(SPARE)).await;
    bench.installer.install();
    assert_eq!(bench.failed().await, (SetupFault::NoRoom, BYTES as u64));
    assert!(bench.asked().is_empty() && bench.files().is_empty());
}

#[tokio::test]
async fn what_is_there_already_needs_no_room() {
    static ROOM: AtomicU64 = AtomicU64::new(u64::MAX);
    let bench = bench_with(&[Does::Break(100_000), Does::Serve], |_| Ok(ROOM.load(SeqCst))).await;
    bench.installer.install();
    bench.until(|state| matches!(state, OnDevice::Downloading { waiting: true, .. })).await;
    drop(bench.installer);
    ROOM.store(SPARE + 200_000, SeqCst);
    let room = |_: &Path| Ok(ROOM.load(SeqCst));
    let bench = Bench { installer: installer(&bench.dir.path().join("speech"), &bench.pack, room), ..bench };
    bench.installer.install();
    bench.ready().await;
}

#[tokio::test]
async fn a_folder_that_cannot_be_used_is_said() {
    let bench = bench(&[Does::Serve]).await;
    fs::write(bench.dir.path().join("speech"), "a file is in the way").unwrap();
    bench.installer.install();
    assert_eq!(bench.failed().await.0, SetupFault::Disk);
}

#[tokio::test]
async fn giving_it_up_leaves_nothing_behind() {
    for does in [Does::Stall(100_000), Does::Break(100_000), Does::Status(503)] {
        let bench = bench(&[does]).await;
        bench.installer.install();
        bench.until(|state| matches!(state, OnDevice::Downloading { .. })).await;
        sleep(PAUSE).await;
        let begun = Instant::now();
        bench.installer.cancel();
        bench.until(|state| matches!(state, OnDevice::Absent { .. })).await;
        assert!(begun.elapsed() < Duration::from_secs(1), "{does:?}: it does not wait for the server");
        assert!(bench.files().is_empty(), "{does:?}: {:?}", bench.files());
        let asked = bench.asked().len();
        sleep(PAUSE * 8).await;
        assert_eq!(bench.asked().len(), asked, "{does:?}: it does not go on");
    }
}

#[tokio::test]
async fn what_is_complete_stays_until_it_is_removed() {
    let bench = bench(&[Does::Serve]).await;
    bench.installer.install();
    bench.ready().await;
    bench.installer.cancel();
    assert!(bench.installer.is_whole().await);
    bench.ready().await;
    bench.installer.remove();
    bench.until(|state| matches!(state, OnDevice::Absent { .. })).await;
    assert!(bench.files().is_empty());
    bench.installer.install();
    bench.ready().await;
}

#[tokio::test]
async fn a_file_that_has_changed_goes_and_a_whole_one_stays() {
    let bench = bench(&[Does::Serve]).await;
    bench.installer.install();
    bench.ready().await;
    assert!(bench.installer.is_whole().await && bench.installer.state().borrow().is_ready());
    let mut changed = content();
    changed[1000] ^= 1;
    fs::write(bench.installer.file(), changed).unwrap();
    assert!(!bench.installer.is_whole().await);
    let state = *bench.installer.state().borrow();
    assert!(matches!(state, OnDevice::Failed { why: SetupFault::Damaged, .. }), "known with the answer: {state:?}");
    assert!(bench.files().is_empty());
}

#[tokio::test]
async fn looking_at_it_too_early_does_not_stop_the_download() {
    let bench = bench(&[Does::Break(100_000), Does::Serve]).await;
    bench.installer.install();
    bench.until(|state| matches!(state, OnDevice::Downloading { waiting: true, .. })).await;
    assert!(!bench.installer.is_whole().await);
    bench.ready().await;
}

#[tokio::test]
async fn a_file_that_nobody_may_change_is_still_a_whole_one() {
    let bench = bench(&[Does::Serve]).await;
    bench.installer.install();
    bench.ready().await;
    let mut may = fs::metadata(bench.installer.file()).unwrap().permissions();
    may.set_readonly(true);
    fs::set_permissions(bench.installer.file(), may).unwrap();
    assert!(bench.installer.is_whole().await);
    bench.ready().await;
}

#[tokio::test]
async fn half_a_file_is_not_taken_for_a_whole_one() {
    let mut bench = bench(&[Does::Serve]).await;
    fs::create_dir(bench.dir.path().join("speech")).unwrap();
    fs::write(bench.installer.file(), &content()[..1000]).unwrap();
    bench.restart().await;
    assert_eq!(*bench.installer.state().borrow(), OnDevice::Absent { bytes: BYTES as u64 });
    bench.installer.install();
    bench.ready().await;
}

#[tokio::test]
async fn a_part_that_is_complete_needs_no_request() {
    let bench = bench(&[Does::Status(503)]).await;
    fs::create_dir(bench.dir.path().join("speech")).unwrap();
    fs::write(bench.dir.path().join("speech/ear.gguf.part"), content()).unwrap();
    bench.installer.install();
    bench.ready().await;
    assert!(bench.asked().is_empty());
}
