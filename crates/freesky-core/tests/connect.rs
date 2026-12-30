//! Connecting providers, from outside like a shell does.

mod common;

use std::{sync::atomic::Ordering::SeqCst, time::Duration};

use common::*;
use freesky_api::{
    Command, Config, Event, SessionState,
    config::{ApiStyle, Provider},
    model::{ModelError, Purpose},
    protocol::{ConnectStep, Connection},
};
use tokio::time::sleep;

fn service(service: &str, key: Option<&str>) -> Command {
    Command::Connect { to: Connection::Service { service: service.into(), key: key.map(String::from) } }
}

fn server(address: &str, key: Option<&str>) -> Command {
    Command::Connect { to: Connection::Server { address: address.into(), key: key.map(String::from) } }
}

/// What a new user has who connects nothing but a ChatGPT plan, and what a key adds to it later.
#[tokio::test(start_paused = true)]
async fn a_plan_does_the_tasks_and_a_later_key_adds_the_voice() {
    let mut rig = Rig::with(Config::default(), []);
    rig.core.send(service("chatgpt", None));
    outcome(&mut rig).await.0.unwrap();
    let config = settings(&rig);
    assert_eq!((config.agent.provider.as_str(), config.agent.model.as_str()), ("chatgpt", "eyes"));
    assert_eq!((config.transcriber, config.live), (None, None), "nothing that would fail");

    let all =
        [offer("other", &[Purpose::Tasks]), offer("ear", &[Purpose::Listening]), offer("mouth", &[Purpose::Voice])];
    *rig.models.offers.lock().unwrap() = Some(Ok(all.into()));
    rig.core.send(service("openai", Some("sk-1")));
    outcome(&mut rig).await.0.unwrap();
    let config = settings(&rig);
    assert_eq!(config.agent.provider, "chatgpt", "the choice before stays");
    assert_eq!((config.transcriber.unwrap().model, config.live.unwrap().model), ("ear".into(), "mouth".into()));
}

/// The outcome, and the page of the browser if there was one.
async fn outcome(rig: &mut Rig) -> (Result<String, String>, Option<String>) {
    let mut page = None;
    let result = rig
        .until("the end of connecting", |e| match e {
            Event::Connecting { step: ConnectStep::Browser { url } } => {
                page = Some(url.clone());
                None
            }
            Event::Connecting { step: ConnectStep::Done { provider } } => Some(Ok(provider.clone())),
            Event::Connecting { step: ConnectStep::Failed { message, hint } } => {
                Some(Err(format!("{message} {}", hint.clone().unwrap_or_default())))
            }
            Event::Connecting { step: ConnectStep::Cancelled } => Some(Err("cancelled".into())),
            _ => None,
        })
        .await;
    (result, page)
}

fn settings(rig: &Rig) -> Config {
    let last =
        rig.seen.iter().rev().find_map(|e| if let Event::ConfigChanged { config } = e { Some(config) } else { None });
    (**last.expect("no settings yet")).clone()
}

fn secret(rig: &Rig, name: &str) -> Option<String> {
    rig.secrets.0.lock().unwrap().get(name).cloned()
}

#[tokio::test(start_paused = true)]
async fn the_first_connection_is_ready_to_work() {
    let mut rig = Rig::with(Config::default(), []);
    let all = [offer("eyes", &[Purpose::Tasks, Purpose::Listening]), offer("mouth", &[Purpose::Voice])];
    *rig.models.offers.lock().unwrap() = Some(Ok(all.into()));
    rig.core.send(service("openai", Some(" sk-1 ")));
    assert_eq!(outcome(&mut rig).await, (Ok("openai".into()), None));
    let config = settings(&rig);
    assert_eq!((config.agent.provider.as_str(), config.agent.model.as_str()), ("openai", "eyes"));
    assert_eq!(config.transcriber.unwrap().model, "eyes");
    assert_eq!(config.live.unwrap().model, "mouth");
    assert_eq!(secret(&rig, "openai").as_deref(), Some("sk-1"));
    let offered =
        |e: &Event| matches!(e, Event::Models { provider, models, .. } if provider == "openai" && models.len() == 2);
    assert!(rig.seen.iter().any(offered));
    let saved = std::fs::read_to_string(rig.dir.path().join("config.toml")).unwrap();
    assert!(saved.contains("openai.example") && !saved.contains("sk-1"));

    // A second one takes nothing away from the first.
    rig.core.send(server("my-server", Some("right")));
    assert_eq!(outcome(&mut rig).await.0, Ok("proxy".into()));
    let config = settings(&rig);
    assert_eq!((config.agent.provider.as_str(), config.providers.len()), ("openai", 2));
    assert_eq!(config.providers[1].style, ApiStyle::Auto);
}

