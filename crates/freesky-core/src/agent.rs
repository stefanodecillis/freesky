//! One run of the agent: look, ask the model, act while it is still answering, repeat.
//!
//! A correction, a takeover and a stop all end the run. What it did stays in the
//! [`History`], and the next run continues from there.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};

use freesky_api::{
    Action, EncodedImage, Event, MouseButton, Point, Rect, Risk,
    config::{Decision, ModelRef},
    model::{
        CoordinateSpace, ModelError, ModelEvent, ModelRequest, Part, ToolCall, ToolResult, ToolSpec, Usage, VisionModel,
    },
    platform::{Element, WindowInfo},
    protocol::{ActionOutcome, MemoryEntry, OverlayShape, Picture, Speaker},
    telemetry::{self, Fault, Measure},
};
use futures_util::StreamExt;
use serde_json::Value;
use tokio::{
    sync::{mpsc, oneshot},
    time::{Instant, sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    Shared, brief,
    consent::{self, Talk, as_typed, consequence, on_one_line, readable},
    executor::{self, OWN_WINDOW},
    gate::{Closure, Ticket},
    history::History,
    listing::{self, Listing},
    memory::{self, Change, Proposal},
    perception::{self, NoScreen, Perception, Screen, Watch, Whereabouts},
    safety::{self, Situation},
    session::Msg,
    store::Trouble,
    tools::{self, PromptParts, Step},
    used_up,
};

const MAX_OUTPUT_TOKENS: u32 = 8192;
const MAX_RETRIES: u32 = 5;
/// About five minutes. Nobody may be there to go on with a long task by hand.
const MAX_RETRIES_OF_LONG_TASKS: u32 = 15;
/// Model turns. Even a long task asks some time, or one that goes round in circles would use up everything.
const LONGEST_TASK: u32 = 1000;
const FIRST_BACKOFF: Duration = Duration::from_millis(500);
const LONGEST_BACKOFF: Duration = Duration::from_secs(30);
/// Thinking models can be silent for a long time, but not for this long.
const SILENCE_LIMIT: Duration = Duration::from_secs(90);
/// A provider that falls silent twice in a row is not going to answer the third time.
const MAX_SILENCES: u32 = 2;
const STUCK_AFTER: u32 = 3;
/// Well before the end that `Services::usable_key` keeps clear of.
const RENEW_AFTER: Duration = Duration::from_secs(5 * 60);
const GIVE_UP_AFTER: u32 = 10;
/// Characters. More than this is no remark but something to read.
const LONG_REPLY: usize = 280;
/// How long the focus may take to follow a Tab, and how long we wait to see whether Enter moves it.
const FOCUS_LIMIT: Duration = Duration::from_millis(500);
const FOCUS_POLL: Duration = Duration::from_millis(40);
/// How long the question may take to get out of the way once it is answered.
const RETURN_LIMIT: Duration = Duration::from_secs(1);
const GRANT_LIFETIME: Duration = Duration::from_secs(60);

pub(crate) enum Start {
    Instruct(String),
    /// By the voice model, in its own words.
    Relayed(String),
    /// Nobody has decided whether it was meant for the agent, or whether it was speech at all.
    Heard(String, When),
    Resume,
    /// The user has clicked what the agent had pointed at.
    Followed,
}

/// When the microphone has heard something.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum When {
    Idle,
    /// The agent has asked a question.
    Asked,
    Working,
}

impl When {
    fn hint(self) -> &'static str {
        match self {
            Self::Idle => {
                "[The microphone has heard this. If it is clearly a request or a question to you, go ahead. If it is anything \
                 else, such as a stray word, a greeting, a noise that was taken for words, or talk with somebody else, call \
                 finish at once and leave everything empty. Do not ask what was meant.]"
            }
            Self::Asked => {
                "[The microphone has heard this after your question. If it is clearly no answer to it, ask the same question \
                 once more.]"
            }
            Self::Working => {
                "[The microphone has heard this while you were working. Take it as a correction or an addition to the task, \
                 and go on from what the screen shows now. If it is clearly not meant for you, go on with the task as if \
                 nothing had been said.]"
            }
        }
    }
}

pub(crate) enum Report {
    Confirm {
        message: String,
        risk: Risk,
        reply: oneshot::Sender<bool>,
    },
    /// The question is moot, for instance because the connection was lost.
    ConfirmationMoot,
    Progress(String),
    End(End),
}

pub(crate) enum End {
    Finished {
        summary: String,
        note: Option<String>,
        answer: Option<String>,
        usage: Usage,
    },
    /// The agent needs the user to say something.
    Asked(String),
    Failed {
        trouble: Trouble,
        resumable: bool,
    },
    Cancelled,
}

pub(crate) struct Run {
    pub shared: Arc<Shared>,
    /// The controls of the newest text listing, and its words.
    pub listed: Mutex<(Vec<Element>, String)>,
    /// The model asked to see a screenshot on the next turn.
    pub picture: AtomicBool,
    pub id: u64,
    pub history: Arc<tokio::sync::Mutex<History>>,
    pub talk: Arc<Mutex<Talk>>,
    /// Tokens spent on finding out whether the user has to be asked.
    pub checked: Mutex<Usage>,
    pub perception: Arc<Perception>,
    /// The screen is recorded while there is one.
    pub watching: Mutex<Option<Watch>>,
    pub cancel: CancellationToken,
    pub access: Mutex<Access>,
    /// Where a click was held back because something else had come there. The new picture shows
    /// it, so the next click goes through: some places never stand still.
    pub moved: Mutex<Option<Point>>,
    /// Approved, but not carried out because the focus moved while the user answered.
    pub grant: Mutex<Option<(String, Risk, Instant)>>,
    /// The model wanted to finish early and was told to go on. It has not acted since.
    pub sent_on: AtomicBool,
    /// The model ended with mere text, and was told that nobody reads it.
    pub told_unread: AtomicBool,
    /// How often something it wanted to change about the memory was refused.
    pub not_kept: AtomicU32,
    /// Something was drawn on the screen, and is gone now.
    pub wiped: bool,
    /// A new task, not a correction or an answer.
    pub fresh: bool,
}

/// This run's claim on the desktop.
#[derive(Clone, Copy)]
pub(crate) enum Access {
    Open(Ticket),
    Closed(Closure),
}

/// What the model is told at the beginning. It stays the same for the whole run, also when the agent keeps
/// something: the provider has the beginning of a request ready only while it is the same as before.
struct Known {
    browser: Option<String>,
    memory: Vec<MemoryEntry>,
    /// As of this change by the user. What they take away while they are asked about a step is gone at once.
    edits: u64,
}

struct Asked {
    space: CoordinateSpace,
    system: String,
    tools: Vec<ToolSpec>,
}

#[derive(Default)]
struct Reply {
    text: String,
    calls: Vec<ToolCall>,
    state: Option<Value>,
    usage: Usage,
    error: Option<ModelError>,
    /// The error is that nothing came.
    silent: bool,
    /// It was heard to the end.
    complete: bool,
    /// When it began to answer.
    first: Option<Instant>,
    took: Duration,
}

#[derive(Default)]
struct Acted {
    results: Vec<ToolResult>,
    inputs: Vec<Action>,
    /// When the last of them had been carried out.
    input_at: Option<Instant>,
    /// A step failed, so those planned after it no longer make sense.
    broken: bool,
    /// The agent has gone into an application or has come back, and the model has seen nothing of it yet.
    moved: bool,
    end: Option<End>,
}

impl Run {
    pub async fn run(self, start: Start) {
        let end = self.work(start).await;
        match &end {
            End::Finished { summary, .. } => self.talk.lock().unwrap().reported(summary),
            End::Asked(question) => self.talk.lock().unwrap().asked(question),
            End::Failed { .. } | End::Cancelled => {}
        }
        self.report(Report::End(end));
    }

    fn report(&self, report: Report) {
        self.shared.tell(Msg::Run(self.id, report));
    }

