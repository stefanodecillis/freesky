//! What the user keeps for themselves: OpenTelemetry's JSON, sent to a receiver of theirs and written to a
//! file on their computer, one request per line.

use std::{
    collections::{BTreeMap, VecDeque},
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use freesky_api::telemetry::{ActionEnd, ActionKind, Fault, Part, TaskEnd, Trigger};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Signal {
    Traces,
    Metrics,
    Logs,
}

impl Signal {
    fn path(self) -> &'static str {
        match self {
            Self::Traces => "traces",
            Self::Metrics => "metrics",
            Self::Logs => "logs",
        }
    }
}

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

/// Where `/v1/traces` and the others begin. `None` if that is no address.
pub(crate) fn base(endpoint: &str) -> Option<String> {
    let endpoint = endpoint.trim().trim_end_matches('/');
    let address = reqwest::Url::parse(endpoint).ok()?;
    let fine = matches!(address.scheme(), "http" | "https") && address.has_host();
    let base = [Signal::Traces, Signal::Metrics, Signal::Logs]
        .iter()
        .find_map(|signal| endpoint.strip_suffix(&format!("/v1/{}", signal.path())))
        .unwrap_or(endpoint);
    fine.then(|| base.to_string())
}

fn request(
    client: &reqwest::Client,
    base: &str,
    headers: &[(String, String)],
    signal: Signal,
) -> reqwest::RequestBuilder {
    let request = client.post(format!("{base}/v1/{}", signal.path()));
    headers.iter().fold(request, |request, (name, value)| request.header(name, value))
}

/// Sends nothing but an empty list. The error is for the user.
pub(crate) async fn test(client: &reqwest::Client, endpoint: &str, headers: &[(String, String)]) -> Result<(), String> {
    let base = base(endpoint).ok_or("This is not an address. It looks like http://localhost:4318.")?;
    for signal in [Signal::Traces, Signal::Metrics, Signal::Logs] {
        let empty = match signal {
            Signal::Traces => json!({"resourceSpans": []}),
            Signal::Metrics => json!({"resourceMetrics": []}),
            Signal::Logs => json!({"resourceLogs": []}),
        };
        let sent = timeout(TEST_LIMIT, request(client, &base, headers, signal).json(&empty).send()).await;
        match sent {
            Err(_) => return Err("Nobody answers at this address.".into()),
            Ok(Err(_)) => return Err("Nothing can be reached at this address.".into()),
            Ok(Ok(answer)) if answer.status().is_success() => {}
            Ok(Ok(answer)) => {
                let status = answer.status().as_u16();
                return Err(match status {
                    401 | 403 => "The receiver wants to know who sends. Set OTEL_EXPORTER_OTLP_HEADERS.".into(),
                    404 | 405 => format!("There is a server, but it takes no {} (HTTP {status}).", signal.path()),
                    _ => format!("The receiver refuses {} (HTTP {status}).", signal.path()),
                });
            }
        }
    }
    Ok(())
}

pub(crate) enum Msg {
    Where { keep: bool, endpoint: Option<String> },
    Request(Signal, Json),
    Close(oneshot::Sender<()>),
}

/// Brings requests to the file and to the receiver.
pub(crate) struct Exporter {
    client: reqwest::Client,
    headers: Vec<(String, String)>,
    dir: PathBuf,
    keep: bool,
    base: Option<String>,
    waiting: VecDeque<(Signal, Json)>,
    /// The receiver did not answer, so it is left alone for a while.
    again: Option<Instant>,
}

impl Exporter {
    pub fn new(client: reqwest::Client, headers: Vec<(String, String)>, dir: PathBuf) -> Self {
        Self { client, headers, dir, keep: false, base: None, waiting: VecDeque::new(), again: None }
    }

    pub async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<Msg>) {
        loop {
            let again = self.again;
            tokio::select! {
                biased;
                msg = inbox.recv() => match msg {
                    Some(msg) => self.take(msg).await,
                    None => return,
                },
                () = sleep_until(again.unwrap_or_else(Instant::now)), if again.is_some() => {
                    self.again = None;
                    self.send().await;
                }
            }
        }
    }

    async fn take(&mut self, msg: Msg) {
        match msg {
            Msg::Where { keep, endpoint } => {
                let base = endpoint.as_deref().and_then(base);
                if base != self.base {
                    // What was meant for one receiver does not go to another.
                    self.waiting.clear();
                    self.again = None;
                }
                (self.keep, self.base) = (keep, base);
                if !keep {
                    for name in [FILE, OLDER_FILE] {
                        let _ = fs::remove_file(self.dir.join(name));
                    }
                }
            }
            Msg::Request(signal, request) => {
                if self.keep {
                    let (dir, line) = (self.dir.clone(), request.to_string());
                    // Nothing depends on it, and the user can do nothing about a full disk here.
                    let _ = spawn_blocking(move || append(&dir, &line)).await;
                }
                if self.base.is_none() {
                    return;
                }
                if signal == Signal::Metrics {
                    // They count from the start, so the newest says it all.
                    self.waiting.retain(|(waiting, _)| *waiting != Signal::Metrics);
                }
                if self.waiting.len() >= MOST_WAITING {
                    self.waiting.pop_front();
                }
                self.waiting.push_back((signal, request));
                if self.again.is_none() {
                    self.send().await;
                }
            }
            Msg::Close(done) => {
                let _ = timeout(CLOSE_LIMIT, self.send()).await;
                let _ = done.send(());
            }
        }
    }

    async fn send(&mut self) {
        let Some(base) = self.base.clone() else { return };
        while let Some((signal, body)) = self.waiting.front() {
            let sent = timeout(SEND_LIMIT, request(&self.client, &base, &self.headers, *signal).json(body).send());
            let taken = match sent.await {
                // Whoever refuses it will do so again.
                Ok(Ok(answer)) => !answer.status().is_server_error() && answer.status().as_u16() != 429,
                _ => false,
            };
            if !taken {
                self.again = Some(Instant::now() + RETRY);
                return;
            }
            self.waiting.pop_front();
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
    fn an_address_may_be_written_as_people_find_it() {
        let expected = Some("http://localhost:4318".to_string());
        for written in ["http://localhost:4318", " http://localhost:4318/ ", "http://localhost:4318/v1/traces"] {
            assert_eq!(base(written), expected, "{written}");
        }
        assert_eq!(base("https://otel.example/team/v1/logs").as_deref(), Some("https://otel.example/team"));
        for not in ["", "localhost:4318", "ftp://x", "file:///etc/passwd", "http://"] {
            assert_eq!(base(not), None, "{not}");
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
