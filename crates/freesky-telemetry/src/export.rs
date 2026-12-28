//! What the user keeps for themselves: OpenTelemetry's JSON, sent to a receiver of theirs and written to a
//! file on their computer, one request per line.

use std::{
    collections::{BTreeMap, VecDeque},
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    pin::Pin,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use freesky_api::telemetry::{ActionEnd, ActionKind, Fault, Part, Signal, TaskEnd, Trigger};
use serde_json::{Value as Json, json};
use tokio::{
    sync::{mpsc, oneshot},
    task::spawn_blocking,
    time::{Instant, sleep_until, timeout},
};
use uuid::Uuid;

use crate::{
    monitor::{About, Alarm, Monitor},
    tally::{Moment, Span, Task},
    value::{Attributes, Value, any},
};

const FILE: &str = "measurements.jsonl";
const OLDER_FILE: &str = "measurements.old.jsonl";
/// Of each of the two.
const LONGEST_FILE: u64 = 10 << 20;
const SEND_LIMIT: Duration = Duration::from_secs(10);
const TEST_LIMIT: Duration = Duration::from_secs(5);
const CLOSE_LIMIT: Duration = Duration::from_millis(800);
const RETRY: Duration = Duration::from_secs(60);
const MOST_WAITING: usize = 100;

/// Counted since the start.
#[derive(Default)]
pub(crate) struct Counted {
    pub tasks: BTreeMap<(Trigger, TaskEnd), u64>,
    pub actions: BTreeMap<(ActionKind, ActionEnd), u64>,
    pub faults: BTreeMap<(Part, Fault), u64>,
    /// Fresh input, input from the cache, output.
    pub tokens: [u64; 3],
    pub steps: u64,
    /// With words in it, and without.
    pub heard: [u64; 2],
}

impl Counted {
    pub fn add(&mut self, task: &Task) {
        *self.tasks.entry((task.by, task.end)).or_default() += 1;
        for (what, count) in &task.actions {
            *self.actions.entry(*what).or_default() += u64::from(*count);
        }
        let usage = task.usage;
        let fresh = usage.input_tokens.saturating_sub(usage.cached_input_tokens);
        for (sum, new) in self.tokens.iter_mut().zip([fresh, usage.cached_input_tokens, usage.output_tokens]) {
            *sum += new;
        }
        self.steps += u64::from(task.steps);
    }
}

/// Writes requests the way OpenTelemetry wants them.
pub(crate) struct Writer {
    resource: Json,
    started: SystemTime,
}

fn nanos(time: SystemTime) -> String {
    time.duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos().to_string()
}

const SCOPE: &str = "freesky";
const INFO: (u8, &str) = (9, "INFO");
const WARNING: (u8, &str) = (13, "WARN");

impl Writer {
    /// `given`: what the user has named their computer by, in the environment.
    pub fn new(about: &Attributes, version: Option<&str>, given: &[(String, String)]) -> Self {
        let text = |key: &str, value: &str| json!({"key": key, "value": {"stringValue": value}});
        let mut attributes = vec![text("service.name", "freesky")];
        attributes.extend(version.map(|version| text("service.version", version)));
        attributes.extend(any(about).as_array().cloned().unwrap_or_default());
        attributes.extend(given.iter().map(|(key, value)| text(key, value)));
        Self { resource: json!({"attributes": attributes}), started: SystemTime::now() }
    }

    fn request(&self, group: &str, scope: &str, items: &str, all: Vec<Json>) -> Json {
        json!({group: [{"resource": self.resource, scope: [{"scope": {"name": SCOPE}, items: all}]}]})
    }

    /// A task with everything in it.
    pub fn task(&self, task: &Task) -> Json {
        let mut attributes: Attributes = vec![
            ("freesky.trigger", Value::Word(task.by.name())),
            ("freesky.result", Value::Word(task.end.name())),
            ("freesky.service", Value::Word(task.model.service.name())),
            ("freesky.model", Value::Word(task.model.family.name())),
            ("freesky.steps", Value::Count(task.steps.into())),
            ("freesky.retries", Value::Count(task.retries.into())),
            ("freesky.corrections", Value::Count(task.steered.into())),
            ("freesky.approvals", Value::Count(task.approvals.into())),
            ("freesky.tried_again", Value::Flag(task.tried_again)),
            ("freesky.inside_app", Value::Flag(task.inside)),
            ("freesky.tokens.input", Value::Count(task.usage.input_tokens)),
            ("freesky.tokens.cached_input", Value::Count(task.usage.cached_input_tokens)),
            ("freesky.tokens.output", Value::Count(task.usage.output_tokens)),
        ];
        let version = task.model.version.map(|(major, minor)| Value::Version(major, minor));
        attributes.extend(version.map(|version| ("freesky.model_version", version)));
        let whole = Span {
            name: "task",
            begun: task.begun.wall,
            ended: task.begun.wall + task.took,
            failed: task.end == TaskEnd::Failed,
            attributes,
            within: task.spans.clone(),
        };
        let mut all = vec![];
        spans(&whole, &Uuid::new_v4().simple().to_string(), "", &mut all);
        self.request("resourceSpans", "scopeSpans", "spans", all)
    }

    fn log(&self, at: SystemTime, (number, level): (u8, &str), what: &str, attributes: &Attributes) -> Json {
        let record = json!({
            "timeUnixNano": nanos(at), "observedTimeUnixNano": nanos(at),
            "severityNumber": number, "severityText": level,
            "body": {"stringValue": what}, "attributes": any(attributes),
        });
        self.request("resourceLogs", "scopeLogs", "logRecords", vec![record])
    }

    pub fn note(&self, now: Moment, what: &'static str, attributes: Attributes) -> Json {
        self.log(now.wall, INFO, what, &attributes)
    }

    pub fn fault(&self, now: Moment, part: Part, fault: Fault) -> Json {
        let attributes = vec![("freesky.part", Value::Word(part.name())), ("error.type", Value::Word(fault.name()))];
        self.log(now.wall, WARNING, "fault", &attributes)
    }

    pub fn alarm(&self, now: Moment, alarm: &Alarm) -> Json {
        let mut attributes: Attributes = vec![];
        if let About::Holds(held) = alarm.about {
            attributes.push(("freesky.held", Value::Word(held.name())));
        }
        attributes.extend(alarm.own.map(|own| ("freesky.cpu.share", Value::Number(own))));
        let shares = alarm.related.iter().map(|(who, share)| (who.name(), (share * 100.0).round() as u64)).collect();
        attributes.push(("freesky.related.cpu.percent", Value::Counts(shares)));
        if let Some((kind, ago)) = alarm.last_input {
            attributes.push(("freesky.last_action", Value::Word(kind.name())));
            attributes.push(("freesky.last_action_seconds_ago", Value::Count(ago.as_secs())));
        }
        self.log(now.wall, WARNING, alarm.about.name(), &attributes)
    }

    pub fn metrics(&self, now: Moment, monitor: &Monitor, counted: &Counted) -> Json {
        let (started, at) = (nanos(self.started), nanos(now.wall));
        let whole = |attributes: Attributes, value: u64| json!({"startTimeUnixNano": started, "timeUnixNano": at, "asInt": value.to_string(), "attributes": any(&attributes)});
        let part = |attributes: Attributes, value: f64| json!({"startTimeUnixNano": started, "timeUnixNano": at, "asDouble": value, "attributes": any(&attributes)});
        // 2: cumulative.
        let sum = |name: &str, unit: &str, points: Vec<Json>| json!({"name": name, "unit": unit, "sum": {"aggregationTemporality": 2, "isMonotonic": true, "dataPoints": points}});
        let gauge = |name: &str, unit: &str, points: Vec<Json>| json!({"name": name, "unit": unit, "gauge": {"dataPoints": points}});

        let by_phase = |value: &dyn Fn(&crate::monitor::Spent) -> f64| {
            let point = |(phase, spent): (&crate::monitor::Phase, _)| {
                part(vec![("freesky.state", Value::Word(phase.name()))], value(spent))
            };
            monitor.spent().iter().map(point).collect::<Vec<_>>()
        };
        let mut related = vec![];
        let mut related_time = vec![];
        for (phase, spent) in monitor.spent() {
            let state = ("freesky.state", Value::Word(phase.name()));
            related_time.push(part(vec![state.clone()], spent.related_watched.as_secs_f64()));
            for (who, cpu) in &spent.related {
                related
                    .push(part(vec![("freesky.process", Value::Word(who.name())), state.clone()], cpu.as_secs_f64()));
            }
        }
        let words = |pair: (&'static str, &'static str), names: (&'static str, &'static str), count: &u64| {
            whole(vec![(names.0, Value::Word(pair.0)), (names.1, Value::Word(pair.1))], *count)
        };
        let tasks = counted.tasks.iter();
        let tasks =
            tasks.map(|((by, end), n)| words((by.name(), end.name()), ("freesky.trigger", "freesky.result"), n));
        let actions = counted.actions.iter();
        let actions =
            actions.map(|((kind, end), n)| words((kind.name(), end.name()), ("freesky.action", "freesky.outcome"), n));
        let faults = counted.faults.iter();
        let faults =
            faults.map(|((part, fault), n)| words((part.name(), fault.name()), ("freesky.part", "error.type"), n));
        let one = |name: &'static str, values: &'static [&'static str], counts: &[u64]| {
            let point = |(value, count): (&&'static str, &u64)| whole(vec![(name, Value::Word(value))], *count);
            values.iter().zip(counts).map(point).collect::<Vec<_>>()
        };
        let memory = |(who, bytes): (&crate::system::Related, &u64)| {
            whole(vec![("freesky.process", Value::Word(who.name()))], *bytes)
        };
        let all = vec![
            sum("process.cpu.time", "s", by_phase(&|spent| spent.cpu.as_secs_f64())),
            sum("freesky.state.time", "s", by_phase(&|spent| spent.watched.as_secs_f64())),
            sum("freesky.wakeups", "{wakeup}", by_phase(&|spent| spent.wakeups as f64)),
            sum("freesky.energy", "J", by_phase(&|spent| spent.energy)),
            sum("freesky.screen.time", "s", by_phase(&|spent| spent.screen.as_secs_f64())),
            sum("freesky.microphone.time", "s", by_phase(&|spent| spent.microphone.as_secs_f64())),
            gauge("process.memory.usage", "By", vec![whole(vec![], monitor.memory)]),
            sum("freesky.related.cpu.time", "s", related),
            sum("freesky.related.state.time", "s", related_time),
            gauge("freesky.related.memory.usage", "By", monitor.related_memory.iter().map(memory).collect()),
            sum("freesky.tasks", "{task}", tasks.collect()),
            sum("freesky.steps", "{step}", vec![whole(vec![], counted.steps)]),
            sum("freesky.actions", "{action}", actions.collect()),
            sum("freesky.faults", "{fault}", faults.collect()),
            sum(
                "freesky.tokens",
                "{token}",
                one("freesky.token", &["input", "cached_input", "output"], &counted.tokens),
            ),
            sum("freesky.heard", "{sound}", one("freesky.words", &["some", "none"], &counted.heard)),
        ];
        let is_empty = |metric: &Json| {
            ["sum", "gauge"].iter().any(|kind| metric[kind]["dataPoints"].as_array().is_some_and(Vec::is_empty))
        };
        let all = all.into_iter().filter(|metric| !is_empty(metric)).collect();
        self.request("resourceMetrics", "scopeMetrics", "metrics", all)
    }
}

fn spans(span: &Span, trace: &str, parent: &str, all: &mut Vec<Json>) {
    let id = Uuid::new_v4().simple().to_string()[..16].to_string();
    let mut written = json!({
        "traceId": trace, "spanId": id, "name": span.name, "kind": 1,
        "startTimeUnixNano": nanos(span.begun), "endTimeUnixNano": nanos(span.ended),
        "attributes": any(&span.attributes), "status": {"code": if span.failed { 2 } else { 0 }},
    });
    if !parent.is_empty() {
        written["parentSpanId"] = json!(parent);
    }
    all.push(written);
    span.within.iter().for_each(|part| spans(part, trace, &id, all));
}

/// Where a signal goes. Whoever gives only a server, as in `http://localhost:4318`, means the usual place on it.
/// `None` if that is no address.
pub(crate) fn address(signal: Signal, written: &str) -> Option<String> {
    let address = reqwest::Url::parse(written.trim()).ok()?;
    if !matches!(address.scheme(), "http" | "https") || !address.has_host() {
        return None;
    }
    let is_bare = address.path() == "/" && address.query().is_none();
    let base = address.as_str().trim_end_matches('/');
    Some(if is_bare { format!("{base}/v1/{}", signal.name()) } else { address.to_string() })
}

fn request(client: &reqwest::Client, address: &str, headers: &[(String, String)]) -> reqwest::RequestBuilder {
    headers.iter().fold(client.post(address), |request, (name, value)| request.header(name, value))
}

/// Sends nothing but an empty list. The error is for the user.
pub(crate) async fn test(
    client: &reqwest::Client,
    signal: Signal,
    endpoint: &str,
    headers: &[(String, String)],
) -> Result<(), String> {
    let example = format!("This is not an address. It looks like http://localhost:4318/v1/{}.", signal.name());
    let address = address(signal, endpoint).ok_or(example)?;
    let empty = match signal {
        Signal::Traces => json!({"resourceSpans": []}),
        Signal::Metrics => json!({"resourceMetrics": []}),
        Signal::Logs => json!({"resourceLogs": []}),
    };
    let sent = timeout(TEST_LIMIT, request(client, &address, headers).json(&empty).send()).await;
    let answer = sent.map_err(|_| "Nobody answers at this address.")?;
    let status = answer.map_err(|_| "Nothing can be reached at this address.")?.status();
    match status.as_u16() {
        200..=299 => Ok(()),
        401 | 403 => Err("The receiver wants to know who sends. Set OTEL_EXPORTER_OTLP_HEADERS.".into()),
        code @ (404 | 405) => Err(format!("There is a server, but it takes no {} here (HTTP {code}).", signal.name())),
        code => Err(format!("The receiver refuses it (HTTP {code}).")),
    }
}

pub(crate) enum Msg {
    Where { keep: bool, receivers: BTreeMap<Signal, String> },
    Request(Signal, Json),
    Close(oneshot::Sender<()>),
}

/// Writes requests to the file and hands them to the lane of their signal.
pub(crate) struct Exporter {
    dir: PathBuf,
    keep: bool,
    lanes: BTreeMap<Signal, mpsc::UnboundedSender<ForLane>>,
}

impl Exporter {
    pub fn new(client: &reqwest::Client, headers: &[(String, String)], dir: PathBuf) -> Self {
        let lane = |signal: &Signal| {
            let (lane, inbox) = mpsc::unbounded_channel();
            tokio::spawn(Lane::new(*signal, client.clone(), headers.to_vec()).run(inbox));
            (*signal, lane)
        };
        Self { dir, keep: false, lanes: Signal::ALL.iter().map(lane).collect() }
    }

    pub async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<Msg>) {
        while let Some(msg) = inbox.recv().await {
            match msg {
                Msg::Where { keep, mut receivers } => {
                    self.keep = keep;
                    if !keep {
                        for name in [FILE, OLDER_FILE] {
                            let _ = fs::remove_file(self.dir.join(name));
                        }
                    }
                    for (signal, lane) in &self.lanes {
                        let _ = lane.send(ForLane::To(receivers.remove(signal)));
                    }
                }
                Msg::Request(signal, request) => {
                    if self.keep {
                        let (dir, line) = (self.dir.clone(), request.to_string());
                        // Nothing depends on it, and the user can do nothing about a full disk here.
                        let _ = spawn_blocking(move || append(&dir, &line)).await;
                    }
                    let _ = self.lanes[&signal].send(ForLane::Request(request));
                }
                Msg::Close(done) => {
                    let closing = self.lanes.values().map(|lane| {
                        let (done, closed) = oneshot::channel();
                        let _ = lane.send(ForLane::Close(done));
                        closed
                    });
                    for closed in closing.collect::<Vec<_>>() {
                        let _ = closed.await;
                    }
                    let _ = done.send(());
                }
            }
        }
    }
}

enum ForLane {
    To(Option<String>),
    Request(Json),
    Close(oneshot::Sender<()>),
}

/// On its way to the receiver. `true` once it need not be sent again.
type Flight = Pin<Box<dyn Future<Output = bool> + Send>>;

/// One signal on its way to its receiver. Each has its own lane, so that a receiver that is away holds nobody else
/// up. It goes on listening while a request is on its way: the user may name another receiver meanwhile.
struct Lane {
    signal: Signal,
    client: reqwest::Client,
    headers: Vec<(String, String)>,
    to: Option<String>,
    waiting: VecDeque<Json>,
    flying: Option<(Json, Flight)>,
    /// The receiver did not answer, so it is left alone for a while.
    again: Option<Instant>,
}

impl Lane {
    fn new(signal: Signal, client: reqwest::Client, headers: Vec<(String, String)>) -> Self {
        Self { signal, client, headers, to: None, waiting: VecDeque::new(), flying: None, again: None }
    }

    async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<ForLane>) {
        loop {
            tokio::select! {
                biased;
                msg = inbox.recv() => match msg {
                    Some(ForLane::To(to)) if to == self.to => {}
                    // What was meant for one receiver does not go to another.
                    Some(ForLane::To(to)) => {
                        self.waiting.clear();
                        (self.to, self.flying, self.again) = (to, None, None);
                    }
                    Some(ForLane::Request(request)) => self.take(request),
                    Some(ForLane::Close(done)) => {
                        let _ = timeout(CLOSE_LIMIT, self.send_all()).await;
                        let _ = done.send(());
                    }
                    None => return,
                },
                () = self.send_next() => {}
            }
        }
    }

    fn take(&mut self, request: Json) {
        if self.to.is_none() {
            return;
        }
        // Metrics count from the start, so the newest says it all.
        let most = if self.signal == Signal::Metrics { 1 } else { MOST_WAITING };
        while self.waiting.len() >= most {
            self.waiting.pop_front();
        }
        self.waiting.push_back(request);
    }

    /// Waits for ever if there is nothing to send. May be broken off at any time and begun again.
    async fn send_next(&mut self) {
        if let Some(again) = self.again {
            sleep_until(again).await;
            self.again = None;
        }
        if self.flying.is_none() {
            let Some(to) = self.to.as_ref().filter(|_| !self.waiting.is_empty()) else {
                return std::future::pending().await;
            };
            let Some(body) = self.waiting.pop_front() else { return };
            let sent = request(&self.client, to, &self.headers).json(&body).send();
            let flight = async move {
                // Whoever refuses it will do so again.
                let fine = |code: u16| code < 500 && code != 429;
                timeout(SEND_LIMIT, sent).await.is_ok_and(|sent| sent.is_ok_and(|a| fine(a.status().as_u16())))
            };
            self.flying = Some((body, Box::pin(flight)));
        }
        let Some((_, flight)) = &mut self.flying else { return };
        let is_over = flight.await;
        if let Some((body, _)) = self.flying.take().filter(|_| !is_over) {
            if self.signal != Signal::Metrics || self.waiting.is_empty() {
                self.waiting.push_front(body);
            }
            self.again = Some(Instant::now() + RETRY);
        }
    }

    /// A last try, also with a receiver that is being left alone.
    async fn send_all(&mut self) {
        self.again = None;
        while self.again.is_none() && self.to.is_some() && (self.flying.is_some() || !self.waiting.is_empty()) {
            self.send_next().await;
        }
    }
}