    async fn work(&self, start: Start) -> End {
        // The previous run holds this until it has recorded how far it got.
        let mut history = self.history.lock().await;
        let hint = if let Start::Heard(_, when) = &start { Some(when.hint()) } else { None };
        if self.wiped {
            history.tell("[What you had drawn on the screen is gone.]");
        }
        match start {
            Start::Instruct(ref text) | Start::Relayed(ref text) | Start::Heard(ref text, _) => {
                (history.steps, history.usage) = (0, Usage::default());
                // Without it, a model takes the news of today for those of yesterday.
                let now = jiff::ZonedDateTime::now().strftime("%A, %-d %B %Y, %H:%M");
                {
                    let mut talk = self.talk.lock().unwrap();
                    if matches!(start, Start::Relayed(_)) { talk.relayed(text) } else { talk.user(text) }
                }
                if let Some(hint) = hint {
                    history.tell(hint);
                }
                history.tell(format!("[It is {now}.]\nThe user says: {text}"));
            }
            Start::Resume => history.tell(
                "[The user had control of the computer and may have changed something. Continue the task from what the screen \
                 shows now.]",
            ),
            Start::Followed => history.tell("[The user has clicked where you pointed. Go on from what the screen shows now.]"),
        }
        // The run before may have been on its way when it was cancelled.
        self.shared.has_arrived().await;
        // Where the last task ended says nothing about where this one belongs.
        if self.fresh && self.shared.inside().is_some() {
            self.perception.rest().await;
            self.shared.leave_app().await;
        }
        let config = self.shared.config();
        let model = tokio::select! {
            biased;
            () = self.cancel.cancelled() => return End::Cancelled,
            model = self.shared.vision_model(&config.agent) => match model {
                Ok(model) => model,
                Err(trouble) => return End::Failed { trouble, resumable: false },
            },
        };
        let mut model = model;
        let mut known = Known { browser: self.shared.find_browser().await, memory: vec![], edits: u64::MAX };
        let renews = config.providers.iter().any(|p| p.id == config.agent.provider && p.account.is_some());
        let mut key_is_from = Instant::now();
        let mut before: Option<(Vec<Screen>, Vec<Action>)> = None;
        // How often the last actions were done in a row while the screen stood still.
        let mut streak = 0;
        let (mut failures, mut silences) = (0, 0);
        let mut since = None;
        let long = config.control.long_tasks;
        let (most, retries) =
            if long { (LONGEST_TASK, MAX_RETRIES_OF_LONG_TASKS) } else { (config.control.max_turns, MAX_RETRIES) };
        loop {
            if history.steps >= most {
                return End::Asked(format!(
                    "I have taken {} steps and am not done yet. Should I go on?",
                    history.steps
                ));
            }
            if streak >= GIVE_UP_AFTER {
                return End::Asked("I keep trying the same thing, and nothing changes. What should I do?".into());
            }
            // A sign-in lasts an hour, a task may take longer.
            if renews && key_is_from.elapsed() > RENEW_AFTER {
                key_is_from = Instant::now();
                // If that fails, the present one may still do.
                if let Ok(renewed) = self.shared.vision_model(&config.agent).await {
                    model = renewed;
                }
            }
            let looked_at = Instant::now();
            let screens = tokio::select! {
                biased;
                () = self.cancel.cancelled() => return End::Cancelled,
                screens = self.look(&mut history, since, model.max_image_edge()) => match screens {
                    Ok(screens) => screens,
                    Err(end) => return end,
                },
            };
            self.look_away();
            let look = looked_at.elapsed();
            let listing = if config.lab.text_first { self.listing().await } else { None };
            let mut now = self.show(&screens, since.is_some(), listing).await;
            let unchanged = before.as_ref().is_some_and(|(old, _)| !perception::differs(old, &screens));
            if let Some((_, inputs)) = &before
                && unchanged
                && streak >= STUCK_AFTER
            {
                now.push(Part::Text(format!(
                    "[You have now done the same thing {streak} times and the screen has not changed. Do not repeat it. Work out why it \
                     has no effect and try another way, or ask the user. The action was: {}.]",
                    inputs.iter().map(|a| summary(a, None)).collect::<Vec<_>>().join(", ")
                )));
            }
            let edits = self.shared.memory_edits.load(Ordering::Relaxed);
            if known.edits != edits {
                (known.memory, known.edits) = (self.shared.store.memory(), edits);
            }
            let asked = self.asked(&config.agent, model.as_ref(), screens.len(), &known);
            let (turns, steady) = history.request(&now);
            let request = ModelRequest {
                system: asked.system.clone(),
                tools: asked.tools.clone(),
                turns,
                steady,
                max_output_tokens: MAX_OUTPUT_TOKENS,
            };

            let halt = self.cancel.child_token();
            let (sender, calls) = mpsc::unbounded_channel();
            let begun = Instant::now();
            let (reply, acted) = tokio::join!(
                self.read(model.as_ref(), request, sender, &halt),
                self.act_on(calls, &screens, asked.space, &halt)
            );
            let mut usage = reply.usage;
            add(&mut usage, std::mem::take(&mut *self.checked.lock().unwrap()));
            add(&mut history.usage, usage);
            let fault = reply.error.as_ref().and_then(Fault::of);
            let first = reply.first.map(|at| at - begun);
            let (answer, whole) = (reply.took, begun.elapsed());
            let cut_short = !reply.complete;
            // Also of a step that failed or was cut short: it has cost as much.
            let step = telemetry::Step { look, first, answer, cut_short, whole, usage, fault };
            self.shared.events.measure(Measure::Step(step));
            if let Some(fault) = fault {
                self.shared.events.fault(telemetry::Part::Agent, fault);
            }
            let answered = !(reply.calls.is_empty() && reply.text.is_empty());
            let waiting = reply.calls.is_empty();
            let text = reply.text.clone();
            if answered {
                history.steps += 1;
                history.say(now);
                history.exchange(reply.text, reply.calls, reply.state, acted.results);
                since = Some((acted.input_at.unwrap_or_else(Instant::now), acted.input_at.is_some()));
            }
            if let Some(mut end) = acted.end {
                if let End::Finished { usage, .. } = &mut end {
                    *usage = history.usage;
                }
                return end;
            }
            if self.cancel.is_cancelled() {
                return End::Cancelled;
            }
            // Whether it is an answer or only "done" is for the model to say, so it gets to use `finish`.
            if reply.error.is_none() && answered && waiting && !self.told_unread.swap(true, Ordering::Relaxed) {
                history.tell(
                    "[The user does not see what you write beside your calls. If the task has ended, call finish: what they \
                     wanted to know goes into answer. Otherwise go on.]",
                );
                continue;
            }
            let error = match reply.error {
                None if answered && waiting => {
                    let answer = (text.chars().count() > LONG_REPLY).then(|| text.clone());
                    return End::Finished { summary: text.clone(), note: Some(text), answer, usage: history.usage };
                }
                None if answered => None,
                None => Some(ModelError::Server("it gave an empty answer".into())),
                error => error,
            };
            if let Some(error) = error {
                self.look_away();
                self.suspend();
                failures += 1;
                silences = if reply.silent { silences + 1 } else { 0 };
                let transient = error.is_transient() && used_up(&error).is_none();
                if !transient || failures > retries || silences >= MAX_SILENCES {
                    let trouble = self.shared.trouble(&error, &config.agent.provider);
                    return End::Failed { trouble, resumable: transient };
                }
                let wait = match error {
                    ModelError::RateLimited { retry_after: Some(wait) } => wait,
                    _ => FIRST_BACKOFF * 2u32.pow((failures - 1).min(10)),
                };
                tokio::select! {
                    biased;
                    () = self.cancel.cancelled() => return End::Cancelled,
                    () = sleep(wait.min(LONGEST_BACKOFF)) => {}
                }
                if !self.regain() {
                    return End::Cancelled;
                }
                continue;
            }
            (failures, silences) = (0, 0);
            let same = unchanged && before.is_some_and(|(_, inputs)| alike(&inputs, &acted.inputs));
            streak = if same { streak + 1 } else { 1 };
            before = Some((screens, acted.inputs));
        }
    }

    fn watch(&self) {
        self.watching.lock().unwrap().get_or_insert_with(|| self.perception.watch());
    }

    fn look_away(&self) {
        *self.watching.lock().unwrap() = None;
    }

    /// Whether there is a picture of now from each of these displays.
    async fn sees(&self, screens: &[Screen]) -> Result<(), ActionOutcome> {
        self.watch();
        let seen = tokio::select! {
            biased;
            () = self.cancel.cancelled() => return Err(ActionOutcome::Cancelled),
            seen = self.perception.is_current(screens) => seen,
        };
        let message = "The screen could not be seen just now, so nothing was done.";
        if seen { Ok(()) } else { Err(ActionOutcome::Failed { message: message.into() }) }
    }

    async fn look(
        &self,
        history: &mut History,
        since: Option<(Instant, bool)>,
        max_edge: u32,
    ) -> Result<Vec<Screen>, End> {
        self.watch();
        let mut told = false;
        loop {
            if let Some((since, after_input)) = since {
                let known = self.listed.lock().unwrap().1.clone();
                if after_input && !known.is_empty() {
                    tokio::select! {
                        () = self.perception.settle(since, after_input) => {}
                        () = self.reads_new(&known) => {}
                    }
                    self.has_loaded().await;
                } else {
                    self.perception.settle(since, after_input).await;
                }
            }
            match self.perception.screens(max_edge).await {
                Ok(screens) => return Ok(screens),
                Err(NoScreen::Excluded(app)) => {
                    if !told {
                        told = true;
                        let hint = "Switch to another application to let it continue.";
                        self.shared
                            .events
                            .problem((format!("FreeSky cannot look while {app} is in front."), Some(hint.into())));
                    }
                    self.perception.until_not_excluded().await;
                }
                // There is always the whole screen.
                Err(NoScreen::Failed(error)) if let Some(app) = self.shared.inside() => {
                    self.look_away();
                    self.perception.rest().await;
                    self.shared.leave_app().await;
                    history.tell(format!(
                        "[You can no longer work inside {}: {error}. You are back on the whole screen. Go on there.]",
                        readable(&app)
                    ));
                    self.watch();
                }
                Err(NoScreen::Failed(error)) => {
                    self.shared.events.fault(telemetry::Part::Screen, Fault::System);
                    let hint = "Check that FreeSky may record the screen, then open it again.";
                    let trouble = (format!("The screen cannot be seen: {error}."), Some(hint.into()));
                    return Err(End::Failed { trouble, resumable: false });
                }
            }
        }
    }

    async fn all_elements(&self) -> Vec<Element> {
        self.shared.platform.in_sight(400).await.into_iter().flat_map(|(_, elements)| elements).collect()
    }

    /// Until the window says something else than before, and says it twice. Then it is ready, whatever still moves in it.
    async fn reads_new(&self, known: &str) {
        const AGAIN: Duration = Duration::from_millis(70);
        let mut last = None;
        loop {
            let text = self.listing().await.map(|listing| listing.text);
            if text.is_some() && text.as_deref() != Some(known) && text == last {
                return;
            }
            last = text;
            sleep(AGAIN).await;
        }
    }

