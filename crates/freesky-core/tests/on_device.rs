//! Listening on this computer itself: when it is set up, and that nobody else listens instead.

mod common;

use std::{sync::atomic::Ordering::SeqCst, time::Duration};

use common::*;
use freesky_api::{
    Command, Config, Event, SessionState,
    config::ModelRef,
    model::Purpose,
    protocol::{Connection, Speaker},
    speech::{OnDevice, SetupFault},
};
use tokio::time::sleep;

const HALF: OnDevice = OnDevice::Downloading { done: BYTES / 2, bytes: BYTES, waiting: false };
const FAILED: OnDevice = OnDevice::Failed { why: SetupFault::NoRoom, needed: 1, bytes: BYTES };

fn chosen() -> Config {
    Config { transcriber: Some(ModelRef::on_device()), ..config() }
}

fn provider_model(name: &str) -> Option<ModelRef> {
    Some(ModelRef { provider: "mock".into(), model: name.into(), coordinates: None })
}

/// Replies are spoken by a provider's model, and this computer may step in.
fn with_voice() -> Config {
    let mut config = Config { live: provider_model("voice"), ..chosen() };
    config.voice.replies_aloud = true;
    config
}

/// Everything until the settings have come back.
async fn settings(rig: &mut Rig) -> Config {
    let changed = |e: &Event| if let Event::ConfigChanged { config } = e { Some((**config).clone()) } else { None };
    rig.until("the settings", changed).await
}

async fn needed(rig: &mut Rig) {
    rig.until("a hint at this computer", |e| matches!(e, Event::OnDeviceNeeded).then_some(())).await;
}

async fn microphone(rig: &Rig) {
    rig.eventually("the microphone", |rig| rig.audio.microphone.lock().unwrap().is_some()).await;
}

/// Lets everything happen that is under way. `true` if the microphone was on, or a provider was asked.
async fn somebody_listened(rig: &Rig) -> bool {
    sleep(Duration::from_secs(2)).await;
    let is_on = rig.audio.microphone.lock().unwrap().is_some();
    is_on || rig.models.transcribers.load(SeqCst) > 0 || rig.models.live.lock().unwrap().is_some()
}

fn hints(rig: &mut Rig) -> usize {
    while let Ok(event) = rig.events.try_recv() {
        rig.seen.push(event);
    }
    rig.seen.iter().filter(|event| matches!(event, Event::OnDeviceNeeded | Event::Problem { .. })).count()
}

async fn speak(rig: &Rig) {
    let microphone = rig.audio.microphone.lock().unwrap().clone().expect("the microphone is off");
    let sound = |ms: usize, level: f64| (0..16 * ms).map(move |i| ((i as f64 * 0.3).sin() * level * 32767.0) as i16);
    let all: Vec<i16> = sound(300, 0.001).chain(sound(800, 0.3)).chain(sound(2400, 0.001)).collect();
    for chunk in all.chunks(640) {
        let _ = microphone.send(chunk.to_vec()).await;
        sleep(Duration::from_millis(40)).await;
    }
}

#[tokio::test(start_paused = true)]
async fn choosing_it_begins_the_download_and_nothing_else_does() {
    let mut rig = Rig::listening_here(config(), ABSENT, []);
    settings(&mut rig).await;
    let mut other = config();
    other.general.custom_instructions = "Be brief.".into();
    rig.core.send(Command::SetConfig { config: Box::new(other.clone()) });
    settings(&mut rig).await;
    assert!(rig.here.orders().is_empty(), "nobody has asked for it");

    other.transcriber = Some(ModelRef::on_device());
    rig.core.send(Command::SetConfig { config: Box::new(other.clone()) });
    assert_eq!(settings(&mut rig).await.transcriber, Some(ModelRef::on_device()));
    assert_eq!(rig.here.orders(), ["install"]);

    // It has failed. Whoever changes something else has not asked for another attempt.
    rig.here.is(FAILED);
    other.general.custom_instructions.clear();
    rig.core.send(Command::SetConfig { config: Box::new(other.clone()) });
    settings(&mut rig).await;
    assert!(rig.here.orders().is_empty());
    rig.core.send(Command::ListenOnDevice);
    rig.eventually("another attempt", |rig| !rig.here.orders.lock().unwrap().is_empty()).await;
    assert_eq!(rig.here.orders(), ["install"]);

    other.transcriber = provider_model("ears");
    rig.core.send(Command::SetConfig { config: Box::new(other) });
    settings(&mut rig).await;
    assert_eq!(rig.here.orders(), ["cancel"], "somebody else listens now");
}

