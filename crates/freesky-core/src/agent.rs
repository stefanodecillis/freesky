//! One run of the agent: look, ask the model, act while it is still answering, repeat.
//!
//! A correction, a takeover and a stop all end the run. What it did stays in the
//! [`History`], and the next run continues from there.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use freesky_api::{
    Action, Event, Risk,
    config::{Decision, ModelRef},
    model::{
        CoordinateSpace, ModelError, ModelEvent, ModelRequest, Part, ToolCall, ToolResult, ToolSpec, Usage, VisionModel,
    },
    platform::{APP_ID, Element},
    protocol::{ActionOutcome, OverlayShape, Speaker},
};
use futures_util::StreamExt;
use serde_json::Value;
use tokio::{
    sync::{mpsc, oneshot},
    time::{Instant, sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    Shared,
    executor::{self, OWN_WINDOW},
    gate::{Closure, Ticket},
    history::History,
    perception::{self, NoScreen, Perception, Screen},
    safety::{self, Situation},
    session::Msg,
    store::Trouble,
    tools::{self, PromptParts, Step},
    trouble,
};

const MAX_OUTPUT_TOKENS: u32 = 8192;
const MAX_RETRIES: u32 = 5;
const FIRST_BACKOFF: Duration = Duration::from_millis(500);
const LONGEST_BACKOFF: Duration = Duration::from_secs(30);
/// Thinking models can be silent for a long time, but not for this long.
const SILENCE_LIMIT: Duration = Duration::from_secs(90);
const STUCK_AFTER: u32 = 3;
const GRANT_LIFETIME: Duration = Duration::from_secs(60);

pub(crate) enum Start {
    Instruct(String),
    Resume,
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
    pub id: u64,
    pub history: Arc<tokio::sync::Mutex<History>>,
    pub perception: Arc<Perception>,
    pub cancel: CancellationToken,
    pub access: Mutex<Access>,
    /// Approved, but not carried out because the focus moved while the user answered.
    pub grant: Mutex<Option<(String, Risk, Instant)>>,
}

/// This run's claim on the desktop.
#[derive(Clone, Copy)]
pub(crate) enum Access {
    Open(Ticket),
    Closed(Closure),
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
}

#[derive(Default)]
struct Acted {
    results: Vec<ToolResult>,
    inputs: Vec<Action>,
    /// When the last of them had been carried out.
    input_at: Option<Instant>,
    /// A step failed, so those planned after it no longer make sense.
    broken: bool,
    end: Option<End>,
}

impl Run {
    pub async fn run(self, start: Start) {
        let end = self.work(start).await;
        self.report(Report::End(end));
    }

    fn report(&self, report: Report) {
        self.shared.tell(Msg::Run(self.id, report));
    }

    async fn work(&self, start: Start) -> End {
        // The previous run holds this until it has recorded how far it got.
        let mut history = self.history.lock().await;
        match start {
            Start::Instruct(text) => {
                (history.steps, history.usage) = (0, Usage::default());
                history.tell(format!("The user says: {text}"));
            }
            Start::Resume => history.tell(
                "[The user had control of the computer and may have changed something. Continue the task from what the screen \
                 shows now.]",
            ),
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
        let mut before: Option<(Vec<Screen>, Vec<Action>)> = None;
        // How often the last actions were done in a row while the screen stood still.
        let mut streak = 0;
        let mut failures = 0;
        let mut since = None;
        loop {
            if history.steps >= config.control.max_turns {
                return End::Asked(format!(
                    "I have taken {} steps and am not done yet. Should I go on?",
                    history.steps
                ));
            }
            let screens = tokio::select! {
                biased;
                () = self.cancel.cancelled() => return End::Cancelled,
                screens = self.look(since, model.max_image_edge()) => match screens {
                    Ok(screens) => screens,
                    Err(end) => return end,
                },
            };
            let mut now = self.show(&screens, since.is_some()).await;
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
            let asked = self.asked(&config.agent, model.as_ref(), screens.len());
            let request = ModelRequest {
                system: asked.system.clone(),
                tools: asked.tools.clone(),
                turns: history.request(&now),
                max_output_tokens: MAX_OUTPUT_TOKENS,
            };

            let halt = self.cancel.child_token();
            let (sender, calls) = mpsc::unbounded_channel();
            let (reply, acted) = tokio::join!(
                self.read(model.as_ref(), request, sender, &halt),
                self.act_on(calls, &screens, asked.space, &halt)
            );
            add(&mut history.usage, reply.usage);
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
            let error = match reply.error {
                None if answered && waiting => return End::Finished { summary: text, usage: history.usage },
                None if answered => None,
                None => Some(ModelError::Server("it gave an empty answer".into())),
                error => error,
            };
            if let Some(error) = error {
                self.suspend();
                failures += 1;
                if !error.is_transient() || failures > MAX_RETRIES {
                    let trouble = trouble(&error, &config.agent.provider);
                    return End::Failed { trouble, resumable: error.is_transient() };
                }
                let wait = match error {
                    ModelError::RateLimited { retry_after: Some(wait) } => wait,
                    _ => FIRST_BACKOFF * 2u32.pow(failures - 1),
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
            failures = 0;
            let same = unchanged && before.is_some_and(|(_, inputs)| alike(&inputs, &acted.inputs));
            streak = if same { streak + 1 } else { 1 };
            before = Some((screens, acted.inputs));
        }
    }

    async fn look(&self, since: Option<(Instant, bool)>, max_edge: u32) -> Result<Vec<Screen>, End> {
        let mut told = false;
        loop {
            if let Some((since, after_input)) = since {
                self.perception.settle(since, after_input).await;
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
                Err(NoScreen::Failed(error)) => {
                    let hint = "Check that FreeSky may record the screen, then open it again.";
                    let trouble = (format!("The screen cannot be seen: {error}."), Some(hint.into()));
                    return Err(End::Failed { trouble, resumable: false });
                }
            }
        }
    }

    async fn show(&self, screens: &[Screen], after: bool) -> Vec<Part> {
        let window = timeout(Duration::from_millis(150), self.shared.platform.active_window()).await.ok().flatten();
        // Even the title of an excluded application stays here.
        let excluded = &self.shared.config().privacy.excluded_apps;
        let window = window
            .filter(|w| !safety::is_excluded(w, excluded))
            .map_or(String::new(), |w| format!(" Active window: {:?} of {:?}.", w.title, safety::app(&w)));
        let when = if after { "after your last reply" } else { "now" };
        let mut parts = vec![Part::Text(format!("[The screen {when}.{window}]"))];
        for (n, screen) in screens.iter().enumerate() {
            if screens.len() > 1 {
                let main = if screen.display.primary { ", the main one" } else { "" };
                parts.push(Part::Text(format!("[Display {}{main}]", n + 1)));
            }
            parts.push(Part::Image(screen.image.clone()));
        }
        parts
    }

    fn asked(&self, model: &ModelRef, vision: &dyn VisionModel, displays: usize) -> Asked {
        let config = self.shared.config();
        let capabilities = self.shared.platform.capabilities();
        let space = model.coordinates.unwrap_or_else(|| vision.coordinate_space());
        let mut tools = tools::specs(space, displays, config.privacy.remember);
        if !capabilities.overlays {
            tools.retain(|t| !["highlight", "arrow", "note", "clear_overlays"].contains(&t.name.as_str()));
        }
        let notes = if config.privacy.remember { self.shared.store.notes() } else { vec![] };
        let system = tools::prompt(&PromptParts {
            desktop: &capabilities.desktop,
            instructions: &config.general.custom_instructions,
            notes: &notes,
            overlays: capabilities.overlays,
        });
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
        let silent = |_| ModelError::Network("it stopped answering".into());
        let mut stream = timeout(SILENCE_LIMIT, model.stream(request, halt.clone())).await.map_err(silent)??;
        loop {
            match timeout(SILENCE_LIMIT, stream.next()).await.map_err(silent)? {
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
                    ModelEvent::Done => return Ok(()),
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
        while let Some(call) = calls.recv().await {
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

    async fn step(
        &self,
        step: Step,
        screens: &[Screen],
        halt: &CancellationToken,
        acted: &mut Acted,
    ) -> Result<String, String> {
        let (action, why, declared) = match step {
            Step::Act { action, why, risk } => (action, why, risk),
            Step::Ask(question) => {
                acted.end = Some(End::Asked(question));
                return Ok("The user has been asked. Their answer comes next.".into());
            }
            Step::Remember(note) => {
                if !self.shared.config().privacy.remember {
                    return Err("The user has turned memory off.".into());
                }
                return self.shared.store.remember(&note).map(|()| "Remembered.".into());
            }
            Step::Finish(_) if !acted.inputs.is_empty() => {
                return Err("Not yet: look at the screen after your last action first, then finish.".into());
            }
            Step::Finish(summary) => {
                acted.end = Some(End::Finished { summary, usage: Usage::default() });
                return Ok("The task has ended.".into());
            }
        };
        let id = self.shared.next_id();
        let summary = summary(&action, why.as_deref());
        self.shared.events.emit(Event::ActionStarted { id, action: action.clone(), summary: summary.clone() });
        self.report(Report::Progress(summary));
        if action.is_input() {
            acted.inputs.push(action.clone());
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
            ActionOutcome::Failed { message } => Err(format!("Failed: {message}")),
            ActionOutcome::Refused { message } => {
                Err(format!("Refused: {}", if detail.is_empty() { message } else { detail }))
            }
            ActionOutcome::Cancelled => {
                let lost = halt.is_cancelled() && !self.cancel.is_cancelled();
                let why =
                    if lost { "Interrupted: the connection to the model was lost" } else { "Cancelled by the user" };
                Err(format!("{why}. It may have been carried out in part."))
            }
        }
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
        if let Some(shape) = shape {
            if !self.shared.platform.capabilities().overlays {
                let message = "Drawing on the screen is not possible on this desktop.".into();
                return (ActionOutcome::Failed { message }, String::new());
            }
            self.shared.draw(shape);
            return done("Shown to the user.");
        }

        let mut detail = "Done.".to_string();
        if action.is_input() {
            match self.judge(&action, why, declared, halt).await {
                Ok(target) => {
                    if let Some(name) = target {
                        detail = format!("Done, on {name}.");
                    }
                }
                Err(Verdict::Refused { to_user, to_model }) => {
                    return (ActionOutcome::Refused { message: to_user }, to_model);
                }
                Err(Verdict::Rejected) => {
                    // The user will say what they want instead.
                    acted.end = Some(End::Cancelled);
                    let message = "You did not allow this step.".into();
                    return (ActionOutcome::Refused { message }, "The user looked at this step and said no.".into());
                }
                Err(Verdict::Moved) => {
                    let message =
                        "The user agreed, but the focus or the control changed meanwhile, so nothing was done. Look \
                                   again and repeat the step if it is still right."
                            .into();
                    return (ActionOutcome::Failed { message }, String::new());
                }
                Err(Verdict::Interrupted) => return (ActionOutcome::Cancelled, String::new()),
            }
        }
        let Access::Open(ticket) = *self.access.lock().unwrap() else {
            return (ActionOutcome::Cancelled, String::new());
        };
        let pointer = screens.iter().find_map(|s| s.frame.cursor).filter(|_| acted.inputs.len() <= 1);
        let speed = self.shared.config().control.action_speed;
        (self.shared.executor.perform(ticket, action, speed, pointer).await, detail)
    }

    /// Decides whether an action may happen, asking the user if the policy says so.
    /// Returns the name of the control it is aimed at.
    async fn judge(
        &self,
        action: &Action,
        why: Option<&str>,
        declared: Option<Risk>,
        halt: &CancellationToken,
    ) -> Result<Option<String>, Verdict> {
        let points = match action {
            Action::Move { to: at } | Action::Click { at, .. } | Action::Scroll { at, .. } => (Some(*at), None),
            Action::Drag { from, to } => (Some(*from), Some(*to)),
            _ => (None, None),
        };
        if [points.0, points.1].into_iter().flatten().any(|at| self.shared.executor.in_own_window(at)) {
            return Err(Verdict::own_window(OWN_WINDOW));
        }
        let now = self.shared.situation(points.0, points.1).await;
        self.permitted(action, &now)?;
        let config = self.shared.config();
        let own = safety::assess(action, why, &now);
        let (risk, decision) = safety::decide(&config.safety, own, declared);
        let named =
            |e: &Element| (!e.name.trim().is_empty()).then(|| format!("{} {:?}", e.role.replace('_', " "), e.name));
        let target = now.target.as_ref().and_then(named);
        match decision {
            Decision::Allow => return Ok(target),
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
            Decision::Confirm => {}
        }
        let focused = now.focused.as_ref().and_then(named);
        let what = question(action, risk, &now, target.as_deref(), focused.as_deref());
        // Only something that can be told apart may be asked about just once.
        let typing = matches!(action, Action::Type { .. } | Action::Keypress { .. });
        let known = if typing { focused.is_some() } else { target.is_some() };
        let key = known.then(|| format!("{what}{:?}", title(&now)));
        if key.as_ref().is_some_and(|key| self.use_grant(key, risk)) {
            return Ok(target);
        }
        let blind = own.unknown_target && risk < Risk::Communicate;
        let note = if blind { "FreeSky cannot read what is there." } else { consequence(risk) };
        let mut message = format!("{what}\n{note}");
        if let Some(why) = why {
            message.push_str(&format!("\nThe agent's reason: \"{}\"", shortened(why, 200)));
        }
        self.confirm(message, risk, halt).await?;
        // The screen went on living while the user was deciding.
        let after = self.shared.situation(points.0, points.1).await;
        if self.permitted(action, &after).is_err() || !same_place(action, &now, &after) {
            *self.grant.lock().unwrap() = key.map(|key| (key, risk, Instant::now()));
            return Err(Verdict::Moved);
        }
        Ok(target)
    }

    fn permitted(&self, action: &Action, now: &Situation) -> Result<(), Verdict> {
        if let Some(reason) = safety::off_limits(action, now, &self.shared.config().privacy.excluded_apps) {
            let to_user = "It was meant for an application you have excluded.".into();
            return Err(Verdict::Refused { to_user, to_model: reason });
        }
        let executor = &self.shared.executor;
        let field_is_ours =
            now.focused.as_ref().and_then(|e| e.bounds).is_some_and(|b| executor.in_own_window(b.center()));
        let window_is_ours = now.window.as_ref().is_some_and(|w| {
            // Some desktops do not say where a window is, only whose it is.
            w.app_id.eq_ignore_ascii_case(APP_ID) || w.bounds.is_some_and(|b| executor.is_own_window(b))
        });
        if matches!(action, Action::Type { .. } | Action::Keypress { .. }) && (field_is_ours || window_is_ours) {
            let message = "The keyboard focus is in FreeSky's own window. Click where the text should go first.";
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

impl Verdict {
    fn own_window(to_model: &str) -> Self {
        let to_user = "It was aimed at FreeSky itself, which only you may use.".into();
        Self::Refused { to_user, to_model: to_model.into() }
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

fn question(action: &Action, risk: Risk, now: &Situation, target: Option<&str>, focused: Option<&str>) -> String {
    let place = now.window.as_ref().map_or(String::new(), |w| format!(" in {}", safety::app(w)));
    let target = target.unwrap_or("something without a name");
    let into = |word: &str| focused.map_or(String::new(), |field| format!(" {word} {field}"));
    let what = match action {
        // The secret itself does not belong in a dialog.
        Action::Type { .. } if risk == Risk::Credential => format!("type a secret{}", into("into")),
        Action::Type { text } => format!("type \"{}\"{}", shortened(text, 400), into("into")),
        Action::Keypress { keys } => format!("press {}{}", keys.join("+"), into("on")),
        Action::Click { .. } => format!("click {target}"),
        Action::Drag { .. } => format!("drag {target}"),
        other => summary(other, None),
    };
    format!("FreeSky wants to {what}{place}.")
}

fn consequence(risk: Risk) -> &'static str {
    match risk {
        Risk::Observe | Risk::Navigate => "This looks harmless.",
        Risk::Edit => "This changes something.",
        Risk::Communicate => "This may send something to someone else.",
        Risk::Delete => "This may delete something for good.",
        Risk::Purchase => "This may spend money.",
        Risk::Credential => "This handles a password or another secret.",
        Risk::Security => "This may weaken the computer's security.",
        Risk::Privileged => "This runs something as an administrator.",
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
