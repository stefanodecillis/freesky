//! What FreeSky measures about itself, and where that goes.
//!
//! There are two ways out, and they do not know each other. [`export`] is the user's own: OpenTelemetry, to a
//! receiver of theirs and to a file on their computer. [`usage`] is for FreeSky's makers, as little or as much
//! as the user allows. Both get [`freesky_api::telemetry::Measure`]s, which have no room for the user's words.

mod diagnostics;
mod environment;
mod export;
mod monitor;
mod system;
mod tally;
mod usage;
mod value;

use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use async_trait::async_trait;
use freesky_api::{
    config::{Config, UsageLevel},
    platform::Platform,
    telemetry::{Diagnostics, Fault, Measure, Model, Overruled, Part, Signal, Telemetry, Timed},
};
use tokio::{
    sync::{mpsc, oneshot},
    task::spawn_blocking,
    time::{Instant, sleep_until, timeout},
};

use diagnostics::History;
pub use environment::Environment;
use export::{Counted, Headers, Writer};
use monitor::{Monitor, Phase, Spent};
use system::{System, ThisComputer};
use tally::{Moment, Tally, Task};
use usage::Health;
use value::{Attributes, Value};

const INSTANCE_FILE: &str = "instance-id";
const MINUTE: Duration = Duration::from_secs(60);
/// While nobody wants to know what FreeSky costs, it wakes up only to say once a day that it is still there.
const HOUR: Duration = Duration::from_secs(3600);
const DAY: Duration = Duration::from_secs(24 * 3600);
const SUMMARY_EVERY: Duration = Duration::from_secs(6 * 3600);
/// Asking about other processes costs more than asking about our own.
const RELATED_SPACING: Duration = Duration::from_secs(5);
/// The same fault or alarm is not reported more often than this, but counted.
const REPEATED_AFTER: Duration = HOUR;
const HELD_LIMIT: Duration = Duration::from_secs(2);
/// The page asks every two seconds. Whoever has not asked for this long is no longer looking.
const LOOKING: Duration = Duration::from_secs(10);
const CLOSE_LIMIT: Duration = Duration::from_secs(1);
/// An OpenTelemetry collector hangs up after a minute of silence, which is just when the next metrics come.
/// What is sent at that moment never arrives, so FreeSky hangs up first.
const CONNECTION_REST: Duration = Duration::from_secs(30);

pub struct Options {
    /// Where the settings are. The file with measurements and the random number lie there, too.
    pub dir: PathBuf,
    /// Of an application that people use. Without it, as in tests and builds for trying something out,
    /// nothing goes to FreeSky's makers.
    pub version: Option<String>,
    pub platform: Arc<dyn Platform>,
    pub environment: Environment,
}

enum Msg {
    Configure(Box<Config>),
    Measure(Measure, Moment),
    Diagnose(oneshot::Sender<Diagnostics>),
    Close(oneshot::Sender<()>),
}

/// Takes measurements from anywhere and never waits.
pub struct Recorder {
    inbox: mpsc::UnboundedSender<Msg>,
    environment: Environment,
    client: reqwest::Client,
    headers: Headers,
    export: mpsc::UnboundedSender<export::Msg>,
}

impl Recorder {
    /// Must be called inside a tokio runtime. Ends when it is dropped.
    pub fn start(options: Options) -> Arc<Self> {
        let client = reqwest::Client::builder()
            // A receiver's credentials would go along.
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .pool_idle_timeout(CONNECTION_REST)
            .user_agent("freesky")
            .build()
            .unwrap_or_default();
        let (inbox, messages) = mpsc::unbounded_channel();
        let environment = options.environment.clone();
        let version = options.version.as_deref().and_then(usage::plain_version);
        let host = options.environment.usage_host.clone().unwrap_or_else(|| usage::HOST.into());
        let copy = usage::Copy { version, system: this_computer() };
        let (usage, for_usage) = mpsc::unbounded_channel();
        tokio::spawn(usage::Sender::new(client.clone(), host, copy, options.dir.clone()).run(for_usage));
        let (export, for_export) = mpsc::unbounded_channel();
        let headers = Headers::default();
        headers.set(export::header_map(&options.environment.headers).unwrap_or_default());
        tokio::spawn(export::Exporter::new(&client, &headers, options.dir.clone()).run(for_export));
        tokio::spawn(Worker::new(options, Box::new(ThisComputer), usage, export.clone()).run(messages));
        Arc::new(Self { inbox, environment, client, headers, export })
    }
}