#[tokio::test(start_paused = true)]
async fn a_start_goes_on_with_what_was_chosen() {
    let mut rig = Rig::listening_here(chosen(), ABSENT, []);
    let told = rig.until("the state", |e| if let Event::OnDevice { setup } = e { Some(*setup) } else { None }).await;
    assert_eq!(told, ABSENT);
    assert_eq!(rig.here.orders(), ["install"]);
    rig.here.is(HALF);
    rig.until("progress", |e| matches!(e, Event::OnDevice { setup } if *setup == HALF).then_some(())).await;
}

#[tokio::test(start_paused = true)]
async fn one_command_chooses_it_and_one_removes_it() {
    let mut rig = Rig::listening_here(config(), ABSENT, []);
    settings(&mut rig).await;
    rig.core.send(Command::ListenOnDevice);
    assert_eq!(settings(&mut rig).await.transcriber, Some(ModelRef::on_device()));
    assert_eq!(rig.here.orders(), ["install"]);
    rig.here.is(READY);
    rig.core.send(Command::RemoveOnDevice);
    assert_eq!(settings(&mut rig).await.transcriber, None);
    rig.eventually("removed", |rig| rig.here.orders.lock().unwrap().contains(&"remove")).await;
}

#[tokio::test(start_paused = true)]
async fn whoever_gives_it_up_has_what_listened_before() {
    let ears = || Config { transcriber: provider_model("ears"), ..config() };
    let gone = |mut config: Config| {
        config.providers[0].id = "another".into();
        config.agent.provider = "another".into();
        config
    };
    for (state, forget, after) in [
        (HALF, false, provider_model("ears")),
        (FAILED, false, provider_model("ears")),
        // It is not connected any more.
        (HALF, true, None),
        // That is no change of mind: it was in use.
        (READY, false, None),
    ] {
        let mut rig = Rig::listening_here(ears(), ABSENT, []);
        settings(&mut rig).await;
        rig.core.send(Command::ListenOnDevice);
        let here = settings(&mut rig).await;
        rig.here.is(state);
        if forget {
            rig.core.send(Command::SetConfig { config: Box::new(gone(here)) });
            settings(&mut rig).await;
        }
        rig.core.send(Command::RemoveOnDevice);
        assert_eq!(settings(&mut rig).await.transcriber, after, "{state:?}");
        assert!(!somebody_listened(&rig).await, "the microphone was off");
    }
}

/// A voice model is set along with every provider that has one, whether replies are spoken or not.
#[tokio::test(start_paused = true)]
async fn no_provider_goes_on_listening_when_this_computer_no_longer_does() {
    let quiet = Config { live: provider_model("voice"), ..chosen() };
    let none = Command::SetConfig { config: Box::new(Config { transcriber: None, ..quiet.clone() }) };
    for command in [Command::RemoveOnDevice, none] {
        let mut rig = Rig::listening_here(quiet.clone(), READY, []);
        rig.core.send(Command::Activate);
        rig.core.send(Command::SetMicrophone { on: true });
        microphone(&rig).await;
        rig.audio.microphone.lock().unwrap().take();
        rig.core.send(command);
        rig.until("the settings", |e| {
            matches!(e, Event::ConfigChanged { config } if config.transcriber.is_none()).then_some(())
        })
        .await;
        assert!(!somebody_listened(&rig).await, "nobody has asked for that");
    }

    // The one that was listening goes on.
    let mut rig = Rig::listening_here(with_voice(), READY, []);
    rig.core.send(Command::Activate);
    rig.core.send(Command::SetMicrophone { on: true });
    rig.eventually("a conversation", |rig| rig.models.live.lock().unwrap().take().is_some()).await;
    rig.core.send(Command::RemoveOnDevice);
    rig.until("the settings", |e| {
        matches!(e, Event::ConfigChanged { config } if config.transcriber.is_none()).then_some(())
    })
    .await;
    rig.eventually("the conversation goes on", |rig| rig.models.live.lock().unwrap().is_some()).await;
}

#[tokio::test(start_paused = true)]
async fn removing_it_leaves_another_choice_alone() {
    let mut rig = Rig::listening_here(Config { transcriber: provider_model("ears"), ..config() }, READY, []);
    let before = settings(&mut rig).await;
    rig.core.send(Command::RemoveOnDevice);
    rig.eventually("removed", |rig| rig.here.orders.lock().unwrap().contains(&"remove")).await;
    rig.core.send(Command::SetConfig { config: Box::new(before.clone()) });
    assert_eq!(settings(&mut rig).await, before);
}

