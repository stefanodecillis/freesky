//! The whole way, from a server to a version that waits for its first start.

use std::{collections::HashMap, sync::Mutex, time::Instant};

use aws_lc_rs::digest::{SHA256, digest};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};

use super::*;
use crate::{
    feed::tests::{feed, sign, source},
    home::tests::{installed, version, versions},
    unpack::tests::{archive, file},
};

const PACE: Pace = Pace {
    first: Duration::from_millis(50),
    every: Duration::from_millis(400),
    spread: Duration::ZERO,
    retry: Duration::from_millis(100),
    pause: Duration::from_millis(20),
};
const SEED: u8 = 1;

#[derive(Default)]
struct Page {
    files: HashMap<String, Vec<u8>>,
    /// Every request: the path, where it begins, and who asks.
    asked: Vec<(String, usize, String)>,
    /// Breaks the connection after so many bytes, so often.
    breaks: (usize, usize),
    /// Does not say how long its answers are.
    unmeasured: bool,
    /// Has the signature only from the next request on.
    late: bool,
    /// Asks its guests to sign in, so often, whatever they want.
    greets: usize,
}

#[derive(Clone)]
struct Server {
    address: String,
    page: Arc<Mutex<Page>>,
}

async fn server() -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let page = Arc::new(Mutex::new(Page::default()));
    let shared = page.clone();
    tokio::spawn(async move {
        loop {
            let (mut connection, _) = listener.accept().await.unwrap();
            let page = shared.clone();
            tokio::spawn(async move {
                let mut request = vec![];
                while !request.ends_with(b"\r\n\r\n") {
                    let Ok(byte) = connection.read_u8().await else { return };
                    request.push(byte);
                }
                let request = String::from_utf8(request).unwrap();
                let path = request.split(' ').nth(1).unwrap().to_string();
                let header = |name: &str| {
                    let line = request.lines().find(|line| line.to_lowercase().starts_with(name));
                    line.map(|line| line[name.len()..].trim().to_string())
                };
                let from: usize =
                    header("range: bytes=").map_or(0, |range| range.trim_end_matches('-').parse().unwrap());
                let others = request.lines().skip(1).filter_map(|line| line.split_once(':')).map(|(name, _)| name);
                let mut others: Vec<_> = others.map(str::to_lowercase).collect();
                others.retain(|name| !["host", "accept", "range", "user-agent"].contains(&name.as_str()));
                assert_eq!(others, [""; 0], "nothing else is said about this computer");
                let (head, body) = {
                    let mut page = page.lock().unwrap();
                    page.asked.push((path.clone(), from, header("user-agent:").unwrap()));
                    let is_late = path.ends_with(".sig") && std::mem::take(&mut page.late);
                    match page.files.get(&path).cloned().filter(|_| !is_late) {
                        Some(_) if page.greets > 0 && path.ends_with(".gz") => {
                            page.greets -= 1;
                            ("200 OK\r\ncontent-type: text/html".to_string(), b"<html>Which room?</html>".to_vec())
                        }
                        None => ("404 No\r\ncontent-length: 0".to_string(), vec![]),
                        Some(content) => {
                            let (all, mut body) = (content.len(), content[from..].to_vec());
                            let length = body.len();
                            if path.ends_with(".gz") && page.breaks.1 > 0 {
                                page.breaks.1 -= 1;
                                body.truncate(page.breaks.0);
                            }
                            let range = format!("content-range: bytes {from}-{}/{all}", all - 1);
                            let first = if from > 0 { format!("206 Part\r\n{range}") } else { "200 OK".into() };
                            let length =
                                if page.unmeasured { String::new() } else { format!("\r\ncontent-length: {length}") };
                            (format!("{first}{length}"), body)
                        }
                    }
                };
                let _ = connection.write_all(format!("HTTP/1.1 {head}\r\nconnection: close\r\n\r\n").as_bytes()).await;
                let _ = connection.write_all(&body).await;
            });
        }
    });
    Server { address, page }
}