    /// A page that says it is loading is soon another one.
    async fn has_loaded(&self) {
        const LIMIT: Duration = Duration::from_millis(3000);
        let begun = Instant::now();
        while begun.elapsed() < LIMIT && self.listing().await.is_some_and(|listing| listing::is_loading(&listing.text))
        {
            sleep(Duration::from_millis(80)).await;
        }
    }

    async fn listing(&self) -> Option<Listing> {
        const MOST: usize = 400;
        /// What is cut off at the edge of a window cannot be clicked: something else begins there.
        const EDGE: f64 = 4.0;
        let excluded = self.shared.config().privacy.excluded_apps.clone();
        let windows = self.shared.platform.in_sight(MOST).await;
        if windows.first().is_none_or(|(window, _)| safety::is_excluded(window, &excluded)) {
            return None;
        }
        let displays = self.shared.platform.displays().await.ok()?;
        let fallback = displays.iter().find(|d| d.primary).or_else(|| displays.first())?.bounds;
        let windows: Vec<_> = windows
            .into_iter()
            .filter(|(window, _)| !safety::is_excluded(window, &excluded) && !safety::is_ours(window))
            .map(|(window, elements)| {
                let b = window.bounds.unwrap_or(fallback);
                let screen = displays.iter().find(|d| d.bounds.contains(b.center())).map_or(fallback, |d| d.bounds);
                let area = Rect::new(b.x + EDGE, b.y + EDGE, (b.w - 2.0 * EDGE).max(0.0), (b.h - 2.0 * EDGE).max(0.0));
                let large = screen.w > 0.0 && screen.h > 0.0 && b.w * b.h > 0.45 * screen.w * screen.h;
                let terminal = safety::is_terminal_window(&window);
                listing::Seen { title: window.title, area, elements, large, terminal }
            })
            .collect();
        listing::listing(&windows)
    }

    async fn is_in(&self, field: &Element, limit: Duration) -> bool {
        let begun = Instant::now();
        while begun.elapsed() < limit {
            let now = self.shared.platform.focused_element().await;
            if now.is_some_and(|now| now.name == field.name && (now.role == field.role || now.bounds == field.bounds)) {
                return true;
            }
            sleep(Duration::from_millis(20)).await;
        }
        false
    }

    /// Waits until this field has the keyboard. `false` only if it is known that another one has it.
    async fn has_keyboard(&self, field: &Element) -> bool {
        const LIMIT: Duration = Duration::from_millis(350);
        let (begun, mut other) = (Instant::now(), false);
        while begun.elapsed() < LIMIT {
            if let Some(now) = self.shared.platform.focused_element().await {
                if now.name == field.name && (now.role == field.role || now.bounds == field.bounds) {
                    return true;
                }
                other = matches!(
                    now.role.as_str(),
                    "text_field" | "search_field" | "password_field" | "text_area" | "combo_box" | "spin_button"
                );
            }
            sleep(Duration::from_millis(25)).await;
        }
        !other
    }

    /// What a field holds if it is not what was typed into it. Forms may reformat punctuation, so only
    /// letters and digits count.
    async fn holds_else(&self, field: &Element, text: &str) -> Option<String> {
        const LIMIT: Duration = Duration::from_millis(500);
        let plain =
            |text: &str| text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
        let typed = text.trim_end_matches('\n');
        let all_plain = plain(typed);
        // The listing keeps only the beginning of a long field.
        let wanted: String = all_plain.chars().take(80).collect();
        let truncated = all_plain.chars().count() > 80;
        let begun = Instant::now();
        loop {
            let elements = self.all_elements().await;
            // Where a page has gone on, there is nothing left to compare.
            let holds = listing::again(field, &elements)?.state.clone()?;
            let matches = if holds == "empty" {
                typed.trim().is_empty()
            } else {
                let got = plain(&holds);
                if truncated { got.starts_with(&wanted) } else { got == wanted }
            };
            if matches {
                return None;
            }
            if begun.elapsed() >= LIMIT {
                return (!text.ends_with('\n')).then_some(holds);
            }
            sleep(Duration::from_millis(40)).await;
        }
    }

    /// Carries out a step on a control of the listing, which may have moved since.
    async fn on_item(&self, step: Step, halt: &CancellationToken, acted: &mut Acted) -> Result<String, String> {
        if acted.moved {
            acted.broken = true;
            return Err("Not done: you are somewhere else now. Look at the new screen first.".into());
        }
        let Step::Item { n, text, count, right, why, risk } = step else { unreachable!("only for these") };
        let known = n.checked_sub(1).and_then(|n| self.listed.lock().unwrap().0.get(n).cloned());
        let Some(known) = known else {
            acted.broken = true;
            return Err(format!("There is no control {n} in the newest text of the screen."));
        };
        // Writing into a form changes nothing around it. After anything else, the screen may be another one.
        let quiet = acted
            .inputs
            .iter()
            .rev()
            .take(2)
            .all(|action| matches!(action, Action::Type { .. } | Action::Keypress { .. }))
            || acted.inputs.is_empty();
        self.watch();
        let mut elements = self.all_elements().await;
        if let Some(at) = acted.input_at.filter(|_| !quiet) {
            // Ready is a control that is there and stays where it is, or a screen that has come to rest.
            let still = async {
                loop {
                    let before = listing::again(&known, &elements).filter(|it| it.enabled).and_then(|it| it.bounds);
                    sleep(Duration::from_millis(90)).await;
                    elements = self.all_elements().await;
                    let now = listing::again(&known, &elements).and_then(|it| it.bounds);
                    if before.is_some() && before == now {
                        break;
                    }
                }
            };
            tokio::select! { () = still => {}, () = self.perception.settle(at, true) => {} }
            elements = self.all_elements().await;
        }
        let Some(it) = listing::again(&known, &elements).filter(|it| it.enabled) else {
            acted.broken = true;
            return Err(format!(
                "Not done: \"{}\" is not there any more, or cannot be used. Look at the new screen.",
                readable(&known.name)
            ));
        };
        let at = it.bounds.expect("only what has a place is found").center();
        // A banner or dialog may lie over it, which the text cannot tell.
        if let Ok(Some(there)) = timeout(Duration::from_millis(150), self.shared.platform.element_at(at)).await
            && listing::covers(&there, it)
        {
            acted.broken = true;
            return Err(format!(
                "Not done: \"{}\" is covered by something else there: {} \"{}\". Close or answer that first.",
                readable(&it.name),
                there.role.replace('_', " "),
                readable(&there.name)
            ));
        }
        let holds = it.state.as_deref().is_some_and(|state| state != "empty");
        let replaces = text.is_some()
            && holds
            && matches!(it.role.as_str(), "text_field" | "search_field" | "spin_button" | "text_area");
        let button = if right { MouseButton::Right } else { MouseButton::Left };
        let mut actions = vec![Action::Click { at, button, count, modifiers: vec![] }];
        // From one field to the next, Tab is the way that no list of suggestions can block.
        if text.is_some() && matches!(acted.inputs.last(), Some(Action::Type { text }) if !text.ends_with(['\n', '\t']))
        {
            let screens = self.perception.screens(1).await.map_err(|_| {
                acted.broken = true;
                "Not done: the screen cannot be seen.".to_string()
            })?;
            let tab = Action::Keypress { keys: vec!["tab".into()] };
            acted.input_at = None;
            self.step(
                Step::Act { action: tab, why: Some("to the next field".into()), risk: None },
                &screens,
                halt,
                acted,
            )
            .await?;
            if self.is_in(it, Duration::from_millis(220)).await {
                actions.clear();
            }
        }
        if replaces {
            actions.push(Action::Keypress { keys: vec!["mod".into(), "a".into()] });
        }
        actions.extend(text.clone().map(|text| Action::Type { text }));
        let screens = self.perception.screens(1).await.map_err(|_| {
            acted.broken = true;
            "Not done: the screen cannot be seen.".to_string()
        })?;
        let why = why.or_else(|| Some(on_one_line(&format!("{} {}", known.role.replace('_', " "), known.name), 80)));
        let mut done = String::new();
        // It has just been found where it is now, so nothing has to come to rest first.
        acted.input_at = None;
        let it = it.clone();
        for action in actions {
            let clicks = matches!(action, Action::Click { .. });
            done = self.step(Step::Act { action, why: why.clone(), risk }, &screens, halt, acted).await?;
            // Typing at once would still go into the field before.
            if clicks && text.is_some() && !self.has_keyboard(&it).await {
                // A list of suggestions for the field before lies over this one and takes the click. Escape closes it.
                let screens = self.perception.screens(1).await.map_err(|_| {
                    acted.broken = true;
                    "Not done: the screen cannot be seen.".to_string()
                })?;
                let escape = Action::Keypress { keys: vec!["escape".into()] };
                acted.input_at = None;
                self.step(Step::Act { action: escape, why: why.clone(), risk: None }, &screens, halt, acted).await?;
                sleep(Duration::from_millis(120)).await;
                let now = self.all_elements().await;
                let at = listing::again(&it, &now).and_then(|it| it.bounds).map_or(at, |b| b.center());
                let screens = self.perception.screens(1).await.map_err(|_| {
                    acted.broken = true;
                    "Not done: the screen cannot be seen.".to_string()
                })?;
                let action = Action::Click { at, button, count: 1, modifiers: vec![] };
                acted.input_at = None;
                self.step(Step::Act { action, why: why.clone(), risk }, &screens, halt, acted).await?;
                if !self.has_keyboard(&it).await {
                    acted.broken = true;
                    return Err(format!(
                        "Nothing was typed: \"{}\" does not take the keyboard. Something may lie over it.",
                        readable(&it.name)
                    ));
                }
            }
        }
        if let Some(text) =
            text.filter(|_| matches!(it.role.as_str(), "text_field" | "search_field") && !it.name.trim().is_empty())
            && let Some(holds) = self.holds_else(&it, &text).await
        {
            acted.broken = true;
            return Err(format!(
                "Typed, but \"{}\" now holds {}. Put that right first.",
                readable(&it.name),
                on_one_line(&holds, 120)
            ));
        }
        Ok(done)
    }