#[tokio::test(start_paused = true)]
async fn nobody_listens_before_it_is_ready_and_the_microphone_stays_off_afterwards() {
    for state in [ABSENT, HALF, FAILED] {
        let mut rig = Rig::listening_here(chosen(), state, []);
        rig.core.send(Command::Activate);
        rig.core.send(Command::SetMicrophone { on: true });
        needed(&mut rig).await;
        assert!(!somebody_listened(&rig).await, "{state:?}");
        rig.here.is(READY);
        assert!(!somebody_listened(&rig).await, "minutes may have passed since the user wanted that");
        assert_eq!(hints(&mut rig), 1, "{:?}", rig.seen);

        rig.core.send(Command::SetMicrophone { on: true });
        microphone(&rig).await;
        assert!(rig.here.orders().contains(&"listen") && rig.models.transcribers.load(SeqCst) == 0);
    }
}

#[tokio::test(start_paused = true)]
async fn what_is_said_is_written_down_here() {
    let mut rig = Rig::listening_here(chosen(), READY, [vec![finish()]]);
    rig.models.transcripts.lock().unwrap().push_back("Open Safari.");
    rig.core.send(Command::Activate);
    rig.core.send(Command::SetMicrophone { on: true });
    microphone(&rig).await;
    speak(&rig).await;
    let said = |e: &Event| match e {
        Event::Message { speaker: Speaker::User, text, done: true, .. } => Some(text.clone()),
        _ => None,
    };
    assert_eq!(rig.until("what was said", said).await, "Open Safari.");
    rig.finished().await;
    assert_eq!(rig.models.transcribers.load(SeqCst), 0, "no provider hears it");
}

#[tokio::test(start_paused = true)]
async fn a_bar_that_listens_as_it_opens_stays_silent_until_then() {
    let mut config = chosen();
    config.voice.listen_on_open = true;
    let mut rig = Rig::listening_here(config, HALF, []);
    rig.core.send(Command::Activate);
    rig.state(SessionState::Listening).await;
    assert!(!somebody_listened(&rig).await);
    assert_eq!(hints(&mut rig), 0, "{:?}", rig.seen);
    rig.core.send(Command::Deactivate);
    rig.state(SessionState::Idle).await;
    rig.here.is(READY);
    rig.core.send(Command::Activate);
    microphone(&rig).await;
}

