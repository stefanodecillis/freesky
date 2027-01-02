//! What goes to FreeSky's makers, through PostHog, if the user lets it.
//!
//! Every property names the level it needs. An event is cut down to the level when it is recorded and again
//! when it is sent, so a lower level also counts for what was waiting.

use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use freesky_api::{
    config::{Config, Receivers, UsageLevel},
    telemetry::{ActionEnd, ActionKind, Fault, Model, Part},
};
use jiff::Timestamp;
use serde_json::{Map, json};
use tokio::{
    sync::{mpsc, oneshot},
    time::{Instant, sleep_until, timeout},
};
use uuid::Uuid;

use crate::{
    export::private_file,
    monitor::{About, Alarm, Phase, Spent},
    system::Related,
    tally::{Mean, Moment, Task},
    value::{Attributes, Value, rounded},
};

/// The project is in the EU, and what is sent is stored there.
pub(crate) const HOST: &str = "https://eu.i.posthog.com";
/// It can only add events, not read any. Every copy of FreeSky contains it, so it is no secret.
const TOKEN: &str = "phc_yNXXywVPZt9xPUP7mQZ9aSbEnWCEbTzj3CsNxxGEsSBq";
pub(crate) const ID_FILE: &str = "usage-id";

/// Events that come together are sent together.
const GATHER: Duration = Duration::from_secs(10);
const SEND_LIMIT: Duration = Duration::from_secs(10);
const CLOSE_LIMIT: Duration = Duration::from_millis(800);
const FIRST_RETRY: Duration = Duration::from_secs(30);
const LONGEST_RETRY: Duration = Duration::from_secs(1800);
/// So long the events of a copy belong together if the user has not chosen [`Full`].
const PASSING: Duration = Duration::from_secs(24 * 3600);
const MOST_WAITING: usize = 200;
const MOST_AT_ONCE: usize = 50;

/// What an event says, and from which level on.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Event {
    name: &'static str,
    needs: UsageLevel,
    properties: Vec<(String, UsageLevel, Value)>,
}

use UsageLevel::{Full, Minimal};

impl Event {
    #[cfg(test)]
    pub fn says(&self) -> (&'static str, BTreeMap<&str, &Value>) {
        (self.name, self.properties.iter().map(|(name, _, value)| (name.as_str(), value)).collect())
    }

    fn new(name: &'static str, needs: UsageLevel) -> Self {
        Self { name, needs, properties: vec![] }
    }

    pub fn with(mut self, needs: UsageLevel, properties: Attributes) -> Self {
        self.properties.extend(properties.into_iter().map(|(name, value)| (name.to_string(), needs, value)));
        self
    }

    /// `idle_cpu_percent`
    fn of_phase(&mut self, phase: Phase, name: &'static str, value: Value) {
        self.properties.push((format!("{}_{name}", phase.name()), Full, value));
    }

    /// `None` if nothing of it may be said.
    pub fn cut(mut self, level: UsageLevel) -> Option<Self> {
        self.properties.retain(|(_, needs, _)| *needs <= level);
        (level != UsageLevel::Off && self.needs <= level).then_some(self)
    }
}

fn percent(share: f64) -> Value {
    rounded(share * 100.0)
}

/// FreeSky was started, is still running a day later, or may say more than before.
pub(crate) fn active(config: &Config) -> Event {
    let set = [
        ("memory", config.memory.enabled),
        ("long_tasks", config.control.long_tasks),
        ("inside_apps", config.lab.inside_apps),
        ("text_first", config.lab.text_first),
        ("replies_aloud", config.voice.replies_aloud),
        ("listen_on_open", config.voice.listen_on_open),
        ("voice", config.live.is_some() || config.transcriber.is_some()),
        ("instructions", !config.general.custom_instructions.trim().is_empty()),
        ("own_receiver", config.telemetry.receivers != Receivers::default()),
    ];
    let features = set.into_iter().filter(|(_, on)| *on).map(|(name, _)| name).collect();
    Event::new("app_active", Minimal).with(Full, vec![("features", Value::Words(features))])
}