    /// The wheel and the hand, over controls of the listing.
    async fn on_places(&self, step: Step, halt: &CancellationToken, acted: &mut Acted) -> Result<String, String> {
        if acted.moved {
            acted.broken = true;
            return Err("Not done: you are somewhere else now. Look at the new screen first.".into());
        }
        if let Some(at) = acted.input_at {
            self.perception.settle(at, true).await;
        }
        self.watch();
        let elements = self.all_elements().await;
        let place = |n: usize| {
            let known = n.checked_sub(1).and_then(|n| self.listed.lock().unwrap().0.get(n).cloned());
            let now = known.and_then(|known| listing::again(&known, &elements).and_then(|it| it.bounds));
            now.map(|b| b.center())
                .ok_or_else(|| format!("There is no control {n} on the screen now. Look at the new text."))
        };
        let (action, risk) = match step {
            Step::Wheel { n: Some(n), dx, dy } => match place(n) {
                Ok(at) => (Action::Scroll { at, dx, dy }, None),
                Err(error) => {
                    acted.broken = true;
                    return Err(error);
                }
            },
            Step::Wheel { n: None, dx, dy } => {
                let window = self.shared.platform.active_window().await.and_then(|window| window.bounds);
                let all = self.shared.platform.displays().await.unwrap_or_default();
                let area = window
                    .filter(|bounds| all.iter().any(|display| display.bounds.contains(bounds.center())))
                    .or_else(|| all.first().map(|display| display.bounds));
                let Some(area) = area else {
                    acted.broken = true;
                    return Err("There is no display.".into());
                };
                (Action::Scroll { at: area.center(), dx, dy }, None)
            }
            Step::Carry { from, to, risk } => match (place(from), place(to)) {
                (Ok(from), Ok(to)) => (Action::Drag { from, to }, risk),
                (Err(error), _) | (_, Err(error)) => {
                    acted.broken = true;
                    return Err(error);
                }
            },
            _ => unreachable!("only for these"),
        };
        let screens = self.perception.screens(1).await.map_err(|_| {
            acted.broken = true;
            "Not done: the screen cannot be seen.".to_string()
        })?;
        acted.input_at = None;
        self.step(Step::Act { action, why: None, risk }, &screens, halt, acted).await
    }

    async fn show(&self, screens: &[Screen], after: bool, listing: Option<Listing>) -> Vec<Part> {
        let window = timeout(Duration::from_millis(150), self.shared.platform.active_window()).await.ok().flatten();
        // Even the title of an excluded application stays here.
        let excluded = &self.shared.config().privacy.excluded_apps;
        let window = window.filter(|w| !safety::is_excluded(w, excluded)).map_or(String::new(), |w| {
            format!(" Active window: \"{}\" of \"{}\".", readable(&w.title), readable(safety::app(&w)))
        });
        let when = if after { "after your last reply" } else { "now" };
        let inside = self.shared.inside();
        let mut parts = Vec::new();
        if let Some(app) = &inside {
            let notes = timeout(Duration::from_millis(300), self.shared.platform.app_notes()).await.ok().flatten();
            let notes = notes.map_or(String::new(), |notes| format!(" {notes}"));
            let app = readable(app);
            if let Some(EncodedImage { width, height, data, .. }) = screens.first().map(|screen| screen.image.clone()) {
                self.shared.events.emit(Event::InsidePicture { picture: Picture { width, height, jpeg: data } });
            }
            if let Some(Listing { text, controls, needs_picture }) = listing {
                let asked = self.picture.swap(false, Ordering::Relaxed) || needs_picture;
                let mut listed = self.listed.lock().unwrap();
                let same = listed.1 == text;
                *listed = (controls, text.clone());
                let body = if same && !asked {
                    "It has not changed since the last time. The numbers are the same.".into()
                } else {
                    text
                };
                parts.push(Part::Text(format!(
                    "{} {when}, inside \"{app}\". You see only this application.{notes}]\n{body}",
                    listing::HEAD
                )));
                if !asked {
                    return parts;
                }
            } else {
                *self.listed.lock().unwrap() = Default::default();
                parts.push(Part::Text(format!("[Inside \"{app}\" {when}. You see only this application.{notes}]")));
            }
        } else {
            let busy = if self.shared.may_work_inside() && self.shared.user_is_busy() {
                " The user is using the computer right now."
            } else {
                ""
            };
            if let Some(Listing { text, controls, needs_picture }) = listing {
                let asked = self.picture.swap(false, Ordering::Relaxed) || needs_picture;
                let mut listed = self.listed.lock().unwrap();
                let same = listed.1 == text;
                *listed = (controls, text.clone());
                let body = if same && !asked {
                    "It has not changed since the last time. The numbers are the same.".into()
                } else {
                    text
                };
                parts.push(Part::Text(format!("{} {when}.{window}{busy}]\n{body}", listing::HEAD)));
                if !asked {
                    return parts;
                }
            } else {
                *self.listed.lock().unwrap() = Default::default();
                parts.push(Part::Text(format!("[The screen {when}.{window}{busy}]")));
            }
        }
        for (n, screen) in screens.iter().enumerate() {
            if screens.len() > 1 {
                let main = if screen.display.primary { ", the main one" } else { "" };
                parts.push(Part::Text(format!("[Display {}{main}]", n + 1)));
            }
            parts.push(Part::Image(screen.image.clone()));
        }
        parts
    }

    fn asked(&self, model: &ModelRef, vision: &dyn VisionModel, displays: usize, known: &Known) -> Asked {
        let config = self.shared.config();
        let capabilities = self.shared.platform.capabilities();
        let space = model.coordinates.unwrap_or_else(|| vision.coordinate_space());
        let inside_apps = self.shared.may_work_inside();
        let displays = if inside_apps {
            let most = &self.shared.inside.most_displays;
            most.fetch_max(displays, Ordering::Relaxed).max(displays)
        } else {
            displays
        };
        let parts = PromptParts {
            desktop: &capabilities.desktop,
            browser: known.browser.as_deref(),
            instructions: &config.general.custom_instructions,
            memory: config.memory.enabled.then_some(known.memory.as_slice()),
            overlays: capabilities.overlays,
            notices_clicks: capabilities.notices_clicks,
            long: config.control.long_tasks,
            inside_apps,
        };
        if config.lab.text_first {
            let tools = brief::specs(
                space,
                displays,
                config.memory.enabled,
                config.control.long_tasks,
                inside_apps,
                capabilities.overlays,
            );
            return Asked { space, system: brief::prompt(&parts), tools };
        }
        let mut tools = tools::specs(space, displays, config.memory.enabled, config.control.long_tasks, inside_apps);
        if !capabilities.overlays {
            tools.retain(|t| !["highlight", "arrow", "note", "clear_overlays"].contains(&t.name.as_str()));
        }
        let system = tools::prompt(&parts);
        Asked { space, system, tools }
    }

    /// Hands every call over as soon as it is complete.
    async fn read(
        &self,
        model: &dyn VisionModel,
        request: ModelRequest,
        calls: mpsc::UnboundedSender<ToolCall>,
        halt: &CancellationToken,
    ) -> Reply {
        let mut reply = Reply::default();
        let begun = Instant::now();
        let mut message = None;
        let result = tokio::select! {
            biased;
            () = halt.cancelled() => Ok(()),
            result = self.receive(model, request, calls, halt, &mut reply, &mut message) => result,
        };
        if let Err(error) = result {
            // Steps that are still queued belong to a plan we no longer hear about.
            self.suspend();
            halt.cancel();
            reply.error = Some(error);
        }
        if let Some(id) = message {
            self.say(id, &reply.text, true);
        }
        reply.took = begun.elapsed();
        reply
    }

    async fn receive(
        &self,
        model: &dyn VisionModel,
        request: ModelRequest,
        calls: mpsc::UnboundedSender<ToolCall>,
        halt: &CancellationToken,
        reply: &mut Reply,
        message: &mut Option<u64>,
    ) -> Result<(), ModelError> {
        let silent = || ModelError::Network("it stopped answering".into());
        // Until something arrives.
        reply.silent = true;
        let mut stream = timeout(SILENCE_LIMIT, model.stream(request, halt.clone())).await.map_err(|_| silent())??;
        loop {
            reply.silent = true;
            let next = timeout(SILENCE_LIMIT, stream.next()).await.map_err(|_| silent())?;
            reply.silent = false;
            reply.first.get_or_insert_with(Instant::now);
            match next {
                Some(event) => match event? {
                    ModelEvent::TextDelta(delta) => {
                        reply.text.push_str(&delta);
                        if !reply.text.trim().is_empty() {
                            self.say(*message.get_or_insert_with(|| self.shared.next_id()), &reply.text, false);
                        }
                    }
                    ModelEvent::ToolCall(call) => {
                        reply.calls.push(call.clone());
                        let _ = calls.send(call);
                    }
                    // Cumulative, and sent before the calls it covers.
                    ModelEvent::ProviderState(state) => reply.state = Some(state),
                    ModelEvent::Usage(usage) => reply.usage = usage,
                    ModelEvent::Done => {
                        reply.complete = true;
                        return Ok(());
                    }
                },
                None => return Err(ModelError::Network("the answer ended early".into())),
            }
        }
    }