fn program(at: &str, does: &str) -> Vec<u8> {
    let text = format!("#!/bin/sh\n[ \"$1\" != --version ] || {{ {does}; echo \"FreeSky {at}\"; exit; }}\n");
    // Long enough to be cut into pieces, and nothing that could be packed well.
    let noise: String = (0..6000u64).map(|n| format!("# {:x}\n", n.wrapping_mul(0x9e37_79b9_7f4a_7c15))).collect();
    archive(&[
        file("freesky/bin/freesky", 0o755, text.as_bytes()),
        file("freesky/share/noise", 0o644, noise.as_bytes()),
    ])
}

impl Server {
    fn publish(&self, channel: &str, at: &str, content: Vec<u8>) {
        let hash: String = digest(&SHA256, &content).as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
        self.publish_as(channel, at, content.clone(), &hash, content.len() as u64);
    }

    fn publish_as(&self, channel: &str, at: &str, content: Vec<u8>, hash: &str, size: u64) {
        let archive = format!("/{at}.tar.gz");
        let feed = feed(at, &format!("{}{archive}", self.address), hash, size);
        let mut page = self.page.lock().unwrap();
        page.files.insert(format!("/{channel}/latest-linux.json.sig"), sign(&feed, SEED));
        page.files.insert(format!("/{channel}/latest-linux.json"), feed);
        page.files.insert(archive, content);
    }

    fn asked_for(&self, ending: &str) -> Vec<usize> {
        let page = self.page.lock().unwrap();
        page.asked.iter().filter(|(path, ..)| path.ends_with(ending)).map(|(_, from, _)| *from).collect()
    }
}

struct Bench {
    dir: tempfile::TempDir,
    server: Server,
    home: Home,
    updater: Updater,
}

fn updater(home: &Home, server: &Server, running: &str) -> Updater {
    let (home, source) = (Some(home.clone()), source(&server.address, SEED));
    Updater::start(Options { home, running: version(running), source, pace: PACE }).unwrap()
}

/// Version 0.1.0 is installed and runs.
async fn bench() -> Bench {
    let (dir, server) = (tempfile::tempdir().unwrap(), server().await);
    let home = installed(dir.path(), "0.1.0");
    let updater = updater(&home, &server, "0.1.0");
    Bench { dir, server, home, updater }
}

const AUTOMATIC: Updates = Updates { automatic: true, channel: UpdateChannel::Stable };
const ONLY_WHEN_ASKED: Updates = Updates { automatic: false, channel: UpdateChannel::Stable };

impl Bench {
    async fn until(&self, what: impl Fn(&Status) -> bool) -> Status {
        let mut status = self.updater.status();
        let found = timeout(Duration::from_secs(10), status.wait_for(|status| what(status))).await;
        found.unwrap_or_else(|_| panic!("still {:?}", *self.updater.status().borrow())).unwrap().clone()
    }

    async fn ready(&self, at: &str) {
        let ready = self.until(|status| matches!(status, Status::Ready { version, .. } if version == at)).await;
        assert_eq!(ready, Status::Ready { version: at.into(), notes: notes_of(&version(at)) });
        assert_eq!((self.home.next(), self.home.current()), (Some(version(at)), Some(version("0.1.0"))));
        assert_eq!(fs::read_dir(self.home.root().join("download")).unwrap().count(), 0, "nothing is left");
    }

    async fn failed(&self) -> Fault {
        match self.until(|status| matches!(status, Status::Failed { .. })).await {
            Status::Failed { why } => why,
            _ => unreachable!(),
        }
    }

    async fn look(&self) -> Status {
        self.updater.look();
        self.until(Status::is_final).await
    }

