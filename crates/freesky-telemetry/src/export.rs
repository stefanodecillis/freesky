//! What the user keeps for themselves: OpenTelemetry's JSON, sent to a receiver of theirs and written to a
//! file on their computer, one request per line.

use std::{
    collections::{BTreeMap, VecDeque},
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, RwLock},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use freesky_api::telemetry::{ActionEnd, ActionKind, Fault, Part, Signal, TaskEnd, Trigger};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::{Value as Json, json};
use tokio::{
    sync::{mpsc, oneshot},
    task::spawn_blocking,
    time::{Instant, sleep_until, timeout},
};
use uuid::Uuid;

use crate::{
    environment::pairs,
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
    pub fn new() -> Self {
        Self { resource: json!({}), started: SystemTime::now() }
    }

    /// `instance` tells the user's computers apart. `given`: what they have named this one by, in the environment.
    /// That counts more, except for the name of the service, on which dashboards are built. Each key is there once.
    pub fn introduce(
        &mut self,
        about: &Attributes,
        version: Option<&str>,
        instance: Option<Uuid>,
        given: &[(String, String)],
    ) {
        let text = |value: &str| json!({"stringValue": value});
        let mut attributes = BTreeMap::new();
        attributes.extend(about.iter().map(|(key, value)| (key.to_string(), value.any())));
        attributes.extend(version.map(|version| ("service.version".to_string(), text(version))));
        attributes.extend(instance.map(|id| ("service.instance.id".to_string(), text(&id.to_string()))));
        attributes.extend(given.iter().map(|(key, value)| (key.clone(), text(value))));
        attributes.insert("service.name".into(), text("freesky"));
        let attributes: Vec<_> =
            attributes.into_iter().map(|(key, value)| json!({"key": key, "value": value})).collect();
        self.resource = json!({"attributes": attributes});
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
            ("freesky.model_speed", Value::Word(task.speed.name())),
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
        attributes.extend(task.model.name.map(|name| ("freesky.model_name", Value::Model(name))));
        attributes.extend(task.fault.map(|fault| ("error.type", Value::Word(fault.name()))));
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

/// What the receivers want to see. It may come, or change, while something is waiting to be sent.
#[derive(Clone, Default)]
pub(crate) struct Headers(Arc<RwLock<HeaderMap>>);

impl Headers {
    pub fn set(&self, headers: HeaderMap) {
        *self.0.write().unwrap() = headers;
    }

    fn now(&self) -> HeaderMap {
        self.0.read().unwrap().clone()
    }
}

/// Only what can be a header. The values do not show up in what is printed about a request.
pub(crate) fn header_map(headers: &[(String, String)]) -> Option<HeaderMap> {
    let header = |(name, value): &(String, String)| {
        let mut value = HeaderValue::from_str(value).ok()?;
        value.set_sensitive(true);
        Some((HeaderName::from_bytes(name.as_bytes()).ok()?, value))
    };
    headers.iter().map(header).collect()
}

/// What the user has entered: "abc123" is a token, "Basic YTpi" says itself what it is, and other receivers want a
/// header of their own, "X-Team: 7", or several with commas between them. The error is for the user.
pub(crate) fn access(entered: &str) -> Result<HeaderMap, String> {
    let entered = entered.trim();
    let authorization = |value: String| vec![("Authorization".to_string(), value)];
    // As in the environment: "Authorization=Bearer%20abc". A token may end with "=", too.
    let is_pair = |name: &str| name.eq_ignore_ascii_case("authorization") || name.to_lowercase().starts_with("x-");
    let headers = if entered.contains(':') {
        let mut headers: Vec<(String, String)> = vec![];
        for part in entered.split([',', '\n']) {
            match (part.split_once(':'), headers.last_mut()) {
                (Some((name, value)), _) => headers.push((name.trim().into(), value.trim().into())),
                // The comma was part of the value.
                (None, Some((_, value))) => *value = format!("{value},{part}"),
                (None, None) => headers.push((part.into(), String::new())),
            }
        }
        headers
    } else if entered.split_once('=').is_some_and(|(name, _)| is_pair(name.trim())) {
        pairs(entered)
    } else if entered.contains(' ') {
        authorization(entered.into())
    } else {
        authorization(format!("Bearer {entered}"))
    };
    let fine = headers.iter().all(|(_, value)| !value.is_empty());
    let wrong = "This is neither a token nor a header. A header looks like this: X-Team: 7.";
    header_map(&headers).filter(|_| fine).ok_or(wrong.into())
}

fn request(client: &reqwest::Client, address: &str, headers: &Headers) -> reqwest::RequestBuilder {
    client.post(address).headers(headers.now())
}

/// Sends nothing but an empty list. The error is for the user.
pub(crate) async fn test(
    client: &reqwest::Client,
    signal: Signal,
    endpoint: &str,
    headers: &Headers,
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
        401 | 403 if headers.now().is_empty() => Err("The receiver wants an access token. Enter it below.".into()),
        401 | 403 => Err("The receiver does not accept the access token.".into()),
        code @ (404 | 405) => Err(format!("There is a server, but it takes no {} here (HTTP {code}).", signal.name())),
        code => Err(format!("The receiver refuses it (HTTP {code}).")),
    }
}

pub(crate) enum Msg {
    Where {
        keep: bool,
        receivers: BTreeMap<Signal, String>,
    },
    Request(Signal, Json),
    /// The receivers see something else now.
    Authorized,
    Close(oneshot::Sender<()>),
}

/// Writes requests to the file and hands them to the lane of their signal.
pub(crate) struct Exporter {
    dir: PathBuf,
    keep: bool,
    lanes: BTreeMap<Signal, mpsc::UnboundedSender<ForLane>>,
}

impl Exporter {
    pub fn new(client: &reqwest::Client, headers: &Headers, dir: PathBuf) -> Self {
        let lane = |signal: &Signal| {
            let (lane, inbox) = mpsc::unbounded_channel();
            tokio::spawn(Lane::new(*signal, client.clone(), headers.clone()).run(inbox));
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
                Msg::Authorized => {
                    self.lanes.values().for_each(|lane| drop(lane.send(ForLane::Authorized)));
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
    Authorized,
    Close(oneshot::Sender<()>),
}

/// On its way to the receiver. `true` once it need not be sent again.
type Flight = Pin<Box<dyn Future<Output = bool> + Send>>;

/// One signal on its way to its receiver. Each has its own lane, so that a receiver that is away holds nobody else
/// up. It goes on listening while a request is on its way: the user may name another receiver meanwhile.
struct Lane {
    signal: Signal,
    client: reqwest::Client,
    headers: Headers,
    to: Option<String>,
    waiting: VecDeque<Json>,
    flying: Option<(Json, Flight)>,
    /// The receiver did not answer, so it is left alone for a while.
    again: Option<Instant>,
}

impl Lane {
    fn new(signal: Signal, client: reqwest::Client, headers: Headers) -> Self {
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
                    // What is on its way with the token before would be refused, and then wait.
                    Some(ForLane::Authorized) => {
                        self.waiting.extend(self.flying.take().map(|(body, _)| body));
                        self.again = None;
                    }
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
                // Whoever refuses it will do so again, except if only the token is missing. That may still come.
                let fine = |code: u16| code < 500 && !matches!(code, 401 | 403 | 429);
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
    private_file().append(true).open(path)?.write_all(format!("{line}\n").as_bytes())
}

/// To create one that only the user can read.
pub(crate) fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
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
    fn a_token_may_be_entered_as_people_have_it() {
        let read = |entered: &str| {
            let headers = access(entered)?;
            let text = |value: &HeaderValue| value.to_str().unwrap().to_string();
            Ok::<_, String>(headers.iter().map(|(name, value)| format!("{name}: {}", text(value))).collect::<Vec<_>>())
        };
        let bearer = Ok(vec!["authorization: Bearer abc123==".to_string()]);
        for same in ["abc123==", " abc123== ", "Bearer abc123==", "Authorization: Bearer abc123=="] {
            assert_eq!(read(same), bearer, "{same}");
        }
        assert_eq!(read("Authorization=Bearer%20abc123=="), bearer, "As in the environment");
        assert_eq!(read("Basic YTpi").unwrap(), ["authorization: Basic YTpi"]);
        assert_eq!(read("X-Team: 7, X-Data: a,b").unwrap(), ["x-team: 7", "x-data: a,b"]);
        for not in ["X Team: 7", "X-Team:", "caf\u{e9}\u{1}", ": 7"] {
            assert!(read(not).unwrap_err().contains("neither"), "{not}");
        }
        assert!(!format!("{:?}", access("abc123").unwrap()).contains("abc123"), "It is not printed");
    }

    #[test]
    fn the_name_of_the_service_is_always_the_same_and_every_key_is_there_once() {
        let mut writer = Writer::new();
        let given = |key: &str, value: &str| (key.to_string(), value.to_string());
        let id = Uuid::new_v4();
        let environment = [given("service.name", "mine"), given("host.name", "desk"), given("os.type", "other")];
        writer.introduce(&vec![("os.type", Value::Word("linux"))], Some("0.1.0"), Some(id), &environment);
        let attributes = writer.resource["attributes"].as_array().unwrap();
        let read = |one: &Json| format!("{}={}", one["key"], one["value"]["stringValue"]).replace('"', "");
        let instance = format!("service.instance.id={id}");
        let expected = ["host.name=desk", "os.type=other", &instance, "service.name=freesky", "service.version=0.1.0"];
        assert_eq!(attributes.iter().map(read).collect::<Vec<_>>(), expected);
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