    fn say(&self, id: u64, text: &str, done: bool) {
        self.shared.events.emit(Event::Message { id, speaker: Speaker::Agent, text: text.into(), done });
    }

    /// Answers every call, whether or not it was carried out.
    async fn act_on(
        &self,
        mut calls: mpsc::UnboundedReceiver<ToolCall>,
        screens: &[Screen],
        space: CoordinateSpace,
        halt: &CancellationToken,
    ) -> Acted {
        let mut acted = Acted::default();
        while let Some(call) = self.next_call(&mut calls, &acted).await {
            let result = if self.cancel.is_cancelled() {
                Err("Not done: cancelled by the user.".to_string())
            } else if halt.is_cancelled() {
                Err("Not done: the connection to the model was lost.".into())
            } else if acted.end.is_some() {
                Err("Not done: the task had already ended.".into())
            } else if acted.broken {
                Err("Not done, because an earlier step of this reply was not. Look at the screen first.".into())
            } else {
                match tools::parse(&call, screens, space) {
                    Ok(step @ Step::Item { .. }) => self.on_item(step, halt, &mut acted).await,
                    Ok(step @ (Step::Wheel { .. } | Step::Carry { .. })) => {
                        self.on_places(step, halt, &mut acted).await
                    }
                    Ok(step) => self.step(step, screens, halt, &mut acted).await,
                    Err(error) => {
                        acted.broken = true;
                        Err(error)
                    }
                }
            };
            let is_error = result.is_err();
            let (Ok(text) | Err(text)) = result;
            acted.results.push(ToolResult { call_id: call.id, name: call.name, text, is_error });
        }
        acted
    }

    /// Looks away once the last input has had its effect, if the model is still writing.
    async fn next_call(&self, calls: &mut mpsc::UnboundedReceiver<ToolCall>, acted: &Acted) -> Option<ToolCall> {
        let effect = async {
            if let Some(since) = acted.input_at {
                self.perception.settle(since, true).await;
            }
        };
        tokio::select! {
            biased;
            call = calls.recv() => return call,
            () = effect => self.look_away(),
        }
        calls.recv().await
    }

    async fn step(
        &self,
        step: Step,
        screens: &[Screen],
        halt: &CancellationToken,
        acted: &mut Acted,
    ) -> Result<String, String> {
        let still_right = matches!(step, Step::WorkInside(_) | Step::WholeScreen | Step::Memory(_) | Step::WriteDown)
            || matches!(step, Step::Act { action: Action::OpenApp { .. } | Action::Wait { .. }, .. });
        if acted.moved && !still_right {
            return Err("Not done: you are somewhere else now. Look at the new screenshot first.".into());
        }
        // Those of the place it has left are no longer there to be looked at.
        let screens = if acted.moved { &[] } else { screens };
        let (action, why, declared) = match step {
            Step::Act { action, why, risk } => (action, why, risk),
            Step::WorkInside(app) => return self.work_inside(app, acted).await,
            Step::WholeScreen => return self.leave_app(acted).await,
            Step::Ask(question) => {
                acted.end = Some(End::Asked(question));
                return Ok("The user has been asked. Their answer comes next.".into());
            }
            Step::Memory(proposal) => return self.change_memory(proposal, halt).await,
            Step::WriteDown => return Ok("Written down.".into()),
            Step::Look => {
                self.picture.store(true, Ordering::Relaxed);
                return Ok("The screenshot comes with the next message.".into());
            }
            Step::Item { .. } | Step::Wheel { .. } | Step::Carry { .. } => unreachable!("handled before step"),
            Step::Finish { .. } if !acted.inputs.is_empty() || acted.moved => {
                return Err("Not yet: look at the screen after your last action first, then finish.".into());
            }
            // Once. After that it has either gone on or knows why it cannot.
            Step::Finish { left: Some(left), .. } if !self.sent_on.swap(true, Ordering::Relaxed) => {
                return Err(format!(
                    "Not finished: you say this is left: {left}. Go on with it now. If it cannot be done, call finish again \
                     and say why in the summary."
                ));
            }
            Step::Finish { summary, answer, note, left } => {
                let answer = answer.map(|answer| easy_to_read(&answer));
                let note = note.or_else(|| left.is_some().then(|| summary.clone()));
                acted.end = Some(End::Finished { summary, note, answer, usage: Usage::default() });
                return Ok("The task has ended.".into());
            }
        };
        let id = self.shared.next_id();
        let summary = summary(&action, why.as_deref());
        self.shared.events.emit(Event::ActionStarted { id, action: action.clone(), summary: summary.clone() });
        self.report(Report::Progress(summary));
        if action.is_input() {
            acted.inputs.push(action.clone());
            self.sent_on.store(false, Ordering::Relaxed);
        }
        let is_input = action.is_input();
        let (outcome, detail) = self.carry_out(action, why.as_deref(), declared, screens, halt, acted).await;
        if is_input {
            acted.input_at = Some(Instant::now());
        }
        acted.broken |= outcome != ActionOutcome::Done;
        self.shared.events.emit(Event::ActionFinished { id, outcome: outcome.clone() });
        match outcome {
            ActionOutcome::Done => Ok(detail),
            ActionOutcome::Failed { message } => {
                Err(format!("Failed: {}", if detail.is_empty() { message } else { detail }))
            }
            ActionOutcome::Refused { message } => {
                Err(format!("Refused: {}", if detail.is_empty() { message } else { detail }))
            }
            ActionOutcome::Cancelled => {
                let lost = halt.is_cancelled() && !self.cancel.is_cancelled();
                let why =
                    if lost { "Interrupted: the connection to the model was lost" } else { "Cancelled by the user" };
                Err(format!("{why}. It may have been carried out in part. {detail}").trim_end().to_string())
            }
        }
    }

    async fn work_inside(&self, app: String, acted: &mut Acted) -> Result<String, String> {
        if !self.shared.may_work_inside() {
            return Err("That is not possible here. Use the whole screen.".into());
        }
        if let Some(reason) = safety::closed_to_us(&app, &self.shared.config().privacy.excluded_apps) {
            acted.broken = true;
            return Err(format!("Refused: {reason}"));
        }
        self.look_away();
        let go = async {
            self.perception.rest().await;
            self.shared.work_inside(app.clone(), self.cancel.clone()).await
        };
        let done = tokio::select! {
            biased;
            () = self.cancel.cancelled() => return Err("Cancelled by the user.".into()),
            done = go => done,
        };
        self.has_changed_place(acted);
        match done {
            Ok(name) => Ok(format!("You are inside {} now.", readable(&name))),
            Err(error) => {
                acted.broken = true;
                Err(format!("Failed: {error}. You are on the whole screen. Do it there, as you always can."))
            }
        }
    }

    async fn leave_app(&self, acted: &mut Acted) -> Result<String, String> {
        if self.shared.inside().is_none() {
            return Ok("You are there already.".into());
        }
        self.look_away();
        let go = async {
            self.perception.rest().await;
            self.shared.leave_app().await;
        };
        tokio::select! {
            biased;
            () = self.cancel.cancelled() => return Err("Cancelled by the user.".into()),
            () = go => {}
        }
        self.has_changed_place(acted);
        Ok("You have the whole screen now.".into())
    }

    fn has_changed_place(&self, acted: &mut Acted) {
        self.shared.change_overlays(Vec::clear);
        *self.moved.lock().unwrap() = None;
        *self.listed.lock().unwrap() = Default::default();
        self.picture.store(false, Ordering::Relaxed);
        (acted.moved, acted.input_at) = (true, Some(Instant::now()));
    }

    /// Before its first step on the whole screen. While the user is using the computer, the agent leaves it
    /// alone and hears about it, because it may still go into an application.
    fn is_welcome(&self) -> Result<(), ActionOutcome> {
        let (shared, touched) = (&self.shared, &self.shared.inside.touched);
        let is_shared =
            shared.may_work_inside() && shared.inside().is_none() && !shared.platform.capabilities().own_keyboard;
        if !is_shared || touched.load(Ordering::SeqCst) {
            return Ok(());
        }
        if !shared.user_is_busy() {
            touched.store(true, Ordering::SeqCst);
            return Ok(());
        }
        if !shared.inside.told_busy.swap(true, Ordering::SeqCst) {
            let message = "The user is using the computer right now, so nothing was done. If the task can be done inside one \
                           application, use work_inside. If it needs the whole screen, do this step again: FreeSky then \
                           waits until they pause.";
            return Err(ActionOutcome::Failed { message: message.into() });
        }
        if let Some(closure) = shared.gate.take_over() {
            shared.tell(Msg::TakenOver { closure, may_resume: true });
        }
        Err(ActionOutcome::Cancelled)
    }

