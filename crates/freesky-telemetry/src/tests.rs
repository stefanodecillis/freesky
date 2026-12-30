//! The worker with a computer that exists only in memory, and a clock that jumps.

use std::sync::Mutex;

use freesky_api::{
    DisplayInfo, Frame, Point, SessionState,
    config::{ApiStyle, ModelRef, ModelSpeed, Provider},
    platform::{
        Capabilities, CaptureOptions, Element, HumanActivity, InputEvent, Permission, PermissionStatus, PlatformError,
        WindowInfo,
    },
    telemetry::{ActionKind, Family, Held, Model, Service, TaskEnd, Trigger},
};
use serde_json::Value as Json;
use tokio::sync::broadcast;

use super::*;
use crate::system::{Own, Process, Related};

#[test]
fn of_the_system_only_the_kind_is_known() {
    assert_eq!(desktop("ubuntu:GNOME"), "gnome");
    assert_eq!(desktop("sway"), "sway");
    assert_eq!(desktop("Anna's desktop"), "other");
    let plist = "<key>ProductName</key><string>macOS</string>\n<key>ProductVersion</key>\n<string>26.1</string>";
    assert_eq!(major_of(plist), Some(26));
    assert_eq!(major_of("nothing"), None);
}

/// Uses as much of a processor as it is told to.
#[derive(Clone)]
struct Load(Arc<Mutex<Used>>);

struct Used {
    at: Instant,
    own: Own,
    server: Duration,
    /// Shares of one processor, FreeSky's and the window server's.
    shares: (f64, f64),
}

impl Load {
    fn new() -> Self {
        let own = Own { memory: 64 << 20, ..Own::default() };
        Self(Arc::new(Mutex::new(Used { at: Instant::now(), own, server: Duration::ZERO, shares: (0.0, 0.1) })))
    }

    fn set(&self, own: f64, server: f64) {
        self.pass();
        self.0.lock().unwrap().shares = (own, server);
    }

    fn pass(&self) -> (Own, Duration) {
        let mut used = self.0.lock().unwrap();
        let (time, (own, server)) = (used.at.elapsed(), used.shares);
        used.at = Instant::now();
        used.own.cpu += time.mul_f64(own);
        used.server += time.mul_f64(server);
        (used.own, used.server)
    }
}

impl System for Load {
    fn own(&mut self) -> Option<Own> {
        Some(self.pass().0)
    }

    fn related(&mut self) -> Vec<Process> {
        vec![Process { id: 1, is: Related::WindowServer, cpu: self.pass().1, memory: 1 << 20 }]
    }
}

#[derive(Default)]
struct Desktop(Mutex<Vec<Held>>);

#[async_trait]
impl Platform for Desktop {
    async fn held(&self) -> Vec<Held> {
        self.0.lock().unwrap().clone()
    }
    fn capabilities(&self) -> Capabilities {
        unreachable!()
    }
    async fn permission(&self, _: Permission) -> PermissionStatus {
        unreachable!()
    }
    async fn request_permission(&self, _: Permission) -> Result<PermissionStatus, PlatformError> {
        unreachable!()
    }
    async fn displays(&self) -> Result<Vec<DisplayInfo>, PlatformError> {
        unreachable!()
    }
    async fn start_capture(&self, _: CaptureOptions) -> Result<mpsc::Receiver<Frame>, PlatformError> {
        unreachable!()
    }
    async fn stop_capture(&self) {}
    async fn input(&self, _: InputEvent) -> Result<(), PlatformError> {
        unreachable!()
    }
    async fn release_all(&self) {}
    fn human_activity(&self) -> broadcast::Receiver<HumanActivity> {
        unreachable!()
    }
    async fn active_window(&self) -> Option<WindowInfo> {
        None
    }
    async fn element_at(&self, _: Point) -> Option<Element> {
        None
    }
    async fn focused_element(&self) -> Option<Element> {
        None
    }
    async fn elements(&self, _: usize) -> Vec<Element> {
        vec![]
    }
    async fn open_app(&self, _: &str) -> Result<(), PlatformError> {
        unreachable!()
    }
}

struct Bench {
    inbox: mpsc::UnboundedSender<Msg>,
    usage: mpsc::UnboundedReceiver<usage::Msg>,
    export: mpsc::UnboundedReceiver<export::Msg>,
    load: Load,
    desktop: Arc<Desktop>,
    _dir: tempfile::TempDir,
}