#[async_trait]
impl Telemetry for Recorder {
    fn configure(&self, config: &Config) {
        let _ = self.inbox.send(Msg::Configure(Box::new(config.clone())));
    }

    fn record(&self, measure: Measure) {
        let _ = self.inbox.send(Msg::Measure(measure, Moment::now()));
    }

    fn overruled(&self) -> Overruled {
        let Environment { usage, receivers, headers, .. } = &self.environment;
        Overruled { usage: *usage, receivers: receivers.clone(), token: !headers.is_empty() }
    }

    async fn test(&self, signal: Signal, endpoint: &str) -> Result<(), String> {
        export::test(&self.client, signal, endpoint, &self.headers).await
    }

    fn authorize(&self, token: Option<&str>) -> Result<(), String> {
        let headers = token.map(export::access).transpose()?.unwrap_or_default();
        if self.environment.headers.is_empty() {
            self.headers.set(headers);
            let _ = self.export.send(export::Msg::Authorized);
        }
        Ok(())
    }

    async fn close(&self) {
        let (done, closed) = oneshot::channel();
        let _ = self.inbox.send(Msg::Close(done));
        let _ = timeout(CLOSE_LIMIT, closed).await;
    }

    async fn diagnostics(&self) -> Diagnostics {
        let (report, reported) = oneshot::channel();
        let _ = self.inbox.send(Msg::Diagnose(report));
        reported.await.unwrap_or_default()
    }
}

struct Worker {
    options: Options,
    /// Away for a moment while it is asked.
    system: Option<Box<dyn System>>,
    config: Option<Box<Config>>,
    writer: Writer,
    usage: mpsc::UnboundedSender<usage::Msg>,
    export: mpsc::UnboundedSender<export::Msg>,
    level: UsageLevel,
    exports: bool,
    tally: Tally,
    monitor: Monitor,
    history: History,
    /// When the user last looked at the page with the measurements.
    looked_at: Option<Instant>,
    /// When FreeSky looks at itself again.
    next_look: Instant,
    counted: Counted,
    /// Since the last summary.
    health: Health,
    spent_before: BTreeMap<Phase, Spent>,
    summary_at: Instant,
    active_at: Option<Instant>,
    idle_before: Spent,
    alarms: HashMap<monitor::About, Instant>,
    faults: HashMap<(Part, Fault), (Instant, u32)>,
    /// What kind of one it is, to compare what FreeSky costs.
    computer: Attributes,
}

impl Worker {
    fn new(
        options: Options,
        system: Box<dyn System>,
        usage: mpsc::UnboundedSender<usage::Msg>,
        export: mpsc::UnboundedSender<export::Msg>,
    ) -> Self {
        Self {
            options,
            system: Some(system),
            config: None,
            writer: Writer::new(),
            usage,
            export,
            level: UsageLevel::Off,
            exports: false,
            tally: Tally::default(),
            monitor: Monitor::default(),
            history: History::default(),
            looked_at: None,
            next_look: Instant::now() + MINUTE,
            counted: Counted::default(),
            health: Health::default(),
            spent_before: BTreeMap::new(),
            summary_at: Instant::now(),
            active_at: None,
            idle_before: Spent::default(),
            alarms: HashMap::new(),
            faults: HashMap::new(),
            computer: system::computer(),
        }
    }