    async fn carry_out(
        &self,
        action: Action,
        why: Option<&str>,
        declared: Option<Risk>,
        screens: &[Screen],
        halt: &CancellationToken,
        acted: &mut Acted,
    ) -> (ActionOutcome, String) {
        let displays: Vec<_> = screens.iter().map(|s| s.display.clone()).collect();
        if let Err(message) = executor::validate(&action, &displays) {
            return (ActionOutcome::Failed { message }, String::new());
        }
        let done = |text: &str| (ActionOutcome::Done, text.to_string());
        let shape = match &action {
            Action::Highlight { bounds, label } => {
                Some(OverlayShape::Highlight { bounds: *bounds, label: label.clone() })
            }
            Action::Arrow { from, to, label } => {
                Some(OverlayShape::Arrow { from: *from, to: *to, label: label.clone() })
            }
            Action::Annotate { at, text } => Some(OverlayShape::Note { at: *at, text: text.clone() }),
            Action::ClearOverlays => {
                self.shared.change_overlays(Vec::clear);
                return done("Cleared.");
            }
            _ => None,
        };
        if self.shared.inside().is_some() && (shape.is_some() || matches!(action, Action::OpenApp { .. })) {
            let message = "Not while you are inside one application. Call whole_screen first, or work_inside to go into \
                           another application.";
            return (ActionOutcome::Failed { message: message.into() }, String::new());
        }
        if let Some(shape) = shape {
            if !self.shared.platform.capabilities().overlays {
                let message = "Drawing on the screen is not possible on this desktop.".into();
                return (ActionOutcome::Failed { message }, String::new());
            }
            self.shared.draw(shape);
            return done("Shown to the user.");
        }

        if !action.is_input() {
            self.look_away();
            return (self.perform(action, screens, acted).await, "Done.".into());
        }
        if let Err(outcome) = self.is_welcome() {
            return (outcome, String::new());
        }
        // It pointed at something on a screen that is about to change.
        self.shared.change_overlays(Vec::clear);
        // Only a picture of now tells whether the place is still the same.
        if let Err(outcome) = self.sees(screens).await {
            return (outcome, String::new());
        }
        let action = match self.follow(action, screens, acted).await {
            Ok(action) => action,
            Err(at) => {
                *self.moved.lock().unwrap() = Some(at);
                let message = "Something else is at that place by now than in your screenshot, so nothing was done. \
                               Look at the new screenshot first.";
                return (ActionOutcome::Failed { message: message.into() }, String::new());
            }
        };
        let seen = match self.judge(&action, why, declared, None, halt).await {
            Ok(seen) => seen,
            Err(verdict) => return verdict.outcome(acted),
        };
        let detail = seen.target.as_ref().map_or("Done.".into(), |name| format!("Done, on {name}."));
        // A Tab or Enter inside a text moves on, so what follows is judged where it will land.
        let pieces = pieces(action);
        let (mut place, mut risk) = (seen.now.clone(), seen.risk);
        for (n, piece) in pieces.iter().enumerate() {
            let so_far = |(outcome, to_model): (ActionOutcome, String)| {
                let to_model = match &outcome {
                    ActionOutcome::Refused { message } | ActionOutcome::Failed { message } if to_model.is_empty() => {
                        message.clone()
                    }
                    _ => to_model,
                };
                (outcome, format!("{to_model} {}", progress(&pieces[..n])))
            };
            if n > 0 {
                if !self.focus_followed(&pieces[n - 1], &place).await {
                    let message = "It is not clear where the text would go after the Tab.".to_string();
                    let to_model = format!("{message} Look at the screen, click the next field and go on from there.");
                    return so_far((ActionOutcome::Failed { message }, to_model));
                }
                match self.judge(piece, None, None, Some(&seen), halt).await {
                    Ok(seen) => (place, risk) = (seen.now, seen.risk),
                    Err(verdict) => return so_far(verdict.outcome(acted)),
                }
            }
            // The picture of how it was before tells what the input has changed.
            let outcome = match self.sees(screens).await {
                Ok(()) => self.perform(piece.clone(), screens, acted).await,
                Err(outcome) => outcome,
            };
            if outcome != ActionOutcome::Done {
                return if n > 0 { so_far((outcome, String::new())) } else { (outcome, String::new()) };
            }
            if risk != Risk::Credential {
                self.note_typing(piece, &place);
            }
        }
        (ActionOutcome::Done, detail)
    }

    /// The same click or drag on what the model saw there, which may have moved a little since. The
    /// error is the end where it is no longer to be found.
    async fn follow(&self, mut action: Action, screens: &[Screen], acted: &Acted) -> Result<Action, Point> {
        /// A place in a new picture is never given to the pixel.
        const NEAR: f64 = 40.0;
        let ends = match &mut action {
            Action::Click { at, .. } => vec![at],
            Action::Drag { from, to } => vec![from, to],
            _ => return Ok(action),
        };
        // What an earlier step of this reply did has to show first.
        if let Some(since) = acted.input_at {
            tokio::select! {
                biased;
                () = self.cancel.cancelled() => return Ok(action),
                () = self.perception.settle(since, true) => {}
            }
        }
        for at in ends {
            if self.moved.lock().unwrap().take_if(|known| known.distance(*at) <= NEAR).is_some() {
                continue;
            }
            let Some(screen) = screens.iter().find(|screen| screen.display.bounds.contains(*at)) else { continue };
            match self.perception.whereabouts(screen, *at) {
                Whereabouts::Same => {}
                Whereabouts::Moved(to) => *at = to,
                Whereabouts::Gone => return Err(*at),
            }
        }
        Ok(action)
    }

    async fn perform(&self, action: Action, screens: &[Screen], acted: &Acted) -> ActionOutcome {
        let Access::Open(ticket) = *self.access.lock().unwrap() else { return ActionOutcome::Cancelled };
        let pointer = screens.iter().find_map(|s| s.frame.cursor).filter(|_| acted.inputs.len() <= 1);
        let speed = self.shared.config().control.action_speed;
        self.shared.executor.perform(ticket, action, speed, pointer).await
    }

    /// Waits until the focus has moved, so that what is typed next is judged by the right
    /// field. `false` if a Tab should have moved it and nothing shows that it did.
    async fn focus_followed(&self, key: &Action, before: &Situation) -> bool {
        let Some(field) = &before.focused else {
            // Nobody can tell, and typing it in two steps would be no better.
            sleep(FOCUS_POLL).await;
            return true;
        };
        // In a longer text a Tab usually stays in it.
        let moves =
            !["terminal", "text_area", "document", "editor", "list_item", "table_cell"].contains(&field.role.as_str());
        let tab = matches!(key, Action::Keypress { keys } if keys == &["tab"]);
        if !tab && !moves {
            return true;
        }
        let limit = if tab && moves { FOCUS_LIMIT } else { FOCUS_LIMIT / 3 };
        let begun = Instant::now();
        while begun.elapsed() < limit {
            sleep(FOCUS_POLL).await;
            let now = self.shared.situation(None, None).await;
            let same = |e: &Element| (&e.role, &e.name, e.bounds) == (&field.role, &field.name, field.bounds);
            if now.focused.as_ref().is_some_and(|e| !same(e)) {
                return true;
            }
        }
        !(tab && moves)
    }

    /// Decides whether an action may happen, asking the user if the policy says so.
    /// `covered` is what the user has already seen of it.
    async fn judge(
        &self,
        action: &Action,
        why: Option<&str>,
        declared: Option<Risk>,
        covered: Option<&Seen>,
        halt: &CancellationToken,
    ) -> Result<Seen, Verdict> {
        let (from, to) = points(action);
        let on = self.shared.inside();
        let now = self.shared.situation(from, to).await;
        self.permitted(action, &now)?;
        let config = self.shared.config();
        let own = safety::assess(action, why, &now);
        let (risk, decision) = safety::decide(&config.safety, own, declared);
        let named = |e: &Element| label(e).map(|name| format!("{} {name}", e.role.replace('_', " ")));
        let target = now.target.as_ref().and_then(named);
        let seen = |asked, now: Situation| {
            // Only what is carried out changes the line.
            if safety::pastes(action, &now) {
                let place = now.drop_under.as_ref().or(now.window.as_ref());
                self.shared.executor.line_is_unseen(place.map(|w| w.app_id.clone()).unwrap_or_default());
            }
            Ok(Seen { target: target.clone(), risk, asked, unseen_command: own.unseen_command, now })
        };
        match decision {
            Decision::Allow => return seen(false, now),
            Decision::Deny => {
                return Err(Verdict::Refused {
                    to_user: format!("{} Your safety settings do not allow it.", consequence(risk)),
                    to_model: format!(
                        "{} The user's settings do not allow this. Do not look for a way around it; tell the user, who can do \
                         it themselves.",
                        consequence(risk)
                    ),
                });
            }
            Decision::Confirm | Decision::Automatic => {}
        }
        if covered.is_some_and(|seen| seen.covers(risk, own.unseen_command, &now)) {
            return seen(true, now);
        }
        let what = {
            let talk = self.talk.lock().unwrap();
            let typed = talk.typed_there(app_id(&now), now.focused.as_ref());
            question(action, risk, &now, typed, on.is_some())
        };
        // Only something that can be told apart may be asked about just once.
        let typing = matches!(action, Action::Type { .. } | Action::Keypress { .. });
        let known = if typing {
            now.focused.as_ref().and_then(label).is_some() && !own.unseen_command
        } else {
            target.is_some()
        };
        let key = known.then(|| format!("{what}{:?}", title(&now)));
        if key.as_ref().is_some_and(|key| self.use_grant(key, risk)) {
            return seen(true, now);
        }
        let mut message = what.clone();
        if own.unseen_command {
            message.push_str(
                "\nFreeSky has not seen the whole command: part of it was pasted, recalled or filled in by the shell.",
            );
        }
        if own.unknown_target {
            message.push_str("\nFreeSky cannot read the name of the button.");
        } else if !own.unseen_command || risk >= Risk::Communicate {
            message.push_str(&format!("\n{}", consequence(risk)));
        }
        if let Some(why) = why {
            message.push_str(&format!("\nThe agent says: {}", on_one_line(why, 200)));
        }
        // Neither the check nor the user needs a picture for the answer.
        self.look_away();
        // Nobody can tell what a command does that nobody has seen.
        let spared = decision == Decision::Automatic
            && !own.unseen_command
            && self.is_asked_for(&what, risk, &now, why, halt).await?;
        if !spared {
            self.confirm(message.clone(), risk, halt).await?;
            // "Are you sure?" comes next, and that is the same step.
            self.talk.lock().unwrap().approved(&message);
        }
        self.watch();
        // The screen went on living while the user was deciding, and our own window has to
        // give the keyboard back first.
        let answered = Instant::now();
        if self.shared.inside() != on {
            return Err(Verdict::Moved);
        }
        loop {
            let after = self.shared.situation(from, to).await;
            if self.permitted(action, &after).is_ok() && same_place(action, &now, &after) {
                return seen(true, after);
            }
            if answered.elapsed() >= RETURN_LIMIT || halt.is_cancelled() {
                *self.grant.lock().unwrap() = key.map(|key| (key, risk, Instant::now()));
                return Err(Verdict::Moved);
            }
            sleep(FOCUS_POLL).await;
        }
    }