fn config(level: UsageLevel, keep: bool) -> Config {
    let mut config = Config::default();
    config.general.onboarded = true;
    (config.telemetry.usage, config.telemetry.keep) = (level, keep);
    config
}

impl Bench {
    fn new(version: Option<&str>, environment: Environment, config: Config) -> Self {
        let (dir, load, desktop) = (tempfile::tempdir().unwrap(), Load::new(), Arc::new(Desktop::default()));
        let (usage_out, usage) = mpsc::unbounded_channel();
        let (export_out, export) = mpsc::unbounded_channel();
        let (inbox, messages) = mpsc::unbounded_channel();
        let options = Options {
            dir: dir.path().into(),
            version: version.map(String::from),
            platform: desktop.clone(),
            environment,
        };
        tokio::spawn(Worker::new(options, Box::new(load.clone()), usage_out, export_out).run(messages));
        let bench = Self { inbox, usage, export, load, desktop, _dir: dir };
        bench.configure(config);
        bench
    }

    fn configure(&self, config: Config) {
        let _ = self.inbox.send(Msg::Configure(Box::new(config)));
    }

    fn measure(&self, measure: Measure) {
        let _ = self.inbox.send(Msg::Measure(measure, Moment::now()));
    }

    async fn pass(&self, minutes: u64) {
        tokio::time::sleep(MINUTE * minutes as u32 + Duration::from_secs(1)).await;
    }

    async fn report(&self) -> Diagnostics {
        let (report, reported) = oneshot::channel();
        let _ = self.inbox.send(Msg::Diagnose(report));
        reported.await.unwrap()
    }

    fn events(&mut self) -> Vec<usage::Event> {
        let mut events = vec![];
        while let Ok(msg) = self.usage.try_recv() {
            if let usage::Msg::Event(event, _) = msg {
                events.push(event);
            }
        }
        events
    }

    /// The events for FreeSky's makers since the last time, as `name {property: value}`.
    fn told(&mut self) -> Vec<(&'static str, BTreeMap<String, Json>)> {
        self.events().iter().map(|event| (event.says().0, plain(event))).collect()
    }

    fn named(&mut self, name: &str) -> Vec<BTreeMap<String, Json>> {
        self.told().into_iter().filter(|(event, _)| *event == name).map(|(_, says)| says).collect()
    }

    fn exported(&mut self) -> Vec<(Signal, Json)> {
        let mut exported = vec![];
        while let Ok(msg) = self.export.try_recv() {
            if let export::Msg::Request(signal, request) = msg {
                exported.push((signal, request));
            }
        }
        exported
    }
}

fn plain(event: &usage::Event) -> BTreeMap<String, Json> {
    event.says().1.into_iter().map(|(key, value)| (key.to_string(), value.plain())).collect()
}

fn task() -> Measure {
    let model = Model { service: Service::Own, family: Family::Other, version: None, name: None };
    Measure::TaskBegan { by: Trigger::Typed, model, speed: ModelSpeed::Default }
}