#[tokio::test(start_paused = true)]
async fn whoever_has_nothing_to_listen_is_offered_this_computer() {
    let mut rig = Rig::listening_here(config(), ABSENT, []);
    rig.core.send(Command::Activate);
    rig.core.send(Command::SetMicrophone { on: true });
    needed(&mut rig).await;
    assert!(rig.here.orders().is_empty(), "it is only offered");

    // Nobody could do anything about what was said, or this computer cannot do it.
    let without_agent = Config { agent: ModelRef::default(), ..config() };
    for (config, state) in [(without_agent, ABSENT), (config(), OnDevice::Unsupported)] {
        let mut rig = Rig::listening_here(config, state, []);
        rig.core.send(Command::Activate);
        rig.core.send(Command::SetMicrophone { on: true });
        assert_eq!(rig.problem().await, "Nothing is set up to listen to you.");
        assert!(!rig.seen.iter().any(|event| matches!(event, Event::OnDeviceNeeded)));
    }
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_cannot_do_it_does_not_keep_the_choice_of_another() {
    let mut rig = Rig::listening_here(chosen(), OnDevice::Unsupported, []);
    assert_eq!(settings(&mut rig).await.transcriber, None);
    rig.core.send(Command::ListenOnDevice);
    assert_eq!(settings(&mut rig).await.transcriber, None);
    assert!(rig.here.orders().is_empty());
}

#[tokio::test(start_paused = true)]
async fn choosing_it_while_somebody_else_listens_ends_that() {
    let mut rig = Rig::listening_here(Config { transcriber: provider_model("ears"), ..config() }, ABSENT, []);
    rig.core.send(Command::Activate);
    rig.core.send(Command::SetMicrophone { on: true });
    microphone(&rig).await;
    let stopped = rig.audio.stopped.load(SeqCst);
    rig.core.send(Command::ListenOnDevice);
    needed(&mut rig).await;
    rig.eventually("the microphone is off", |rig| rig.audio.stopped.load(SeqCst) > stopped).await;
}

#[tokio::test(start_paused = true)]
async fn a_download_that_turns_out_damaged_is_said_as_such() {
    let mut rig = Rig::listening_here(chosen(), READY, []);
    rig.here.damaged.store(true, SeqCst);
    rig.core.send(Command::Activate);
    rig.core.send(Command::SetMicrophone { on: true });
    needed(&mut rig).await;
    assert!(!somebody_listened(&rig).await);
    assert_eq!(hints(&mut rig), 1, "{:?}", rig.seen);
}

#[tokio::test(start_paused = true)]
async fn connecting_something_does_not_change_the_choice_and_never_makes_it() {
    for (before, after) in [(chosen(), Some(ModelRef::on_device())), (config(), None)] {
        let mut rig = Rig::listening_here(before, ABSENT, []);
        settings(&mut rig).await;
        let offers = if after.is_some() {
            vec![offer("ear", &[Purpose::Listening])]
        } else {
            vec![offer("eyes", &[Purpose::Tasks])]
        };
        *rig.models.offers.lock().unwrap() = Some(Ok(offers));
        rig.core
            .send(Command::Connect { to: Connection::Service { service: "openai".into(), key: Some("key".into()) } });
        let config = settings(&mut rig).await;
        assert_eq!(config.providers.len(), 2);
        assert_eq!(config.transcriber, after);
    }
}

#[tokio::test(start_paused = true)]
async fn nothing_of_it_changes_during_a_task() {
    let mut rig = Rig::listening_here(chosen(), FAILED, [vec![Say::Hang]]);
    rig.begin("Do something");
    rig.state(SessionState::Executing).await;
    rig.here.orders();
    for command in [Command::ListenOnDevice, Command::RemoveOnDevice] {
        rig.core.send(command);
        assert!(rig.problem().await.contains("while the agent is working"));
    }
    assert!(rig.here.orders().is_empty(), "a click there may be the agent's own");
}

#[tokio::test(start_paused = true)]
async fn a_voice_model_that_speaks_does_not_wait_for_it() {
    let rig = Rig::listening_here(with_voice(), HALF, []);
    rig.core.send(Command::Activate);
    rig.core.send(Command::SetMicrophone { on: true });
    rig.eventually("a conversation", |rig| rig.models.live.lock().unwrap().is_some()).await;
    assert!(!rig.here.orders().contains(&"listen"));
}

#[tokio::test(start_paused = true)]
async fn it_steps_in_for_a_voice_model_only_when_it_is_ready() {
    for (state, steps_in) in [(HALF, false), (READY, true)] {
        let mut rig = Rig::listening_here(with_voice(), state, []);
        rig.models.used_up_secs.store(3600, SeqCst);
        rig.core.send(Command::Activate);
        rig.core.send(Command::SetMicrophone { on: true });
        let hint = |e: &Event| if let Event::Problem { hint, .. } = e { Some(hint.clone().unwrap()) } else { None };
        let hint = rig.until("a problem", hint).await;
        let here = if cfg!(target_os = "macos") { "this Mac" } else { "this computer" };
        assert_eq!(hint.contains(&format!("Until then, {here} writes down what you say")), steps_in, "{hint}");
        sleep(Duration::from_secs(2)).await;
        assert_eq!(rig.here.orders().contains(&"listen"), steps_in);
        assert_eq!(hints(&mut rig), 1, "the reason is not replaced by another: {:?}", rig.seen);

        if !steps_in {
            // The voice model answers again as soon as anybody wants the microphone: nobody else could.
            rig.core.send(Command::SetMicrophone { on: true });
            rig.problem().await;
        }
    }
}

#[tokio::test(start_paused = true)]
async fn it_can_be_tried_out() {
    let mut rig = Rig::listening_here(chosen(), READY, []);
    let ModelRef { provider, model, .. } = ModelRef::on_device();
    let test = Command::TestProvider { provider, model };
    let result = |e: &Event| if let Event::ProviderTested { error, .. } = e { Some(error.clone()) } else { None };
    rig.core.send(test.clone());
    assert_eq!(rig.until("the result", result).await, None);
    rig.here.damaged.store(true, SeqCst);
    rig.core.send(test);
    let error = rig.until("the result", result).await.unwrap();
    assert!(error.contains("the download is damaged") && !error.contains("key"), "{error}");
}

#[tokio::test(start_paused = true)]
async fn it_can_listen_and_do_nothing_else() {
    let mut rig = Rig::listening_here(config(), READY, []);
    let good = settings(&mut rig).await;
    let mut named = good.clone();
    named.providers[0].id = ModelRef::ON_DEVICE.into();
    named.agent.provider = ModelRef::ON_DEVICE.into();
    for wrong in [
        Config { agent: ModelRef::on_device(), ..good.clone() },
        Config { live: Some(ModelRef::on_device()), ..good.clone() },
        named,
    ] {
        rig.core.send(Command::SetConfig { config: Box::new(wrong) });
        assert!(rig.problem().await.starts_with("These settings cannot be used."));
    }
}