pub(crate) fn task(task: &Task) -> Event {
    let count = |number: u32| Value::Count(number.into());
    let mut minimal = vec![
        ("trigger", Value::Word(task.by.name())),
        ("result", Value::Word(task.end.name())),
        ("seconds", Value::Count(task.took.as_secs())),
        ("steps", count(task.steps)),
        ("corrections", count(task.steered)),
        ("approvals", count(task.approvals)),
        ("actions", Value::Count(task.acted(|_, _| true))),
        ("actions_failed", Value::Count(task.acted(|_, end| end == ActionEnd::Failed))),
        ("tried_again", Value::Flag(task.tried_again)),
        ("inside_app", Value::Flag(task.inside)),
        ("service", Value::Word(task.model.service.name())),
        ("model", Value::Word(task.model.family.name())),
        ("model_speed", Value::Word(task.speed.name())),
        ("input_tokens", Value::Count(task.usage.input_tokens)),
        ("cached_input_tokens", Value::Count(task.usage.cached_input_tokens)),
        ("output_tokens", Value::Count(task.usage.output_tokens)),
    ];
    minimal.extend(task.model.version.map(|(major, minor)| ("model_version", Value::Version(major, minor))));
    minimal.extend(task.model.name.map(|name| ("model_name", Value::Model(name))));
    minimal.extend(task.fault.map(|fault| ("fault", Value::Word(fault.name()))));
    let kinds = ActionKind::ALL.iter().map(|kind| (kind.name(), task.acted(|of, _| of == *kind)));
    let mut full = vec![
        ("retries", count(task.retries)),
        ("remembered", count(task.remembered)),
        ("actions_by_kind", Value::Counts(kinds.filter(|(_, count)| *count > 0).collect())),
    ];
    let ms = |time: Mean| time.ms().map(Value::Count);
    minimal.extend(ms(task.answers).map(|time| ("answer_ms", time)));
    let times = [
        ("first_action_ms", task.first_action.map(|time| Value::Count(time.as_millis() as u64))),
        ("look_ms", ms(task.looks)),
        ("first_answer_ms", ms(task.first_answers)),
        ("action_ms", ms(task.acting)),
        ("wait_ms", ms(task.waits)),
    ];
    full.extend(times.into_iter().filter_map(|(name, time)| Some((name, time?))));
    Event::new("task_finished", Minimal).with(Minimal, minimal).with(Full, full)
}

pub(crate) fn alarm(alarm: &Alarm) -> Event {
    let mut says = vec![("kind", Value::Word(alarm.about.name()))];
    if let About::Holds(held) = alarm.about {
        says.push(("held", Value::Word(held.name())));
    }
    says.extend(alarm.own.map(|own| ("cpu_percent", percent(own))));
    let of = |who| alarm.related.get(&who).copied().map(percent);
    says.extend(of(Related::WindowServer).map(|share| ("window_server_percent", share)));
    says.extend(of(Related::AudioServer).map(|share| ("audio_server_percent", share)));
    if let Some((kind, ago)) = alarm.last_input {
        says.push(("last_action", Value::Word(kind.name())));
        says.push(("last_action_minutes_ago", Value::Count(ago.as_secs() / 60)));
    }
    Event::new("health_alarm", Full).with(Full, says)
}

pub(crate) fn fault(part: Part, fault: Fault, count: u32) -> Event {
    let says = vec![
        ("part", Value::Word(part.name())),
        ("fault", Value::Word(fault.name())),
        ("count", Value::Count(count.into())),
    ];
    Event::new("fault_reported", Full).with(Full, says)
}

/// Of some hours.
#[derive(Default)]
pub(crate) struct Health {
    pub spent: BTreeMap<Phase, Spent>,
    pub memory: u64,
    pub memory_peak: u64,
    pub heard: u32,
    /// Sounds in which there were no words.
    pub heard_nothing: u32,
    pub microphone_starts: Mean,
    /// By the model that has written down the last of it.
    pub transcriptions: Option<(Model, Mean)>,
}