#[tokio::test(start_paused = true)]
async fn what_does_not_answer_is_not_kept() {
    let mut rig = Rig::with(Config::default(), []);
    for (command, told) in [
        (server("nowhere", Some("right")), "Nothing answers at this address."),
        (server("my-server", Some("wrong")), "does not accept this key"),
        (server("my-server", None), "wants a key"),
        (service("unheard-of", Some("k")), "does not know"),
    ] {
        rig.core.send(command);
        let told_us = outcome(&mut rig).await.0.unwrap_err();
        assert!(told_us.contains(told), "{told_us}");
    }
    for (offers, told) in
        [(Err(ModelError::Unauthorized), "The openai does not accept this key."), (Ok(vec![]), "no model")]
    {
        *rig.models.offers.lock().unwrap() = Some(offers);
        rig.core.send(service("openai", Some("sk-bad")));
        let told_us = outcome(&mut rig).await.0.unwrap_err();
        assert!(told_us.contains(told), "{told_us}");
    }
    *rig.models.offers.lock().unwrap() = Some(Err(ModelError::Network("refused".into())));
    rig.core.send(service("local", None));
    assert!(outcome(&mut rig).await.0.unwrap_err().contains("is not running on this computer"));
    assert!(settings(&rig).providers.is_empty() && rig.secrets.0.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_same_thing_again_takes_the_place_of_the_old() {
    let mut rig = Rig::with(Config::default(), []);
    for (key, address, id, count) in [
        ("right", "one", "proxy", 1),
        ("right", "one", "proxy", 1),
        ("right", "two", "proxy-2", 2),
        ("right", "two", "proxy-2", 2),
    ] {
        rig.core.send(server(address, Some(key)));
        assert_eq!(outcome(&mut rig).await.0, Ok(id.into()));
        assert_eq!(settings(&rig).providers.len(), count);
    }
}

#[tokio::test(start_paused = true)]
async fn an_account_is_signed_in_to_with_the_browser_and_out_again() {
    let mut rig = Rig::with(Config::default(), [vec![finish()]]);
    rig.core.send(service("chatgpt", None));
    let (result, page) = outcome(&mut rig).await;
    assert_eq!((result, page.as_deref()), (Ok("chatgpt".into()), Some("https://chatgpt.example/sign-in")));
    assert_eq!(secret(&rig, "chatgpt").as_deref(), Some("account 1"), "renewed while it was tried out");

    // Each use renews it as far as it needs to.
    rig.begin("go");
    rig.finished().await;
    let key = rig.models.keys.lock().unwrap().last().unwrap().clone().unwrap();
    let kept = secret(&rig, "chatgpt").unwrap();
    assert_eq!(key, format!("key of {kept}"));

    // Not the same as a key that was rejected.
    rig.secrets.0.lock().unwrap().insert("chatgpt".into(), "ended".into());
    rig.instruct("again");
    assert_eq!(rig.problem().await, "You are no longer signed in to The chatgpt.");

    rig.core.send(Command::Disconnect { provider: "chatgpt".into() });
    rig.eventually("signed out", |r| r.models.signed_out.lock().unwrap().len() == 1).await;
    rig.eventually("forgotten", |r| secret(r, "chatgpt").is_none()).await;
    rig.until("the new settings", |e| {
        matches!(e, Event::ConfigChanged { config } if config.providers.is_empty() && config.agent.model.is_empty())
            .then_some(())
    })
    .await;

    // The next time it is the same registration, on the same computer.
    rig.core.send(service("chatgpt", None));
    outcome(&mut rig).await.0.unwrap();
    let sign_ins = rig.models.sign_ins.lock().unwrap().clone();
    let here = |known: Option<&str>| ("this computer".to_string(), known.map(String::from));
    assert_eq!(sign_ins, [here(None), here(Some("registered"))]);
}

#[tokio::test(start_paused = true)]
async fn another_account_can_be_taken_at_the_second_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let known = "host = \"h\"\n[registrations]\nchatgpt = \"of somebody else\"\n";
    std::fs::write(dir.path().join("accounts.toml"), known).unwrap();
    let mut rig = Rig::in_dir(dir, []);
    rig.core.send(service("chatgpt", None));
    assert!(outcome(&mut rig).await.0.unwrap_err().contains("another account"));
    rig.core.send(service("chatgpt", None));
    outcome(&mut rig).await.0.unwrap();
    assert_eq!(
        *rig.models.sign_ins.lock().unwrap(),
        [("h".into(), Some("of somebody else".into())), ("h".into(), None)]
    );
}

#[tokio::test(start_paused = true)]
async fn waiting_for_the_browser_can_be_given_up() {
    let mut rig = Rig::with(Config::default(), []);
    rig.models.signs_in_never.store(true, SeqCst);
    rig.core.send(service("chatgpt", None));
    rig.until("the browser", |e| matches!(e, Event::Connecting { step: ConnectStep::Browser { .. } }).then_some(()))
        .await;
    rig.core.send(Command::CancelConnect);
    assert_eq!(outcome(&mut rig).await.0, Err("cancelled".into()));

    // The browser showed an error, which nobody tells FreeSky, and the user tries again.
    rig.core.send(service("chatgpt", None));
    rig.until("the browser", |e| matches!(e, Event::Connecting { step: ConnectStep::Browser { .. } }).then_some(()))
        .await;
    rig.models.signs_in_never.store(false, SeqCst);
    rig.core.send(service("chatgpt", None));
    let (result, page) = outcome(&mut rig).await;
    assert_eq!(result, Ok("chatgpt".into()));
    assert!(page.is_some(), "a new page");
    rig.core.send(Command::Disconnect { provider: "chatgpt".into() });
    rig.eventually("forgotten", |r| secret(r, "chatgpt").is_none()).await;
    rig.models.signs_in_never.store(true, SeqCst);

    // Something else instead.
    rig.core.send(service("chatgpt", None));
    rig.core.send(service("local", None));
    assert_eq!(outcome(&mut rig).await.0, Ok("local".into()));
    sleep(Duration::from_secs(60)).await;
    assert_eq!(settings(&rig).providers.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn nothing_is_connected_or_removed_while_the_agent_works() {
    let mut rig = Rig::new([vec![Say::Pause(20_000), click(1, 1)], vec![finish()]]);
    rig.core.send(server("my-server", Some("right")));
    rig.begin("go");
    rig.state(SessionState::Executing).await;
    let refused = outcome(&mut rig).await.0.unwrap_err();
    assert!(refused.contains("while the agent is working"), "{refused}");
    rig.core.send(Command::Disconnect { provider: "mock".into() });
    assert!(rig.problem().await.contains("while the agent is working"));
    rig.finished().await;
    assert_eq!(settings(&rig).providers.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_long_task_outlasts_its_sign_in() {
    let steps = (1..9).map(|n| vec![Say::Pause(80_000), click(n * 40, 1)]);
    let mut rig = Rig::with(Config::default(), steps.chain([vec![finish()]]));
    rig.core.send(service("chatgpt", None));
    outcome(&mut rig).await.0.unwrap();
    let before = rig.models.keys.lock().unwrap().len();
    rig.begin("go");
    sleep(Duration::from_secs(600)).await;
    rig.finished().await;
    let keys = rig.models.keys.lock().unwrap().len() - before;
    assert!((2..=4).contains(&keys), "{keys} in eleven minutes");
}

#[tokio::test(start_paused = true)]
async fn the_models_of_a_provider_can_be_listed_again() {
    let mut rig = Rig::new([]);
    let list = async |rig: &mut Rig, provider: &str| {
        rig.core.send(Command::ListModels { provider: provider.into() });
        rig.until("a list", |e| match e {
            Event::Models { models, error, .. } => Some((models.len(), error.clone())),
            _ => None,
        })
        .await
    };
    assert_eq!(list(&mut rig, "mock").await, (1, None));
    assert!(list(&mut rig, "gone").await.1.unwrap().contains("not connected"));
    *rig.models.offers.lock().unwrap() = Some(Err(ModelError::Network("refused".into())));
    assert!(list(&mut rig, "mock").await.1.unwrap().contains("could not reach"));
}

/// Whoever reads "openai" thinks of a file, not of whom they pay.
#[tokio::test(start_paused = true)]
async fn a_provider_is_called_what_people_call_it() {
    let provider = |id: &str, base_url: &str| Provider {
        id: id.into(),
        style: ApiStyle::Openai,
        base_url: base_url.into(),
        key_env: None,
        keyless: false,
        account: None,
    };
    let providers = vec![provider("openai", "https://openai.example/v1"), provider("chatgpt", "https://my.server/v1")];
    let mut rig = Rig::with(Config { providers, ..Config::default() }, []);
    for (id, name) in [("openai", "The openai"), ("chatgpt", "chatgpt")] {
        rig.core.send(Command::ListModels { provider: id.into() });
        let error = rig.until("a refusal", |e| match e {
            Event::Models { error, .. } => error.clone(),
            _ => None,
        });
        assert_eq!(error.await, format!("There is no API key for {name}."));
    }
}