    async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<Msg>) {
        loop {
            tokio::select! {
                biased;
                msg = inbox.recv() => match msg {
                    Some(Msg::Configure(config)) => self.configure(config).await,
                    Some(Msg::Measure(measure, now)) => self.measure(measure, now).await,
                    Some(Msg::Diagnose(report)) => {
                        self.looked_at = Some(Instant::now());
                        self.look_within(MINUTE);
                        self.read(true).await;
                        let _ = report.send(self.history.report());
                    }
                    Some(Msg::Close(done)) => {
                        self.close().await;
                        let _ = done.send(());
                    }
                    None => return,
                },
                // A time and not a pause, or it would never come while something is measured all the time.
                () = sleep_until(self.next_look) => {
                    self.next_look = Instant::now() + if self.watches() { MINUTE } else { HOUR };
                    self.look().await;
                }
            }
        }
    }

    fn look_within(&mut self, time: Duration) {
        self.next_look = self.next_look.min(Instant::now() + time);
    }

    /// The number tells the user's computers apart, at their own receivers. It is another one than that for
    /// FreeSky's makers, so that nobody can put the two together, and goes when nothing is exported.
    fn introduce(&mut self) {
        let Options { dir, version, environment, .. } = &self.options;
        let instance = if self.exports {
            usage::kept_id(dir, INSTANCE_FILE).ok()
        } else {
            let _ = std::fs::remove_file(dir.join(INSTANCE_FILE));
            None
        };
        let version = version.as_deref().and_then(usage::plain_version);
        self.writer.introduce(&this_computer(), version.as_deref(), instance, &environment.attributes);
    }

    /// Whether anybody wants to know what FreeSky costs the computer.
    fn watches(&self) -> bool {
        self.exports || self.level == UsageLevel::Full || self.is_looked_at()
    }

    fn is_looked_at(&self) -> bool {
        self.looked_at.is_some_and(|at| at.elapsed() < LOOKING)
    }

    async fn configure(&mut self, config: Box<Config>) {
        let environment = &self.options.environment;
        let may_say = environment.usage.or(self.options.version.as_ref().map(|_| config.telemetry.usage));
        // Before the end of the first setup the user has not seen what they can choose.
        let level = may_say.filter(|_| config.general.onboarded).unwrap_or(UsageLevel::Off);
        let receiver = |signal: &Signal| {
            let settings = config.telemetry.receivers.of(*signal);
            let address = environment.receivers.get(signal).map_or(settings, String::as_str);
            Some((*signal, export::address(*signal, address)?))
        };
        let receivers: BTreeMap<_, _> = Signal::ALL.iter().filter_map(receiver).collect();
        let keep = config.telemetry.keep;
        self.read(true).await;
        self.exports = keep || !receivers.is_empty();
        self.introduce();
        if level != self.level {
            // What was measured below a level is not told once it is raised.
            (self.health, self.summary_at) = (Health::default(), Instant::now());
            self.spent_before = self.monitor.spent().clone();
            self.faults.clear();
        }
        if level > self.level {
            // What it may say now is more than what it has said today.
            self.active_at = None;
        }
        self.level = level;
        let _ = self.usage.send(usage::Msg::Level(level));
        let _ = self.export.send(export::Msg::Where { keep, receivers });
        self.config = Some(config);
        self.say_active();
        if self.watches() {
            self.look_within(MINUTE);
            self.read(true).await;
        }
    }

    fn tell(&self, event: usage::Event) {
        if self.level != UsageLevel::Off {
            let _ = self.usage.send(usage::Msg::Event(event, Moment::now()));
        }
    }

    fn keep(&self, signal: Signal, request: impl FnOnce(&Writer) -> serde_json::Value) {
        if self.exports {
            let _ = self.export.send(export::Msg::Request(signal, request(&self.writer)));
        }
    }

    fn say_active(&mut self) {
        if self.level == UsageLevel::Off {
            self.active_at = None;
        } else if let Some(config) = &self.config
            && self.active_at.is_none_or(|at| at.elapsed() >= DAY)
        {
            self.tell(usage::active(config));
            self.active_at = Some(Instant::now());
        }
    }

    /// `all`: also what is only worth asking for if something changes or a while has passed.
    async fn read(&mut self, all: bool) {
        let now = Instant::now();
        if !self.watches() {
            self.monitor.lose_track();
            self.history.lose_track();
            return self.monitor.read(now, None, None);
        }
        let Some(mut system) = self.system.take_if(|_| all) else { return self.monitor.read(now, None, None) };
        let wants_related = self.monitor.wants_related(now, RELATED_SPACING);
        let asked = spawn_blocking(move || {
            let own = system.own();
            let related = wants_related.then(|| system.related());
            (system, own, related)
        });
        if let Ok((system, own, related)) = asked.await {
            self.system = Some(system);
            let now = Instant::now();
            self.history.read(now, own, related.as_deref());
            self.monitor.read(now, own, related);
        }
    }

    async fn measure(&mut self, measure: Measure, now: Moment) {
        match measure {
            Measure::State(state) => {
                let changes = Phase::of(state, false) != Phase::of(self.monitor.state(), false);
                self.read(changes).await;
                self.monitor.change(Some(state), None);
            }
            Measure::Capturing { screen, microphone } => {
                // The screen goes on and off with every step.
                self.read(microphone != self.monitor.microphone()).await;
                self.monitor.change(None, Some((screen, microphone)));
            }
            Measure::Heard { speech, took, characters } => {
                let nothing = characters == 0;
                self.history.took(Timed::Transcription, took, false);
                self.health.heard(nothing, self.transcriber(), took);
                self.counted.heard[usize::from(nothing)] += 1;
                let says = vec![
                    ("freesky.speech_ms", Value::Count(speech.as_millis() as u64)),
                    ("freesky.took_ms", Value::Count(took.as_millis() as u64)),
                    ("freesky.characters", Value::Count(characters.into())),
                ];
                self.keep(Signal::Logs, |writer| writer.note(now, "heard", says));
            }
            Measure::MicrophoneStarted { took } => {
                self.health.microphone_starts.add(took);
                self.history.took(Timed::MicrophoneStart, took, false);
                let says = vec![("freesky.took_ms", Value::Count(took.as_millis() as u64))];
                self.keep(Signal::Logs, |writer| writer.note(now, "microphone_started", says));
            }
            Measure::Fault { part, fault } => self.fault(part, fault, now),
            _ => {}
        }
        if let Some(task) = self.tally.add(measure, now) {
            self.finished(&task);
        }
    }

    fn transcriber(&self) -> Option<Model> {
        let config = self.config.as_ref()?;
        Some(Model::of(config.transcriber.as_ref()?, &config.providers))
    }

    fn finished(&mut self, task: &Task) {
        self.counted.add(task);
        self.history.finished(task);
        self.tell(usage::task(task));
        self.keep(Signal::Traces, |writer| writer.task(task));
    }

    fn fault(&mut self, part: Part, fault: Fault, now: Moment) {
        *self.counted.faults.entry((part, fault)).or_default() += 1;
        self.history.fault(part, fault);
        self.keep(Signal::Logs, |writer| writer.fault(now, part, fault));
        if self.level != UsageLevel::Full {
            return;
        }
        // The first one at once, those that follow within the hour together with the next after it.
        match self.faults.get_mut(&(part, fault)) {
            Some((at, more)) if at.elapsed() < REPEATED_AFTER => *more += 1,
            before => {
                let count = 1 + before.map_or(0, |(_, more)| *more);
                self.faults.insert((part, fault), (Instant::now(), 0));
                self.tell(usage::fault(part, fault, count));
            }
        }
    }

    /// Now and then.
    async fn look(&mut self) {
        self.say_active();
        if !self.watches() {
            return;
        }
        self.read(true).await;
        self.history.end_minute();
        self.judge().await;
        self.keep_metrics();
        if self.level == UsageLevel::Full && self.summary_at.elapsed() >= SUMMARY_EVERY {
            self.summarize();
        }
    }

    fn keep_metrics(&self) {
        self.keep(Signal::Metrics, |writer| writer.metrics(Moment::now(), &self.monitor, &self.counted));
    }

    async fn judge(&mut self) {
        // To draw the page with all this is something to do, too.
        if self.monitor.phase() != Phase::Idle || self.is_looked_at() {
            self.idle_before = self.monitor.spent().get(&Phase::Idle).cloned().unwrap_or_default();
            return;
        }
        let held = timeout(HELD_LIMIT, self.options.platform.held()).await.unwrap_or_default();
        let last_input = self.tally.last_input.map(|(kind, at)| (kind, at.elapsed()));
        let alarms = self.monitor.judge(&self.idle_before, &held, last_input);
        self.idle_before = self.monitor.spent().get(&Phase::Idle).cloned().unwrap_or_default();
        for alarm in alarms {
            if self.alarms.get(&alarm.about).is_some_and(|at| at.elapsed() < REPEATED_AFTER) {
                continue;
            }
            self.alarms.insert(alarm.about, Instant::now());
            self.history.alarm(alarm.about, alarm.last_input.map(|(kind, _)| kind));
            self.keep(Signal::Logs, |writer| writer.alarm(Moment::now(), &alarm));
            self.tell(usage::alarm(&alarm).with(UsageLevel::Full, self.computer.clone()));
        }
    }

    fn summarize(&mut self) {
        let spent = self.monitor.spent();
        let nothing = Spent::default();
        let since =
            |(phase, spent): (&Phase, &Spent)| (*phase, spent.since(self.spent_before.get(phase).unwrap_or(&nothing)));
        self.health.spent = spent.iter().map(since).collect();
        (self.health.memory, self.health.memory_peak) = (self.monitor.memory, self.monitor.memory_peak);
        self.tell(usage::health(&self.health).with(UsageLevel::Full, self.computer.clone()));
        self.spent_before = spent.clone();
        (self.health, self.summary_at) = (Health::default(), Instant::now());
    }

    async fn close(&mut self) {
        if self.watches() {
            self.read(true).await;
            self.keep_metrics();
        }
        // A short visit says little, and the next start says it again.
        if self.level == UsageLevel::Full && self.summary_at.elapsed() >= MINUTE {
            self.summarize();
        }
        let (usage_done, usage_closed) = oneshot::channel();
        let (export_done, export_closed) = oneshot::channel();
        let _ = self.usage.send(usage::Msg::Close(usage_done));
        let _ = self.export.send(export::Msg::Close(export_done));
        let _ = tokio::join!(usage_closed, export_closed);
    }
}