impl Health {
    pub fn heard(&mut self, nothing: bool, by: Option<Model>, took: Duration) {
        self.heard += 1;
        self.heard_nothing += u32::from(nothing);
        let Some(by) = by else { return };
        // The time of one model must not be taken for that of another.
        let (_, times) = match &mut self.transcriptions {
            Some(same) if same.0 == by => same,
            other => other.insert((by, Mean::default())),
        };
        times.add(took);
    }
}

pub(crate) fn health(health: &Health) -> Event {
    let megabytes = |bytes: u64| Value::Count(bytes >> 20);
    let mut says = vec![
        ("memory_mb", megabytes(health.memory)),
        ("memory_peak_mb", megabytes(health.memory_peak)),
        ("heard", Value::Count(health.heard.into())),
        ("heard_nothing", Value::Count(health.heard_nothing.into())),
    ];
    says.extend(health.microphone_starts.ms().map(|ms| ("microphone_start_ms", Value::Count(ms))));
    if let Some((Model { service, family, version, name }, times)) = health.transcriptions {
        says.extend(times.ms().map(|ms| ("transcription_ms", Value::Count(ms))));
        says.push(("transcriber_service", Value::Word(service.name())));
        says.push(("transcriber", Value::Word(family.name())));
        says.extend(version.map(|(major, minor)| ("transcriber_version", Value::Version(major, minor))));
        says.extend(name.map(|name| ("transcriber_name", Value::Model(name))));
    }
    let mut event = Event::new("health_summary", Full).with(Full, says);
    for (phase, spent) in &health.spent {
        // Less than this says more about the moment than about FreeSky.
        if spent.watched < Duration::from_secs(10) {
            continue;
        }
        let watched = spent.watched.as_secs_f64();
        event.of_phase(*phase, "minutes", Value::Count(spent.time.as_secs() / 60));
        event.of_phase(*phase, "wakeups_per_second", rounded(spent.wakeups as f64 / watched));
        if let Some(share) = spent.cpu_share() {
            event.of_phase(*phase, "cpu_percent", percent(share));
        }
        if spent.energy > 0.0 {
            // Idle, it is a fraction of one.
            event.of_phase(*phase, "milliwatts", rounded(spent.energy * 1000.0 / watched));
        }
        for (who, name) in
            [(Related::WindowServer, "window_server_percent"), (Related::AudioServer, "audio_server_percent")]
        {
            if let Some(share) = spent.related_share(who) {
                event.of_phase(*phase, name, percent(share));
            }
        }
    }
    event
}

/// What is the same for every event of this copy of FreeSky.
pub(crate) struct Copy {
    /// Digits only, see [`plain_version`].
    pub version: Option<String>,
    pub system: Attributes,
}

/// "0.1.0", "0.1.1-nightly.20261231.12", and both with the day of the build, "+20261228". Whoever builds FreeSky themselves may call it anything.
pub(crate) fn plain_version(version: &str) -> Option<String> {
    let (number, day) = version.split_once('+').map_or((version, None), |(number, day)| (number, Some(day)));
    let digits = |part: &str| (1..=4).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
    let is_day = |day: &str| day.len() == 8 && day.bytes().all(|b| b.is_ascii_digit());
    let (number, night) = number.split_once('-').map_or((number, None), |(number, night)| (number, Some(night)));
    let is_night = |night: &str| {
        let parts: Vec<_> = night.split('.').collect();
        matches!(parts[..], ["nightly", day, run] if is_day(day) && (1..=6).contains(&run.len()) && run.bytes().all(|b| b.is_ascii_digit()))
    };
    let is_number = number.split('.').count() == 3 && number.split('.').all(digits);
    let fine = is_number && night.is_none_or(is_night) && day.is_none_or(is_day);
    fine.then(|| version.to_string())
}

/// OpenTelemetry's "host.arch" is "arch" here: a dot in a name is in the way when one asks PostHog for it.
fn plain_name(name: &str) -> String {
    let name = name.strip_prefix("freesky.").or(name.strip_prefix("host.")).unwrap_or(name);
    name.replace('.', "_")
}