/// 28 December 2026: FreeSky dragged something, went idle, and used half a processor for three hours. The
/// window server used as much again, and the screen flickered until FreeSky was quit.
#[tokio::test(start_paused = true)]
async fn the_loop_that_made_the_screen_flicker_would_have_been_seen() {
    let mut bench = Bench::new(Some("0.1.0"), Environment::default(), config(UsageLevel::Full, true));
    bench.measure(Measure::State(SessionState::Executing));
    bench.measure(task());
    bench.measure(Measure::ActionBegan { id: 1, kind: ActionKind::Drag });
    bench.measure(Measure::ActionEnded { id: 1, end: freesky_api::telemetry::ActionEnd::Done });
    bench.measure(Measure::ActionBegan { id: 2, kind: ActionKind::Wait });
    bench.measure(Measure::TaskEnded(TaskEnd::Done));
    bench.measure(Measure::State(SessionState::Idle));
    bench.pass(0).await;
    bench.load.set(0.52, 0.76);
    bench.pass(180).await;

    let alarms = bench.named("health_alarm");
    assert!((3..=4).contains(&alarms.len()), "Once an hour, not once a minute: {}", alarms.len());
    let first = &alarms[0];
    assert_eq!((&first["kind"], &first["last_action"]), (&"busy_while_idle".into(), &"drag".into()));
    assert_eq!((&first["cpu_percent"], &first["window_server_percent"]), (&52.0.into(), &76.0.into()));

    let exported = bench.exported();
    let metrics = exported.iter().filter(|(signal, _)| *signal == Signal::Metrics).count();
    assert!((179..=181).contains(&metrics), "One a minute: {metrics}");
    let log = exported.iter().find(|(signal, text)| *signal == Signal::Logs && text.to_string().contains("busy"));
    let log = log.expect("The user's own measurements say so, too").1.to_string();
    assert!(log.contains(r#""stringValue":"drag""#) && log.contains(r#""key":"window_server""#), "{log}");
}

#[tokio::test(start_paused = true)]
async fn voice_processing_that_stays_on_would_have_been_seen() {
    let mut bench = Bench::new(Some("0.1.0"), Environment::default(), config(UsageLevel::Full, false));
    bench.pass(5).await;
    assert!(bench.named("health_alarm").is_empty(), "All is well");
    *bench.desktop.0.lock().unwrap() = vec![Held::VoiceProcessing];
    bench.pass(5).await;
    let alarms = bench.named("health_alarm");
    assert_eq!(alarms.len(), 1);
    assert_eq!((&alarms[0]["kind"], &alarms[0]["held"]), (&"held_while_idle".into(), &"voice_processing".into()));
}

#[tokio::test(start_paused = true)]
async fn each_level_says_what_it_may() {
    for (level, expected) in [
        (UsageLevel::Off, vec![]),
        (UsageLevel::Minimal, vec![("app_active", 2), ("task_finished", 1)]),
        (UsageLevel::Full, vec![("app_active", 2), ("fault_reported", 1), ("health_summary", 4), ("task_finished", 1)]),
    ] {
        let mut bench = Bench::new(Some("0.1.0"), Environment::default(), config(level, false));
        bench.measure(task());
        bench.measure(Measure::Fault { part: Part::Agent, fault: Fault::Network });
        bench.measure(Measure::TaskEnded(TaskEnd::Failed));
        bench.pass(24 * 60 + 60).await;
        let mut told = BTreeMap::new();
        bench.told().into_iter().for_each(|(name, _)| *told.entry(name).or_insert(0) += 1);
        assert_eq!(told.into_iter().collect::<Vec<_>>(), expected, "{level:?}");
        assert!(bench.exported().is_empty(), "Nobody has asked for that");
    }
}

/// What it takes to compare models, also of those who have changed nothing.
#[tokio::test(start_paused = true)]
async fn at_minimal_a_task_says_how_well_which_model_did() {
    let mut bench = Bench::new(Some("0.1.0"), Environment::default(), config(UsageLevel::Minimal, false));
    let mut settings = config(UsageLevel::Minimal, false);
    settings.providers = vec![openai()];
    let chosen = ModelRef { provider: "mine".into(), model: "gpt-9-aurora".into(), coordinates: None };
    let model = Model::of(&chosen, &settings.providers);
    bench.measure(Measure::TaskBegan { by: Trigger::Typed, model, speed: ModelSpeed::Fastest });
    let second = Duration::from_secs(1);
    let step = freesky_api::telemetry::Step { first: Some(second), answer: second * 3, ..Default::default() };
    bench.measure(Measure::Step(step));
    bench.measure(Measure::Fault { part: Part::Agent, fault: Fault::NoCredit });
    bench.measure(Measure::TaskEnded(TaskEnd::Failed));
    bench.pass(1).await;
    let task = plain(&bench.events().pop().unwrap().cut(UsageLevel::Minimal).unwrap());
    for (name, says) in [
        ("service", Json::from("openai")),
        ("model", "gpt".into()),
        ("model_version", "9".into()),
        ("model_name", "gpt-9-aurora".into()),
        ("model_speed", "fastest".into()),
        ("answer_ms", 3000.into()),
        ("fault", "no_credit".into()),
    ] {
        assert_eq!(task.get(name), Some(&says), "{name}: {task:?}");
    }
    assert!(!task.contains_key("first_answer_ms") && !task.contains_key("wait_ms"), "{task:?}");
}

fn openai() -> Provider {
    let (id, base_url) = ("mine".into(), "https://api.openai.com/v1".into());
    Provider { id, style: ApiStyle::Auto, base_url, key_env: None, keyless: false, account: None }
}

#[tokio::test(start_paused = true)]
async fn the_summary_says_who_writes_down_what_is_said_and_on_what_a_computer() {
    let mut settings = config(UsageLevel::Full, false);
    settings.providers = vec![openai()];
    let by = |model: &str| Some(ModelRef { provider: "mine".into(), model: model.into(), coordinates: None });
    let heard = |ms| Measure::Heard { speech: MINUTE, took: Duration::from_millis(ms), characters: 7 };
    settings.transcriber = by("scribe-1");
    let mut bench = Bench::new(Some("0.1.0"), Environment::default(), settings.clone());
    bench.measure(heard(9000));
    settings.transcriber = by("scribe-2");
    bench.configure(settings);
    bench.measure(heard(1000));
    bench.measure(heard(2000));
    bench.pass(361).await;
    let summary = &bench.named("health_summary")[0];
    assert_eq!((&summary["heard"], &summary["transcription_ms"]), (&3.into(), &1500.into()), "{summary:?}");
    assert_eq!(summary["transcriber_name"], "scribe-2", "{summary:?}");
    let docs = include_str!("../../../docs/telemetry.md");
    for name in ["transcriber_service", "transcriber", "computer_cores", "computer_memory_gb"] {
        assert!(summary.contains_key(name) && docs.contains(&format!("`{name}`")), "{name}: {summary:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn nothing_is_said_before_the_user_has_seen_the_choice() {
    let mut new = config(UsageLevel::Minimal, true);
    new.general.onboarded = false;
    let mut bench = Bench::new(Some("0.1.0"), Environment::default(), new);
    bench.measure(task());
    bench.measure(Measure::TaskEnded(TaskEnd::Done));
    bench.pass(1).await;
    assert_eq!(bench.told(), []);
    bench.configure(config(UsageLevel::Minimal, true));
    bench.pass(1).await;
    let told: Vec<_> = bench.told().into_iter().map(|(name, _)| name).collect();
    assert_eq!(told, ["app_active"], "Not what was before");
}

#[tokio::test(start_paused = true)]
async fn a_raised_level_is_told_at_once_and_not_a_day_later() {
    let mut bench = Bench::new(Some("0.1.0"), Environment::default(), config(UsageLevel::Minimal, false));
    bench.pass(1).await;
    assert_eq!(bench.named("app_active").len(), 1);
    bench.configure(config(UsageLevel::Full, false));
    bench.pass(1).await;
    assert_eq!(bench.named("app_active").len(), 1, "Only now it may say which features are on");
    for same_or_less in [UsageLevel::Full, UsageLevel::Minimal] {
        bench.configure(config(same_or_less, false));
        bench.pass(1).await;
        assert_eq!(bench.told(), [], "{same_or_less:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn tests_and_tools_are_nobodys_use_of_freesky() {
    let mut tool = Bench::new(None, Environment::default(), config(UsageLevel::Full, false));
    tool.pass(1).await;
    assert_eq!(tool.told(), []);
    let get = |name: &str| (name == "FREESKY_TELEMETRY").then(|| "minimal".to_string());
    let mut asked = Bench::new(None, Environment::from(get), config(UsageLevel::Off, false));
    asked.pass(1).await;
    assert_eq!(asked.named("app_active").len(), 1, "Unless the environment says so");
    let get = |name: &str| (name == "DO_NOT_TRACK").then(|| "1".to_string());
    let mut not = Bench::new(Some("0.1.0"), Environment::from(get), config(UsageLevel::Full, false));
    not.pass(1).await;
    assert_eq!(not.told(), []);
}

#[tokio::test(start_paused = true)]
async fn the_same_fault_again_and_again_is_one_report_with_a_number() {
    let mut bench = Bench::new(Some("0.1.0"), Environment::default(), config(UsageLevel::Full, false));
    for _ in 0..30 {
        bench.measure(Measure::Fault { part: Part::Speech, fault: Fault::RateLimited });
    }
    bench.pass(61).await;
    bench.measure(Measure::Fault { part: Part::Speech, fault: Fault::RateLimited });
    bench.pass(0).await;
    let counts: Vec<_> = bench.named("fault_reported").iter().map(|says| says["count"].clone()).collect();
    assert_eq!(counts, [1, 30]);
}

#[tokio::test(start_paused = true)]
async fn a_long_task_does_not_keep_freesky_from_looking_at_itself() {
    let mut bench = Bench::new(Some("0.1.0"), Environment::default(), config(UsageLevel::Full, true));
    bench.measure(Measure::State(SessionState::Executing));
    bench.load.set(0.3, 0.2);
    for second in 0..600 {
        bench.measure(Measure::Capturing { screen: second % 2 == 0, microphone: false });
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let metrics = bench.exported().iter().filter(|(signal, _)| *signal == Signal::Metrics).count();
    assert!((9..=10).contains(&metrics), "One a minute: {metrics}");
}

#[tokio::test(start_paused = true)]
async fn what_was_used_while_nobody_wanted_to_know_is_not_told_later() {
    let mut bench = Bench::new(Some("0.1.0"), Environment::default(), config(UsageLevel::Full, false));
    bench.pass(2).await;
    bench.configure(config(UsageLevel::Minimal, false));
    bench.load.set(0.9, 0.9);
    bench.pass(120).await;
    bench.load.set(0.01, 0.1);
    bench.configure(config(UsageLevel::Full, false));
    bench.pass(361).await;
    let summaries = bench.named("health_summary");
    assert_eq!(summaries[0]["idle_cpu_percent"], 1.0, "{summaries:?}");
}

#[tokio::test(start_paused = true)]
async fn the_page_shows_the_last_hour_and_what_went_wrong_in_it() {
    let bench = Bench::new(None, Environment::default(), config(UsageLevel::Off, true));
    bench.measure(task());
    bench.measure(Measure::Step(freesky_api::telemetry::Step {
        look: Duration::from_millis(300),
        answer: Duration::from_millis(900),
        whole: Duration::from_millis(900),
        ..Default::default()
    }));
    bench.measure(Measure::ActionBegan { id: 1, kind: ActionKind::Drag });
    bench.measure(Measure::ActionEnded { id: 1, end: freesky_api::telemetry::ActionEnd::Failed });
    bench.measure(Measure::TaskEnded(TaskEnd::Done));
    bench.pass(10).await;
    bench.load.set(0.52, 0.76);
    bench.pass(5).await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    bench.report().await;
    bench.load.set(0.02, 0.34);
    tokio::time::sleep(Duration::from_secs(6)).await;
    let report = bench.report().await;

    use freesky_api::telemetry::{IncidentKind, Who};
    let of = |who| report.processes.iter().find(|process| process.who == who).unwrap();
    let percent = |share: Option<f32>| (share.unwrap() * 100.0).round();
    let (own, server) = (of(Who::FreeSky), of(Who::WindowServer));
    assert_eq!((percent(own.now), percent(server.now)), (2.0, 34.0), "Since the last look");
    assert_eq!((percent(own.peak), percent(server.peak)), (52.0, 76.0));
    assert_eq!((own.memory, server.memory), (64 << 20, 1 << 20));
    assert!((14..=16).contains(&report.minutes.len()), "{}", report.minutes.len());
    assert_eq!(percent(report.minutes.last().unwrap().freesky), 52.0);
    let [incident] = &report.incidents[..] else { panic!("{:?}", report.incidents) };
    assert_eq!((incident.kind, incident.last_action), (IncidentKind::BusyWhileIdle, Some(ActionKind::Drag)));
    let timing = |what| *report.timings.iter().find(|timing| timing.what == what).unwrap();
    assert_eq!((timing(Timed::Look).average_ms, timing(Timed::Model).longest_ms), (300, 900));
    assert_eq!((timing(Timed::Action).count, timing(Timed::Action).failed), (1, 1));
}

#[tokio::test(start_paused = true)]
async fn whoever_looks_sees_something_although_nothing_is_kept() {
    let bench = Bench::new(None, Environment::default(), config(UsageLevel::Off, false));
    bench.load.set(0.25, 0.5);
    bench.pass(30).await;
    assert_eq!(bench.report().await.processes[0].now, None, "Nobody has looked before");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(bench.report().await.processes[0].now, Some(0.25));
}

#[tokio::test(start_paused = true)]
async fn to_draw_the_page_is_no_reason_for_an_alarm() {
    let bench = Bench::new(None, Environment::default(), config(UsageLevel::Off, true));
    bench.load.set(0.1, 0.1);
    for _ in 0..300 {
        bench.report().await;
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    assert_eq!(bench.report().await.incidents, []);
    bench.pass(4).await;
    assert_eq!(bench.report().await.incidents.len(), 1, "Without the page it is");
}