/// What kind of computer this is. Not which one.
fn this_computer() -> Attributes {
    let mut about = vec![("os.type", Value::Word(os())), ("host.arch", Value::Word(std::env::consts::ARCH))];
    if let Some(major) = macos_version() {
        about.push(("os.version", Value::Version(major, None)));
    }
    if cfg!(target_os = "linux") {
        about
            .push(("freesky.desktop", Value::Word(desktop(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()))));
    }
    about
}

fn os() -> &'static str {
    // As OpenTelemetry calls it.
    if cfg!(target_os = "macos") { "darwin" } else { std::env::consts::OS }
}

/// "ubuntu:GNOME"
fn desktop(names: &str) -> &'static str {
    const KNOWN: [&str; 7] = ["sway", "hyprland", "gnome", "kde", "cosmic", "niri", "wayfire"];
    let names = names.to_lowercase();
    names.split(':').find_map(|name| KNOWN.into_iter().find(|known| *known == name)).unwrap_or("other")
}

fn macos_version() -> Option<u8> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let text = std::fs::read_to_string("/System/Library/CoreServices/SystemVersion.plist").ok()?;
    major_of(&text)
}

fn major_of(plist: &str) -> Option<u8> {
    let (_, rest) = plist.split_once("<key>ProductVersion</key>")?;
    let (_, version) = rest.split_once("<string>")?;
    version.split(['.', '<']).next()?.parse().ok()
}

#[cfg(test)]
mod tests;