fn append(dir: &Path, line: &str) -> io::Result<()> {
    let path = dir.join(FILE);
    if fs::metadata(&path).is_ok_and(|file| file.len() + line.len() as u64 > LONGEST_FILE) {
        fs::rename(&path, dir.join(OLDER_FILE))?;
    }
    fs::create_dir_all(dir)?;
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(format!("{line}\n").as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_may_be_that_of_a_server_or_of_the_place_on_it() {
        let place = |written| address(Signal::Traces, written);
        let usual = Some("http://localhost:4318/v1/traces".to_string());
        for written in ["http://localhost:4318", " http://localhost:4318/ ", "http://localhost:4318/v1/traces"] {
            assert_eq!(place(written), usual, "{written}");
        }
        let own = "https://otel.example/team/in?key=1";
        assert_eq!(place(own).as_deref(), Some(own));
        for not in ["", "localhost:4318", "ftp://x", "file:///etc/passwd", "http://"] {
            assert_eq!(place(not), None, "{not}");
        }
    }

    #[test]
    fn the_file_begins_anew_before_it_grows_too_long() {
        let dir = tempfile::tempdir().unwrap();
        let long = "x".repeat(LONGEST_FILE as usize / 2 - 10);
        for _ in 0..3 {
            append(dir.path(), &long).unwrap();
        }
        let size = |name| fs::metadata(dir.path().join(name)).unwrap().len();
        assert_eq!((size(FILE), size(OLDER_FILE)), (long.len() as u64 + 1, 2 * (long.len() as u64 + 1)));
        for _ in 0..4 {
            append(dir.path(), &long).unwrap();
        }
        assert!(size(FILE) <= LONGEST_FILE && size(OLDER_FILE) <= LONGEST_FILE);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2, "Two files are all there ever is");
    }
}