    fn nothing_has_changed(&self) {
        assert_eq!((self.home.next(), self.home.current()), (None, Some(version("0.1.0"))));
        assert_eq!(versions(&self.home), ["0.1.0"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_version_is_found_fetched_and_laid_ready() {
    let bench = bench().await;
    bench.server.publish("stable", "0.1.1", program("0.1.1", ":"));
    sleep(PACE.first * 3).await;
    assert_eq!(bench.server.asked_for("").len(), 0, "the settings are not known yet");
    bench.updater.follow(AUTOMATIC);
    bench.ready("0.1.1").await;
    assert_eq!(versions(&bench.home), ["0.1.0", "0.1.1"]);
    // It goes on looking, does not fetch the same again, and takes what is newer still.
    sleep(PACE.every * 2).await;
    assert_eq!(bench.server.asked_for("0.1.1.tar.gz"), [0]);
    bench.server.publish("stable", "0.1.2", program("0.1.2", ":"));
    bench.ready("0.1.2").await;
    assert_eq!(versions(&bench.home), ["0.1.0", "0.1.2"], "never more than two");
    let page = bench.server.page.lock().unwrap();
    assert!(page.asked.iter().all(|(_, _, who)| who == "freesky/0.1.0"), "{:?}", page.asked);
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_looks_unless_the_user_wants_it() {
    let bench = bench().await;
    bench.server.publish("stable", "0.1.1", program("0.1.1", ":"));
    bench.updater.follow(ONLY_WHEN_ASKED);
    sleep(PACE.every).await;
    assert_eq!(bench.server.asked_for("").len(), 0);
    assert_eq!(*bench.updater.status().borrow(), Status::UpToDate { checked: None });
    assert!(matches!(bench.look().await, Status::Ready { .. }));
    let count = bench.server.asked_for("").len();
    sleep(PACE.every * 2).await;
    assert_eq!(bench.server.asked_for("").len(), count, "asked once, looked once");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_build_of_ones_own_is_left_alone() {
    let server = server().await;
    let options = Options { home: None, running: version("0.1.0"), source: source(&server.address, SEED), pace: PACE };
    let updater = Updater::start(options).unwrap();
    updater.follow(AUTOMATIC);
    updater.look();
    sleep(PACE.every).await;
    assert_eq!(*updater.status().borrow(), Status::NotOurs);
    assert_eq!(server.asked_for("").len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_goes_on_where_it_has_stopped() {
    let mut bench = bench().await;
    let content = program("0.1.1", ":");
    let all = content.len();
    bench.server.publish("stable", "0.1.1", content);
    bench.server.page.lock().unwrap().breaks = (all / 4, 2);
    bench.updater.follow(AUTOMATIC);
    bench.ready("0.1.1").await;
    assert_eq!(bench.server.asked_for(".gz"), [0, all / 4, all / 4 * 2]);

    // Also in the next life of FreeSky.
    bench.server.publish("stable", "0.1.2", program("0.1.2", ":"));
    bench.server.page.lock().unwrap().breaks = (1000, usize::MAX);
    bench.until(|status| matches!(status, Status::Downloading { done: 1000.., .. })).await;
    let before = std::mem::replace(&mut bench.updater, updater(&bench.home, &bench.server, "0.1.0"));
    drop(before);
    sleep(PACE.pause * 4).await;
    let count = bench.server.asked_for("0.1.2.tar.gz").len();
    bench.server.page.lock().unwrap().breaks = (0, 0);
    bench.updater.follow(AUTOMATIC);
    bench.ready("0.1.2").await;
    assert!(bench.server.asked_for("0.1.2.tar.gz")[count..].iter().all(|from| *from >= 1000));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_may_have_its_ways() {
    let bench = bench().await;
    bench.server.publish("stable", "0.1.1", program("0.1.1", ":"));
    (bench.server.page.lock().unwrap().unmeasured, bench.server.page.lock().unwrap().late) = (true, true);
    bench.updater.follow(AUTOMATIC);
    bench.ready("0.1.1").await;

    // What has arrived is not thrown away for a page that is something else.
    let content = program("0.1.2", ":");
    let part = content.len() / 2;
    bench.server.page.lock().unwrap().unmeasured = false;
    bench.server.page.lock().unwrap().breaks = (part, 1);
    bench.server.publish("stable", "0.1.2", content);
    bench.until(|status| matches!(status, Status::Downloading { waiting: true, .. })).await;
    bench.server.page.lock().unwrap().greets = 2;
    bench.ready("0.1.2").await;
    assert!(bench.server.asked_for("0.1.2.tar.gz")[1..].iter().all(|from| *from == part));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_waits_goes_on_waiting_if_the_next_one_is_no_good() {
    let bench = bench().await;
    // Not ours, and nobody else's business.
    fs::write(bench.home.root().join("versions/notes"), "of the user's own").unwrap();
    bench.server.publish("stable", "0.1.1", program("0.1.1", ":"));
    bench.updater.follow(AUTOMATIC);
    bench.ready("0.1.1").await;
    for (at, content) in [
        ("0.1.2", archive(&[file("freesky/bin/freesky", 0o644, b"cannot be started")])),
        ("0.1.3", program("0.1.3", "exit 127")),
    ] {
        bench.server.publish("stable", at, content);
        while bench.server.asked_for(&format!("{at}.tar.gz")).is_empty() {
            sleep(PACE.pause).await;
        }
        sleep(PACE.every).await;
        bench.ready("0.1.1").await;
        assert_eq!(versions(&bench.home), ["0.1.0", "0.1.1", "notes"]);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_not_right_is_never_unpacked() {
    let bench = bench().await;
    bench.updater.follow(ONLY_WHEN_ASKED);
    assert_eq!(bench.look().await, Status::Failed { why: Fault::NothingThere });

    let good = program("0.1.1", ":");
    let size = good.len() as u64;
    bench.server.publish_as("stable", "0.1.1", good.clone(), &"0".repeat(64), size);
    assert_eq!(bench.look().await, Status::Failed { why: Fault::Damaged });
    bench.nothing_has_changed();

    bench.server.publish("stable", "0.1.1", good.clone());
    let signature = "/stable/latest-linux.json.sig".to_string();
    let other = sign(&bench.server.page.lock().unwrap().files["/stable/latest-linux.json"], 2);
    let right = bench.server.page.lock().unwrap().files.insert(signature.clone(), other).unwrap();
    assert_eq!(bench.look().await, Status::Failed { why: Fault::Signature });
    bench.nothing_has_changed();

    bench.server.publish("stable", "0.1.1", archive(&[file("freesky/../../evil", 0o755, b"evil")]));
    assert_eq!(bench.look().await, Status::Failed { why: Fault::NotPlaced });
    bench.nothing_has_changed();

    // An old feed with a good signature is no way back.
    bench.server.publish("stable", "0.0.9", program("0.0.9", ":"));
    assert!(matches!(bench.look().await, Status::UpToDate { checked: Some(_) }));
    bench.nothing_has_changed();
    bench.server.publish("stable", "0.1.1", good);
    assert_eq!(bench.server.page.lock().unwrap().files[&signature], right, "the same feed as before");
    assert!(matches!(bench.look().await, Status::Ready { .. }));
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_does_not_start_here_is_not_fetched_again_and_again() {
    let bench = bench().await;
    bench.server.publish("stable", "0.1.1", program("0.1.1", "echo no library >&2; exit 127"));
    bench.updater.follow(AUTOMATIC);
    let refused = Fault::DoesNotStart { version: "0.1.1".into() };
    assert_eq!(bench.failed().await, refused);
    sleep(PACE.every * 3).await;
    assert_eq!(bench.server.asked_for(".gz").len(), 1);
    bench.nothing_has_changed();
    // Still known after a restart, and tried again if the user wants that.
    let again = updater(&bench.home, &bench.server, "0.1.0");
    assert_eq!(*again.status().borrow(), Status::Failed { why: refused });
    bench.server.publish("stable", "0.1.1", program("0.1.1", ":"));
    assert!(matches!(bench.look().await, Status::Ready { .. }));
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_connection_only_whoever_has_asked_hears_of_it() {
    let bench = bench().await;
    let nowhere = Server { address: "http://127.0.0.1:9".into(), page: Arc::default() };
    let updater = updater(&bench.home, &nowhere, "0.1.0");
    updater.follow(AUTOMATIC);
    let (mut status, begun) = (updater.status(), Instant::now());
    while begun.elapsed() < PACE.every {
        let _ = timeout(PACE.pause, status.changed()).await;
        assert!(!matches!(*status.borrow_and_update(), Status::Failed { .. }));
    }
    updater.look();
    let failed = |status: &Status| matches!(status, Status::Failed { why: Fault::Unreachable });
    timeout(Duration::from_secs(5), status.wait_for(failed)).await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_nights_come_and_go_with_the_setting() {
    let bench = bench().await;
    let nightly = "0.1.1-nightly.20261231.12";
    bench.server.publish("stable", "0.1.0", program("0.1.0", ":"));
    bench.server.publish("nightly", nightly, program(nightly, ":"));
    bench.updater.follow(AUTOMATIC);
    bench.until(|status| matches!(status, Status::UpToDate { checked: Some(_) })).await;
    bench.updater.follow(Updates { channel: UpdateChannel::Nightly, ..AUTOMATIC });
    bench.ready(nightly).await;
    bench.updater.follow(AUTOMATIC);
    bench.until(|status| matches!(status, Status::UpToDate { .. })).await;
    assert_eq!(bench.home.next(), None, "the next start is no longer the nightly one");
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_changes_their_mind_while_it_is_put_in_place_does_not_get_it() {
    let bench = bench().await;
    let (at, begun) = ("0.1.1-nightly.20261231.1", bench.dir.path().join("begun"));
    bench.server.publish("nightly", at, program(at, &format!("touch '{}'; sleep 1", begun.display())));
    bench.updater.follow(Updates { automatic: true, channel: UpdateChannel::Nightly });
    let has_begun = async {
        while !begun.exists() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(Duration::from_secs(10), has_begun).await.unwrap();
    bench.updater.follow(AUTOMATIC);
    sleep(Duration::from_millis(200)).await;
    assert!(bench.home.lock(false).unwrap().is_none(), "it is still at it, and nobody may come between");
    let home = bench.home.clone();
    drop(spawn_blocking(move || home.lock(true)).await.unwrap().unwrap());
    bench.nothing_has_changed();
    // The next one had to wait for that, and is not disturbed by it.
    bench.server.publish("stable", "0.1.1", program("0.1.1", ":"));
    bench.ready("0.1.1").await;
    assert_eq!(versions(&bench.home), ["0.1.0", "0.1.1"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_install_script_has_brought_only_needs_a_restart() {
    let bench = bench().await;
    crate::home::tests::add(bench.dir.path(), "0.1.1", "exit 0");
    bench.home.settle(&version("0.1.1")).unwrap();
    bench.server.publish("stable", "0.1.1", program("0.1.1", ":"));
    bench.updater.follow(AUTOMATIC);
    bench.until(|status| matches!(status, Status::Ready { version, .. } if version == "0.1.1")).await;
    sleep(PACE.every).await;
    assert_eq!(bench.server.asked_for(".gz").len(), 0);
    assert_eq!(versions(&bench.home), ["0.1.0", "0.1.1"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_was_left_comes_only_when_asked_for() {
    let bench = bench().await;
    fs::write(bench.home.root().join("left"), "0.1.1\n").unwrap();
    bench.server.publish("stable", "0.1.1", program("0.1.1", ":"));
    bench.updater.follow(AUTOMATIC);
    bench.until(|status| matches!(status, Status::UpToDate { checked: Some(_) })).await;
    sleep(PACE.every * 2).await;
    assert_eq!(bench.server.asked_for(".gz").len(), 0);
    assert!(matches!(bench.look().await, Status::Ready { .. }));
    drop(bench);
    let bench = self::bench().await;
    fs::write(bench.home.root().join("left"), "0.1.1\n").unwrap();
    bench.server.publish("stable", "0.1.2", program("0.1.2", ":"));
    bench.updater.follow(AUTOMATIC);
    bench.ready("0.1.2").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_is_just_being_renewed_alarms_nobody() {
    let bench = bench().await;
    bench.server.publish("stable", "0.1.1", program("0.1.1", ":"));
    let path = "/stable/latest-linux.json.sig".to_string();
    let right = bench.server.page.lock().unwrap().files.insert(path.clone(), sign(b"the one before", SEED)).unwrap();
    bench.updater.follow(AUTOMATIC);
    let begun = Instant::now();
    while begun.elapsed() < PACE.every {
        assert!(!matches!(*bench.updater.status().borrow(), Status::Failed { .. }));
        sleep(PACE.pause / 2).await;
    }
    bench.server.page.lock().unwrap().files.insert(path, right);
    bench.ready("0.1.1").await;
}

#[test]
fn a_full_disk_is_told_apart() {
    assert_eq!(disk(&ErrorKind::StorageFull.into(), 7), Fault::NoRoom { needed: 7 });
    assert_eq!(disk(&ErrorKind::PermissionDenied.into(), 7), Fault::NotPlaced);
}