    /// Whether the user's own words ask for this already.
    async fn is_asked_for(
        &self,
        what: &str,
        risk: Risk,
        now: &Situation,
        why: Option<&str>,
        halt: &CancellationToken,
    ) -> Result<bool, Verdict> {
        let window = now.window.as_ref().map_or("", |w| &w.title);
        let question = self.talk.lock().unwrap().question(what, risk, window, why);
        let answer = self.ask_aside(consent::RULES, question, halt).await?;
        Ok(answer.is_some_and(|answer| consent::says_go(&answer)))
    }

    /// Puts a question to the same model, which it answers without having seen the screen. `None` if no
    /// answer comes.
    async fn ask_aside(
        &self,
        rules: &str,
        question: String,
        halt: &CancellationToken,
    ) -> Result<Option<String>, Verdict> {
        let mut usage = Usage::default();
        let config = self.shared.config();
        let answer = async {
            let model = self.shared.vision_model(&config.agent).await.ok()?;
            consent::answer(model.as_ref(), rules, question, halt.child_token(), &mut usage).await
        };
        let answer = tokio::select! {
            biased;
            () = halt.cancelled() => Err(Verdict::Interrupted),
            answer = answer => Ok(answer),
        };
        add(&mut self.checked.lock().unwrap(), usage);
        answer
    }

    /// The agent has read the screen, so it only proposes a change, see [`memory`].
    async fn change_memory(&self, proposal: Proposal, halt: &CancellationToken) -> Result<String, String> {
        const REFUSED: &str = "Nothing was changed. Do not try again. If the user has asked for it in so many words, say in \
                               the note that you could not do it, and that they can do it in the settings, under Memory. \
                               Otherwise do not mention it.";
        let store = &self.shared.store;
        let refuse = |why: &str| {
            self.not_kept.fetch_add(1, Ordering::Relaxed);
            Err(why.to_string())
        };
        if !self.shared.config().memory.enabled || self.not_kept.load(Ordering::Relaxed) >= memory::MOST_REFUSALS {
            return refuse(REFUSED);
        }
        let entries = store.memory();
        if matches!(&proposal, Proposal::Keep(note) if entries.iter().any(|entry| entry.text == *note)) {
            return Ok("It is kept already.".into());
        }
        let question = memory::question(&proposal, &self.talk.lock().unwrap(), &entries);
        let (rules, question) = match question {
            Ok(question) => question,
            Err(why) => return refuse(why),
        };
        // Nobody needs a picture for the answer.
        self.look_away();
        let Ok(answer) = self.ask_aside(rules, question, halt).await else {
            return Err("Nothing was changed: interrupted.".into());
        };
        let changed = match answer.and_then(|answer| memory::decided(proposal, &answer, &entries)) {
            Some(Change::Save(id, note)) => store.save_memory(id, &note, true),
            Some(Change::Remove(id)) => store.remove_memory(id),
            None => return refuse(REFUSED),
        };
        if let Err(why) = changed {
            return refuse(&format!("{why} {REFUSED}"));
        }
        self.shared.announce_memory(None);
        self.shared.events.measure(Measure::Remembered);
        Ok("Done. It counts from the next task on.".into())
    }

    fn note_typing(&self, piece: &Action, place: &Situation) {
        let text = match piece {
            Action::Type { text } => text.as_str(),
            Action::Keypress { keys } if keys.iter().any(|key| key == "enter") => "\n",
            _ => return,
        };
        self.talk.lock().unwrap().typed(app_id(place), place.focused.as_ref(), text);
    }

    fn permitted(&self, action: &Action, now: &Situation) -> Result<(), Verdict> {
        if let Some(reason) = safety::off_limits(action, now, &self.shared.config().privacy.excluded_apps) {
            let to_user = "It was meant for an application that FreeSky may not use.".into();
            return Err(Verdict::Refused { to_user, to_model: reason });
        }
        let executor = &self.shared.executor;
        let active = now.window.as_ref();
        let (from, to) = points(action);
        let hits = |at: Option<Point>, under: &Option<WindowInfo>| {
            at.is_some_and(|at| executor.in_own_window(at) || safety::hits_us(at, under.as_ref(), active))
        };
        if hits(from, &now.under) || hits(to, &now.drop_under) {
            return Err(Verdict::own_window(OWN_WINDOW));
        }
        // Something else can have the focus right behind our bar, such as the address field of a browser.
        let field = now.focused.as_ref().and_then(|e| e.bounds);
        let field_is_ours =
            !self.shared.platform.capabilities().own_keyboard && field.is_some_and(|bounds| executor.encloses(bounds));
        // Some desktops do not say where a window is, only whose it is.
        let window_is_ours =
            active.is_some_and(|w| safety::is_ours(w) || w.bounds.is_some_and(|b| executor.is_own_window(b)));
        if matches!(action, Action::Type { .. } | Action::Keypress { .. }) && (field_is_ours || window_is_ours) {
            let message =
                "The keyboard focus is in FreeSky's own window. Click where the text should go first, or use open_app.";
            return Err(Verdict::own_window(message));
        }
        Ok(())
    }

    fn use_grant(&self, key: &str, risk: Risk) -> bool {
        let grant = self.grant.lock().unwrap().take();
        grant.is_some_and(|(granted, up_to, at)| granted == key && risk <= up_to && at.elapsed() < GRANT_LIFETIME)
    }

    async fn confirm(&self, message: String, risk: Risk, halt: &CancellationToken) -> Result<(), Verdict> {
        let closure = {
            let mut access = self.access.lock().unwrap();
            let Access::Open(ticket) = *access else { return Err(Verdict::Interrupted) };
            let closure = self.shared.gate.ask(ticket).ok_or(Verdict::Interrupted)?;
            *access = Access::Closed(closure);
            closure
        };
        self.shared.executor.release();
        let (reply, answer) = oneshot::channel();
        self.report(Report::Confirm { message, risk, reply });
        let approved = tokio::select! {
            biased;
            () = halt.cancelled() => {
                self.report(Report::ConfirmationMoot);
                return Err(Verdict::Interrupted);
            }
            answer = answer => answer.map_err(|_| Verdict::Interrupted)?,
        };
        if !approved {
            return Err(Verdict::Rejected);
        }
        let ticket = self.shared.gate.reopen(closure).ok_or(Verdict::Interrupted)?;
        *self.access.lock().unwrap() = Access::Open(ticket);
        Ok(())
    }

    fn suspend(&self) {
        let mut access = self.access.lock().unwrap();
        if let Access::Open(ticket) = *access
            && let Some(closure) = self.shared.gate.suspend(ticket)
        {
            *access = Access::Closed(closure);
        }
    }

    /// `false` if the user closed the gate for a reason of their own.
    fn regain(&self) -> bool {
        let mut access = self.access.lock().unwrap();
        if let Access::Closed(closure) = *access {
            let Some(ticket) = self.shared.gate.reopen(closure) else { return false };
            *access = Access::Open(ticket);
        }
        true
    }
}

enum Verdict {
    Refused { to_user: String, to_model: String },
    Rejected,
    Moved,
    Interrupted,
}

/// An action that may happen, and what the user knows of it.
struct Seen {
    /// The name of the control it is aimed at.
    target: Option<String>,
    risk: Risk,
    asked: bool,
    unseen_command: bool,
    now: Situation,
}

impl Seen {
    /// Whether a yes to this was a yes to one of its pieces too: no worse, and in the same field.
    fn covers(&self, risk: Risk, unseen_command: bool, now: &Situation) -> bool {
        let place = |s: &Situation| {
            let field = s.focused.as_ref().map(|e| (e.role.clone(), e.name.clone()));
            (field, s.window.as_ref().map(|w| w.app_id.clone()))
        };
        self.asked && risk <= self.risk && (self.unseen_command || !unseen_command) && place(&self.now) == place(now)
    }
}

impl Verdict {
    /// What the user is told, and what the model is told if that is not the same.
    fn outcome(self, acted: &mut Acted) -> (ActionOutcome, String) {
        match self {
            Self::Refused { to_user, to_model } => (ActionOutcome::Refused { message: to_user }, to_model),
            Self::Rejected => {
                // The user will say what they want instead.
                acted.end = Some(End::Cancelled);
                let message = "You did not allow this step.".into();
                (ActionOutcome::Refused { message }, "The user looked at this step and said no.".into())
            }
            Self::Moved => {
                let message = "The user agreed, but the focus or the control changed meanwhile, so nothing was done. Look \
                               again and repeat the step if it is still right.";
                (ActionOutcome::Failed { message: message.into() }, String::new())
            }
            Self::Interrupted => (ActionOutcome::Cancelled, String::new()),
        }
    }