struct Waiting {
    id: Uuid,
    event: Event,
    at: Timestamp,
}

pub(crate) enum Msg {
    Level(UsageLevel),
    Event(Event, Moment),
    /// Sends what is there, if that is quickly done.
    Close(oneshot::Sender<()>),
}

/// Sends, and forgets what it could not send. Nothing of this is ever written to disk, except for the id at [`Full`].
pub(crate) struct Sender {
    client: reqwest::Client,
    host: String,
    copy: Copy,
    dir: PathBuf,
    level: UsageLevel,
    /// A random number that tells this copy of FreeSky from others, and since when. Only at [`Full`], which somebody
    /// has to choose, it is kept in a file. Otherwise nothing about it is stored on the computer, and it soon passes.
    id: Option<(Uuid, Moment)>,
    waiting: VecDeque<Waiting>,
    failures: u32,
    due: Option<Instant>,
}

impl Sender {
    pub fn new(client: reqwest::Client, host: String, copy: Copy, dir: PathBuf) -> Self {
        let level = UsageLevel::Off;
        Self { client, host, copy, dir, level, id: None, waiting: VecDeque::new(), failures: 0, due: None }
    }

    pub async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<Msg>) {
        loop {
            let due = self.due.filter(|_| !self.waiting.is_empty());
            tokio::select! {
                biased;
                msg = inbox.recv() => match msg {
                    Some(Msg::Close(done)) => {
                        let _ = timeout(CLOSE_LIMIT, self.send(&mut inbox)).await;
                        let _ = done.send(());
                    }
                    Some(msg) => self.take(msg),
                    None => return,
                },
                () = sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => self.send(&mut inbox).await,
            }
        }
    }

    fn take(&mut self, msg: Msg) {
        match msg {
            Msg::Level(level) => self.set_level(level),
            Msg::Event(event, now) => {
                let Some(event) = event.cut(self.level) else { return };
                if self.waiting.len() >= MOST_WAITING {
                    self.waiting.pop_front();
                }
                // Only a clock that is thousands of years off does not fit.
                let at = Timestamp::try_from(now.wall).unwrap_or(Timestamp::UNIX_EPOCH);
                self.waiting.push_back(Waiting { id: Uuid::now_v7(), event, at });
                self.due.get_or_insert_with(|| Instant::now() + GATHER);
            }
            // Nobody closes it twice.
            Msg::Close(done) => drop(done),
        }
    }

    fn set_level(&mut self, level: UsageLevel) {
        let before = std::mem::replace(&mut self.level, level);
        let waiting = std::mem::take(&mut self.waiting);
        self.waiting = waiting
            .into_iter()
            .filter_map(|waiting| Some(Waiting { event: waiting.event.cut(level)?, ..waiting }))
            .collect();
        if level != before {
            self.id = None;
        }
        if level != Full {
            let _ = fs::remove_file(self.dir.join(ID_FILE));
        }
        if level == UsageLevel::Off {
            (self.due, self.failures) = (None, 0);
        }
    }

    /// `None` if there is no place to keep it: each start would look like another copy.
    fn id(&mut self) -> Option<Uuid> {
        let id = match self.id {
            Some((id, since)) if self.level == Full || !since.is_over(PASSING) => return Some(id),
            _ if self.level == Full => kept_id(&self.dir, ID_FILE).ok()?,
            _ => Uuid::new_v4(),
        };
        self.id = Some((id, Moment::now()));
        Some(id)
    }

    async fn send(&mut self, inbox: &mut mpsc::UnboundedReceiver<Msg>) {
        // Without anything to say there is no need for a number either.
        if self.waiting.is_empty() || self.level == UsageLevel::Off {
            return;
        }
        let Some(id) = self.id() else { return self.waiting.clear() };
        while !self.waiting.is_empty() && self.level != UsageLevel::Off {
            let batch: Vec<_> = self.waiting.iter().take(MOST_AT_ONCE).collect();
            let sent: Vec<Uuid> = batch.iter().map(|waiting| waiting.id).collect();
            let request = self.post(id, &batch);
            tokio::pin!(request);
            let level = self.level;
            let result = loop {
                tokio::select! {
                    biased;
                    msg = inbox.recv() => match msg {
                        // The request is dropped with it. What is on its way cannot be called back.
                        None => return,
                        Some(Msg::Close(_)) => {}
                        Some(msg) => {
                            self.take(msg);
                            if self.level < level {
                                return;
                            }
                        }
                    },
                    result = &mut request => break result,
                }
            };
            match result {
                Sent::Taken { again } => {
                    self.failures = 0;
                    self.waiting.retain(|waiting| !sent.contains(&waiting.id) || again.contains(&waiting.id));
                    if !again.is_empty() {
                        return self.later();
                    }
                }
                // Asking again would not help.
                Sent::Refused => self.waiting.retain(|waiting| !sent.contains(&waiting.id)),
                Sent::Failed => return self.later(),
            }
        }
        self.due = None;
    }

    fn later(&mut self) {
        let wait = FIRST_RETRY * 2u32.pow(self.failures.min(6));
        self.failures += 1;
        self.due = Some(Instant::now() + wait.min(LONGEST_RETRY));
    }

    /// Does not borrow anything, so that the level can change while it is on its way.
    fn post(&self, id: Uuid, batch: &[&Waiting]) -> impl Future<Output = Sent> + use<> {
        // In milliseconds, as PostHog writes it itself.
        let time = |at: Timestamp| format!("{at:.3}");
        let now = time(Timestamp::now());
        let events: Vec<_> = batch.iter().map(|waiting| self.written(id, waiting, time(waiting.at))).collect();
        let version = self.copy.version.as_deref().unwrap_or("0.0.0");
        let request = self
            .client
            .post(format!("{}/i/v1/analytics/events", self.host.trim_end_matches('/')))
            .bearer_auth(TOKEN)
            .header("PostHog-Sdk-Info", format!("freesky/{version}"))
            .header("PostHog-Request-Id", Uuid::now_v7().to_string())
            .header("PostHog-Attempt", (self.failures + 1).to_string())
            .header("PostHog-Request-Timestamp", &now)
            .json(&json!({"created_at": now, "batch": events}));
        async move {
            let sent = async {
                match request.send().await {
                    Ok(answer) => match answer.status().as_u16() {
                        200..=299 => Sent::Taken { again: wanted_again(&answer.json().await.unwrap_or_default()) },
                        400..=499 if !matches!(answer.status().as_u16(), 404 | 408 | 429) => Sent::Refused,
                        _ => Sent::Failed,
                    },
                    Err(_) => Sent::Failed,
                }
            };
            // Of the whole answer: somebody on the way may begin one and never end it.
            timeout(SEND_LIMIT, sent).await.unwrap_or(Sent::Failed)
        }
    }

    fn written(&self, id: Uuid, waiting: &Waiting, at: String) -> serde_json::Value {
        let Event { name, properties, .. } = &waiting.event;
        let mut says: Map<String, serde_json::Value> =
            properties.iter().map(|(name, _, value)| (name.clone(), value.plain())).collect();
        says.extend(self.copy.system.iter().map(|(name, value)| (plain_name(name), value.plain())));
        says.insert("usage_level".into(), json!(self.level.name()));
        says.extend(self.copy.version.as_ref().map(|version| ("app_version".to_string(), json!(version))));
        // PostHog puts the address the request came from where there is none, and an empty one counts as none.
        says.insert("$ip".into(), json!("0.0.0.0"));
        says.insert("$geoip_disable".into(), json!(true));
        json!({
            "event": name,
            "uuid": waiting.id.to_string(),
            "distinct_id": id.to_string(),
            "timestamp": at,
            // Nobody gets a profile.
            "options": {"process_person_profile": false},
            "properties": says,
        })
    }
}