    fn own_window(to_model: &str) -> Self {
        let to_user = "It was aimed at FreeSky itself, which only you may use.".into();
        Self::Refused { to_user, to_model: to_model.into() }
    }
}

fn points(action: &Action) -> (Option<Point>, Option<Point>) {
    match action {
        Action::Move { to: at } | Action::Click { at, .. } | Action::Scroll { at, .. } => (Some(*at), None),
        Action::Drag { from, to } => (Some(*from), Some(*to)),
        _ => (None, None),
    }
}

/// Real bullets instead of hyphens, and room between items that take more than a line.
fn easy_to_read(answer: &str) -> String {
    let item =
        |line: &str| ["- ", "* ", "• "].iter().find_map(|sign| line.trim_start().strip_prefix(sign)).map(String::from);
    let roomy = answer.lines().filter_map(item).any(|text| text.chars().count() > 60);
    let mut lines: Vec<String> = Vec::new();
    let mut as_it_is = false;
    for line in answer.trim().lines() {
        let fence = line.trim_start().starts_with("```");
        as_it_is ^= fence;
        if as_it_is || fence {
            lines.push(line.into());
            continue;
        }
        let text = item(line);
        if text.is_some() && roomy && lines.last().is_some_and(|last| !last.is_empty()) {
            lines.push(String::new());
        }
        lines.push(text.map_or_else(|| line.trim_end().to_string(), |text| format!("• {}", text.trim())));
    }
    lines.join("\n")
}

/// A text with every Tab and Enter as a key of its own, and everything else as it is.
fn pieces(action: Action) -> Vec<Action> {
    let Action::Type { text } = &action else { return vec![action] };
    let mut pieces = Vec::new();
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    for part in text.split_inclusive(['\n', '\t']) {
        let words = part.trim_end_matches(['\n', '\t']);
        if !words.is_empty() {
            pieces.push(Action::Type { text: words.into() });
        }
        if words.len() < part.len() {
            let key = if part.ends_with('\t') { "tab" } else { "enter" };
            pieces.push(Action::Keypress { keys: vec![key.into()] });
        }
    }
    pieces
}

/// So that the model does not type the beginning again.
fn progress(done: &[Action]) -> String {
    let count = |piece: &Action| match piece {
        Action::Type { text } => text.chars().count(),
        _ => 1,
    };
    let count: usize = done.iter().map(count).sum();
    if count == 0 {
        String::new()
    } else {
        format!("The first {count} characters, counting Tab and Enter, have been typed.")
    }
}

fn same_place(action: &Action, before: &Situation, after: &Situation) -> bool {
    let element = |e: &Option<Element>| e.as_ref().map(|e| (e.role.clone(), e.name.clone()));
    let app = |s: &Situation| s.window.as_ref().map(|w| w.app_id.clone());
    let pointed = element(&before.target) == element(&after.target)
        && element(&before.drop_target) == element(&after.drop_target);
    match action {
        Action::Type { .. } | Action::Keypress { .. } => {
            app(before) == app(after)
                && title(before) == title(after)
                && element(&before.focused) == element(&after.focused)
        }
        _ => pointed,
    }
}

/// Without the unread count, which changes by itself: "(3) Ada".
fn title(now: &Situation) -> Option<String> {
    let title = &now.window.as_ref()?.title;
    Some(title.chars().filter(|c| !c.is_ascii_digit()).collect())
}

fn app_id(now: &Situation) -> &str {
    now.window.as_ref().map_or("", |w| &w.app_id)
}

fn label(element: &Element) -> Option<String> {
    Some(readable(&element.name)).filter(|name| !name.is_empty()).map(|name| format!("\"{name}\""))
}

/// `typed`: what we have written into the field with the focus and not sent yet.
fn question(action: &Action, risk: Risk, now: &Situation, typed: Option<&str>, inside: bool) -> String {
    let place = now.window.as_ref().map_or(String::new(), |w| format!(" in {}", readable(safety::app(w))));
    let named = |e: &Option<Element>| e.as_ref().and_then(label);
    let target = named(&now.target);
    let into = |word: &str| named(&now.focused).map_or(String::new(), |field| format!(" {word} {field}"));
    let quoted = |text: &str| format!("\"{}\"", shortened(&as_typed(text), 400));
    let line = now.line.text.trim();
    // Enter on a button presses it, and in a shell it runs something.
    let sends = risk == Risk::Communicate && line.is_empty() && now.focused.as_ref().is_none_or(safety::is_field);
    let what = match action {
        // The secret itself does not belong in a dialog.
        Action::Type { .. } if risk == Risk::Credential => format!("type a secret{}", into("into")),
        Action::Type { text } if sends && !text.trim().is_empty() => {
            format!("send {}", quoted(&format!("{}{text}", typed.unwrap_or_default())))
        }
        Action::Type { text } => format!("type {}{}", quoted(text), into("into")),
        Action::Keypress { keys } if !line.is_empty() && keys.iter().any(|key| key == "enter") => {
            format!("run {}", quoted(line))
        }
        Action::Keypress { .. } if sends => match (typed, named(&now.focused)) {
            (Some(typed), _) => format!("send {}", quoted(typed)),
            (None, Some(field)) => format!("send what is written in {field}"),
            (None, None) => "send what is written there".into(),
        },
        Action::Keypress { keys } => format!("press {}{}", keys.join("+"), into("on")),
        Action::Click { .. } => target.map_or_else(|| in_a_word(risk).into(), |target| format!("click {target}")),
        Action::Drag { .. } => format!("drag {}", target.as_deref().unwrap_or("something")),
        other => summary(other, None),
    };
    // The user may not see what it is about.
    let behind = if inside { ", in the background" } else { "" };
    format!("FreeSky wants to {what}{place}{behind}.")
}

/// What a click does, where the control does not say it.
fn in_a_word(risk: Risk) -> &'static str {
    match risk {
        Risk::Observe | Risk::Navigate | Risk::Edit => "click something",
        Risk::Communicate => "send something",
        Risk::Agree => "agree to something",
        Risk::Delete => "delete something",
        Risk::Purchase => "buy something",
        Risk::Credential => "use a password or another secret",
        Risk::Security => "change a security setting",
        Risk::Privileged => "do something as an administrator",
    }
}

fn summary(action: &Action, why: Option<&str>) -> String {
    if let Some(why) = why {
        return shortened(why, 120);
    }
    match action {
        Action::Move { .. } => "Move the pointer".into(),
        Action::Click { count: 2, .. } => "Double-click".into(),
        Action::Click { .. } => "Click".into(),
        Action::Drag { .. } => "Drag".into(),
        Action::Scroll { .. } => "Scroll".into(),
        Action::Type { .. } => "Type text".into(),
        Action::Keypress { keys } => format!("Press {}", keys.join("+")),
        Action::Wait { .. } => "Wait".into(),
        Action::OpenApp { name } => format!("Open {name}"),
        Action::Highlight { .. } | Action::Arrow { .. } | Action::Annotate { .. } => "Point something out".into(),
        Action::ClearOverlays => "Clear the drawings".into(),
    }
}

fn shortened(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}… ({} characters in all)", &text[..end], text.chars().count()),
        None => text.into(),
    }
}

/// The same actions, give or take a few pixels.
fn alike(a: &[Action], b: &[Action]) -> bool {
    let near = |p: freesky_api::Point, q: freesky_api::Point| p.distance(q) <= 6.0;
    !a.is_empty()
        && a.len() == b.len()
        && a.iter().zip(b).all(|pair| match pair {
            (
                Action::Click { at: p, button: b1, count: c1, .. },
                Action::Click { at: q, button: b2, count: c2, .. },
            ) => near(*p, *q) && (b1, c1) == (b2, c2),
            (Action::Move { to: p }, Action::Move { to: q }) => near(*p, *q),
            (Action::Drag { from: a, to: b }, Action::Drag { from: c, to: d }) => near(*a, *c) && near(*b, *d),
            (Action::Scroll { at: p, dx, dy }, Action::Scroll { at: q, dx: x, dy: y }) => {
                near(*p, *q) && dx.signum() == x.signum() && dy.signum() == y.signum()
            }
            (a, b) => a == b,
        })
}

fn add(total: &mut Usage, more: Usage) {
    total.input_tokens += more.input_tokens;
    total.cached_input_tokens += more.cached_input_tokens;
    total.output_tokens += more.output_tokens;
}

#[cfg(test)]
mod tests {
    use super::easy_to_read;

    #[test]
    fn answers_are_easy_to_read() {
        assert_eq!(easy_to_read("News:\n- One\n* Two\n\nFrom a page \n"), "News:\n• One\n• Two\n\nFrom a page");
        let long = "x".repeat(70);
        assert_eq!(easy_to_read(&format!("News:\n- {long}\n- Two")), format!("News:\n\n• {long}\n\n• Two"));
        assert_eq!(easy_to_read("It is 5 - 3 = 2"), "It is 5 - 3 = 2");
        let code = "Run:\n```\n- a: 1  \n  - b\n```";
        assert_eq!(easy_to_read(&format!("{code}\n- One")), format!("{code}\n• One"), "Code stays as it is");
    }
}