enum Sent {
    /// All but these.
    Taken {
        again: Vec<Uuid>,
    },
    Refused,
    Failed,
}

fn wanted_again(answer: &serde_json::Value) -> Vec<Uuid> {
    let results = answer.get("results").and_then(|results| results.as_object());
    let again = results.into_iter().flatten().filter(|(_, result)| result["result"] == "retry");
    again.filter_map(|(id, _)| id.parse().ok()).collect()
}

/// Random, so it says nothing about the computer or the person. Only the user can read the file.
pub(crate) fn kept_id(dir: &Path, name: &str) -> io::Result<Uuid> {
    let path = dir.join(name);
    if let Some(id) = fs::read_to_string(&path).ok().and_then(|text| text.trim().parse().ok()) {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    fs::create_dir_all(dir)?;
    private_file().write(true).truncate(true).open(path)?.write_all(id.to_string().as_bytes())?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    #[test]
    fn a_number_passes_after_a_day_also_if_the_computer_has_slept() {
        let copy = Copy { version: None, system: vec![] };
        let mut sender = Sender::new(reqwest::Client::new(), String::new(), copy, PathBuf::from("/nowhere"));
        sender.level = Minimal;
        let first = sender.id();
        assert_eq!(sender.id(), first);
        // The clock that never jumps has hardly moved.
        sender.id.as_mut().unwrap().1.wall = SystemTime::now() - PASSING;
        let second = sender.id();
        assert_ne!(second, first);
        sender.id.as_mut().unwrap().1.wall = SystemTime::now() + PASSING;
        assert_ne!(sender.id(), second, "A clock that was set back does not keep it for years");
    }

    #[test]
    fn a_version_has_room_for_nothing_but_a_version() {
        for fine in
            ["0.1.0", "12.0.3", "0.1.0+20261228", "0.1.1-nightly.20261231.12", "0.1.1-nightly.20261231.7+20261231"]
        {
            assert_eq!(plain_version(fine).as_deref(), Some(fine));
        }
        for not in [
            "",
            "0.1",
            "0.1.0-anna",
            "0.1.0-nightly.anna.1",
            "0.1.0-nightly.20261231",
            "0.1.0-nightly.20261231.1.anna",
            "0.1.0+anna",
            "0.1.0+2026122",
            "1.0.99999",
            "Anna's",
        ] {
            assert_eq!(plain_version(not), None, "{not}");
        }
    }

    #[test]
    fn a_lower_level_takes_away_what_only_the_higher_one_may_say() {
        let event = || {
            Event::new("x", Minimal)
                .with(Minimal, vec![("a", Value::Count(1))])
                .with(Full, vec![("b", Value::Count(2))])
        };
        let names = |event: Event| event.properties.into_iter().map(|(name, ..)| name).collect::<Vec<_>>();
        assert_eq!(names(event().cut(Full).unwrap()), ["a", "b"]);
        assert_eq!(names(event().cut(Minimal).unwrap()), ["a"]);
        assert_eq!(names(event().cut(Full).unwrap().cut(Minimal).unwrap()), ["a"]);
        assert_eq!(event().cut(UsageLevel::Off), None);
        assert_eq!(Event::new("x", Full).cut(Minimal), None);
    }

    #[test]
    fn only_what_could_not_be_kept_is_sent_again() {
        let id = "019a0000-0000-7000-8000-000000000004";
        let answer = json!({"results": {
            "019a0000-0000-7000-8000-000000000001": {"result": "ok"},
            "019a0000-0000-7000-8000-000000000003": {"result": "drop", "details": "invalid_options"},
            id: {"result": "retry", "details": "not_persisted"},
        }});
        assert_eq!(wanted_again(&answer), [id.parse::<Uuid>().unwrap()]);
        assert!(wanted_again(&serde_json::Value::Null).is_empty());
    }

    #[test]
    fn active_reports_text_first_only_when_enabled() {
        let mut config = Config::default();
        let features = |cfg: &Config| {
            let event = active(cfg);
            match event.says().1.get("features") {
                Some(Value::Words(words)) => words.clone(),
                other => panic!("unexpected features: {other:?}"),
            }
        };
        assert!(!features(&config).contains(&"text_first"));
        config.lab.text_first = true;
        assert!(features(&config).contains(&"text_first"));
    }
}
