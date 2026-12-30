//! What there is to choose and to connect, worked out from the state. No widgets here.

use freesky_api::{
    Config,
    config::{ModelRef, Provider},
    model::{ModelInfo, Purpose},
};
use freesky_providers::CHATGPT;

use crate::{
    state::{TestResult, ViewState},
    strings,
};

/// What the user has to do to connect a service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    SignIn,
    Key,
    /// It runs on this computer.
    Nothing,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Service {
    /// For the core.
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
    pub button: &'static str,
    pub way: Way,
}

pub static SERVICES: &[Service] = &[
    Service {
        id: CHATGPT,
        name: "ChatGPT",
        about: strings::SERVICE_CHATGPT,
        button: strings::CONTINUE_WITH_CHATGPT,
        way: Way::SignIn,
    },
    Service {
        id: "anthropic",
        name: "Claude",
        about: strings::SERVICE_CLAUDE,
        button: strings::CONNECT,
        way: Way::Key,
    },
    Service { id: "gemini", name: "Gemini", about: strings::SERVICE_GEMINI, button: strings::CONNECT, way: Way::Key },
    Service { id: "openai", name: "OpenAI", about: strings::SERVICE_OPENAI, button: strings::CONNECT, way: Way::Key },
    Service {
        id: "openrouter",
        name: "OpenRouter",
        about: strings::SERVICE_OPENROUTER,
        button: strings::SIGN_IN,
        way: Way::SignIn,
    },
    Service {
        id: "ollama",
        name: "Ollama",
        about: strings::ON_THIS_COMPUTER,
        button: strings::CONNECT,
        way: Way::Nothing,
    },
    Service {
        id: "lmstudio",
        name: "LM Studio",
        about: strings::ON_THIS_COMPUTER,
        button: strings::CONNECT,
        way: Way::Nothing,
    },
];

impl Service {
    /// The names of entries are free, so only the address tells.
    fn is(&self, provider: &Provider) -> bool {
        freesky_providers::service(self.id)
            .is_some_and(|own| own.base_url == provider.base_url && own.account == provider.account)
    }

    /// Where its keys are made.
    pub fn key_page(&self) -> Option<&'static str> {
        let preset = freesky_providers::presets().iter().find(|preset| preset.id == self.id)?;
        Some(preset.key_url).filter(|page| !page.is_empty())
    }
}

fn service_of(provider: &Provider) -> Option<&'static Service> {
    SERVICES.iter().find(|service| service.is(provider))
}

/// What the dialog connects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Service(&'static Service),
    /// The address to begin with.
    Server(String),
}

pub fn name_of(provider: &Provider) -> String {
    service_of(provider).map_or(provider.id.as_str(), |service| service.name).into()
}

fn kind_of(provider: &Provider) -> String {
    match service_of(provider) {
        _ if provider.account.is_some() => strings::CHATGPT_PLAN.into(),
        Some(_) if provider.keyless => strings::ON_THIS_COMPUTER.into(),
        Some(_) => provider.key_env.as_deref().map_or(strings::API_KEY.into(), strings::key_from),
        None => host(&provider.base_url).into(),
    }
}

/// "my-server:8080" from "http://my-server:8080/v1".
fn host(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let host = rest.split('/').next().unwrap_or(rest);
    host.rsplit('@').next().unwrap_or(host)
}

pub fn chosen(config: &Config, purpose: Purpose) -> Option<&ModelRef> {
    let model = match purpose {
        Purpose::Tasks => Some(&config.agent),
        Purpose::Listening => config.transcriber.as_ref(),
        Purpose::Voice => config.live.as_ref(),
    };
    model.filter(|model| !model.model.is_empty())
}

/// There always has to be one for tasks, so taking it away does nothing.
pub fn choose(config: &mut Config, purpose: Purpose, model: Option<(String, String)>) {
    let is_chosen = |(provider, model): &(String, String)| {
        chosen(config, purpose).is_some_and(|old| old.provider == *provider && old.model == *model)
    };
    // What was set for this model by hand stays.
    if model.as_ref().is_some_and(is_chosen) {
        return;
    }
    let model = model.map(|(provider, model)| ModelRef { provider, model, coordinates: None });
    match purpose {
        Purpose::Tasks => config.agent = model.unwrap_or_else(|| config.agent.clone()),
        Purpose::Listening => config.transcriber = model,
        Purpose::Voice => config.live = model,
    }
}

/// FreeSky can work.
pub fn is_ready(config: &Config) -> bool {
    chosen(config, Purpose::Tasks)
        .is_some_and(|model| config.providers.iter().any(|provider| provider.id == model.provider))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Nothing,
    /// Provider and model.
    Model(String, String),
    /// The user types its name.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub entry: Entry,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRow {
    pub choices: Vec<Choice>,
    pub selected: usize,
    pub about: String,
    /// There is a model, and it is not being tested already.
    pub can_test: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectedRow {
    pub id: String,
    /// `None` for a server.
    pub service: Option<&'static str>,
    pub name: String,
    pub about: String,
    /// `about` says why there are no models.
    pub failed: bool,
    /// Another key or sign-in may help.
    pub renew: Option<Target>,
}

/// Everything on the page about AI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub tasks: ModelRow,
    pub listening: ModelRow,
    pub voice: Option<ModelRow>,
    pub connected: Vec<ConnectedRow>,
    /// By their ids.
    pub to_connect: Vec<&'static str>,
}

impl View {
    pub fn of(state: &ViewState) -> Self {
        let providers = &state.config.providers;
        let is_new = |service: &&Service| !providers.iter().any(|provider| service.is(provider));
        Self {
            tasks: model_row(state, Purpose::Tasks),
            listening: model_row(state, Purpose::Listening),
            voice: state.config.voice.replies_aloud.then(|| model_row(state, Purpose::Voice)),
            connected: providers.iter().map(|provider| connected_row(state, provider)).collect(),
            to_connect: SERVICES.iter().filter(is_new).map(|service| service.id).collect(),
        }
    }
}

fn model_row(state: &ViewState, purpose: Purpose) -> ModelRow {
    let (choices, selected) = choices(state, purpose);
    let chosen = chosen(&state.config, purpose);
    let test = chosen.and_then(|model| state.tests.get(&(model.provider.clone(), model.model.clone())));
    let about = match test {
        // Typing works without it, so nothing else would say why the microphone does not.
        // A voice model listens as well, if nothing else does.
        None if purpose == Purpose::Listening
            && chosen.is_none()
            && self::chosen(&state.config, Purpose::Voice).is_none() =>
        {
            let offered = choices.iter().any(|choice| matches!(choice.entry, Entry::Model(..)));
            if offered { strings::LISTENING_NOT_CHOSEN } else { strings::LISTENING_NOT_CONNECTED }.into()
        }
        None => strings::purpose_about(purpose).into(),
        Some(None) => strings::TESTING.into(),
        Some(Some(TestResult { error: Some(error), .. })) => error.clone(),
        Some(Some(TestResult { error: None, latency_ms })) => strings::test_passed(*latency_ms),
    };
    ModelRow { choices, selected, about, can_test: chosen.is_some() && test != Some(&None) }
}

/// The models for this purpose, the recommended ones first, and which of the entries is chosen.
fn choices(state: &ViewState, purpose: Purpose) -> (Vec<Choice>, usize) {
    let providers = &state.config.providers;
    let chosen = chosen(&state.config, purpose);
    let models = |provider: &Provider| state.models.get(&provider.id).and_then(|list| list.as_ref().ok());
    let mut fit: Vec<(&Provider, &ModelInfo)> = providers
        .iter()
        .flat_map(|provider| models(provider).into_iter().flatten().map(move |model| (provider, model)))
        .filter(|(_, model)| model.purposes.contains(&purpose))
        .collect();
    fit.sort_by_key(|(_, model)| !model.recommended.contains(&purpose));

    let from = |name: &str, provider: &str| match providers.len() {
        1 => name.to_string(),
        _ => strings::model_of(name, provider),
    };
    let mut choices = Vec::new();
    if purpose != Purpose::Tasks {
        choices.push(Choice { entry: Entry::Nothing, label: strings::NONE.into() });
    } else if chosen.is_none() {
        choices.push(Choice { entry: Entry::Nothing, label: strings::NOT_CHOSEN.into() });
    }
    let is_listed = |chosen: &&ModelRef| fit.iter().any(|(p, m)| p.id == chosen.provider && m.id == chosen.model);
    if let Some(model) = chosen.filter(|model| !is_listed(model)) {
        let provider = providers.iter().find(|provider| provider.id == model.provider);
        let label = match provider {
            Some(provider) => from(&unlisted_name(state, provider, &model.model), &name_of(provider)),
            None => strings::model_of(&model.model, &model.provider),
        };
        choices.push(Choice { entry: Entry::Model(model.provider.clone(), model.model.clone()), label });
    }
    for (provider, model) in &fit {
        // Servers offer the same model under several names at times.
        let twins = fit.iter().filter(|(p, m)| p.id == provider.id && m.name == model.name).count();
        let name = if twins > 1 { format!("{} ({})", model.name, model.id) } else { model.name.clone() };
        let entry = Entry::Model(provider.id.clone(), model.id.clone());
        choices.push(Choice { entry, label: from(&name, &name_of(provider)) });
    }
    if !providers.is_empty() {
        choices.push(Choice { entry: Entry::Other, label: strings::OTHER_MODEL.into() });
    }
    let is_chosen = |choice: &Choice| match (&choice.entry, chosen) {
        (Entry::Model(provider, model), Some(chosen)) => *provider == chosen.provider && *model == chosen.model,
        (Entry::Nothing, None) => true,
        _ => false,
    };
    let selected = choices.iter().position(is_chosen).unwrap_or(0);
    (choices, selected)
}

/// The list may not have come yet, or the model is for something else.
fn unlisted_name(state: &ViewState, provider: &Provider, id: &str) -> String {
    let listed = state.models.get(&provider.id).and_then(|list| list.as_ref().ok()).cloned().unwrap_or_default();
    let known = service_of(provider).map(|service| freesky_providers::known_models(service.id)).unwrap_or_default();
    let found = listed.into_iter().chain(known).find(|model| model.id == id);
    found.map_or(id.into(), |model| model.name)
}

fn connected_row(state: &ViewState, provider: &Provider) -> ConnectedRow {
    let trouble = state.models.get(&provider.id).and_then(|list| list.as_ref().err());
    let renew = match service_of(provider) {
        _ if provider.keyless || provider.key_env.is_some() => None,
        Some(service) => Some(Target::Service(service)),
        None => Some(Target::Server(provider.base_url.clone())),
    };
    let about = match trouble {
        Some(reason) => reason.clone(),
        None if state.listing.contains(&provider.id) => strings::asking_for_models(&kind_of(provider)),
        None => kind_of(provider),
    };
    ConnectedRow {
        id: provider.id.clone(),
        service: service_of(provider).map(|service| service.id),
        name: name_of(provider),
        about,
        failed: trouble.is_some(),
        renew: renew.filter(|_| trouble.is_some()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use freesky_api::{Command, Event, config::ApiStyle, model::CoordinateSpace};

    fn state(services: &[&str]) -> ViewState {
        let mut state = ViewState::new(true, false);
        state.config.providers = services.iter().map(|id| freesky_providers::service(id).unwrap()).collect();
        state
    }

    fn server(id: &str, base_url: &str) -> Provider {
        Provider {
            id: id.into(),
            style: ApiStyle::Auto,
            base_url: base_url.into(),
            key_env: None,
            keyless: false,
            account: None,
        }
    }

    fn model(id: &str, name: &str, purposes: &[Purpose], recommended: &[Purpose]) -> ModelInfo {
        ModelInfo {
            id: id.into(),
            name: name.into(),
            family: "Other".into(),
            purposes: purposes.into(),
            recommended: recommended.into(),
        }
    }

    fn lists(state: &mut ViewState, provider: &str, models: Vec<ModelInfo>) {
        state.apply_event(Event::Models { provider: provider.into(), models, error: None }, 0);
    }

    fn labels(row: &ModelRow) -> Vec<&str> {
        row.choices.iter().map(|choice| choice.label.as_str()).collect()
    }

    const TASKS: &[Purpose] = &[Purpose::Tasks];

    #[test]
    fn a_row_lists_what_fits_from_everybody_and_the_recommended_first() {
        let mut s = state(&["openai", "ollama"]);
        let both = &[Purpose::Tasks, Purpose::Listening];
        lists(
            &mut s,
            "openai",
            vec![model("a", "A", TASKS, TASKS), model("b", "B", both, &[]), model("c", "C", &[Purpose::Voice], &[])],
        );
        lists(&mut s, "ollama", vec![model("d", "D", TASKS, TASKS)]);
        s.config.agent = ModelRef { provider: "openai".into(), model: "b".into(), coordinates: None };
        let view = View::of(&s);
        assert_eq!(labels(&view.tasks), ["A · OpenAI", "D · Ollama", "B · OpenAI", "Other…"]);
        assert_eq!(view.tasks.selected, 2);
        assert_eq!((labels(&view.listening), view.listening.selected), (vec!["None", "B · OpenAI", "Other…"], 0));
        assert_eq!(view.voice, None, "nobody speaks");
        s.config.voice.replies_aloud = true;
        assert_eq!(labels(&View::of(&s).voice.unwrap()), ["None", "C · OpenAI", "Other…"]);

        // From one provider alone, its name says nothing.
        s.config.providers.pop();
        assert_eq!(labels(&View::of(&s).tasks), ["A", "B", "Other…"]);
    }

    #[test]
    fn what_is_chosen_stays_when_no_list_has_it() {
        let mut s = state(&["anthropic"]);
        let row = View::of(&s).tasks;
        assert_eq!((labels(&row), row.selected, row.can_test), (vec!["Not chosen yet", "Other…"], 0, false));

        s.config.agent =
            ModelRef { provider: "anthropic".into(), model: "claude-sonnet-5-6".into(), coordinates: None };
        let row = View::of(&s).tasks;
        assert_eq!((labels(&row), row.selected), (vec!["Claude Sonnet 5.6", "Other…"], 0), "no list yet");
        lists(&mut s, "anthropic", vec![model("new", "New", TASKS, TASKS)]);
        s.config.agent.model = "typed-in".into();
        let row = View::of(&s).tasks;
        assert_eq!((labels(&row), row.selected), (vec!["typed-in", "New", "Other…"], 0));

        // Left over from a provider that is gone.
        s.config.transcriber = Some(ModelRef { provider: "old".into(), model: "ear".into(), coordinates: None });
        let row = View::of(&s).listening;
        assert_eq!((labels(&row), row.selected), (vec!["None", "ear · old", "Other…"], 1));
    }

    #[test]
    fn whoever_can_only_type_is_told_how_to_speak() {
        let mut s = state(&["chatgpt"]);
        lists(&mut s, "chatgpt", vec![model("a", "A", TASKS, TASKS)]);
        assert_eq!(View::of(&s).listening.about, strings::LISTENING_NOT_CONNECTED);
        s.config.providers.push(freesky_providers::service("gemini").unwrap());
        lists(&mut s, "gemini", vec![model("ear", "Ear", &[Purpose::Listening], &[])]);
        assert_eq!(View::of(&s).listening.about, strings::LISTENING_NOT_CHOSEN);
        for purpose in [Purpose::Listening, Purpose::Voice] {
            let mut s = s.clone();
            choose(&mut s.config, purpose, Some(("gemini".into(), "ear".into())));
            assert_eq!(View::of(&s).listening.about, strings::purpose_about(Purpose::Listening));
        }
    }

    #[test]
    fn two_models_of_one_name_can_be_told_apart() {
        let mut s = state(&["openrouter"]);
        lists(&mut s, "openrouter", vec![model("x/a", "A", TASKS, &[]), model("y/a", "A", TASKS, &[])]);
        assert_eq!(labels(&View::of(&s).tasks), ["Not chosen yet", "A (x/a)", "A (y/a)", "Other…"]);
    }

    #[test]
    fn a_connection_is_called_by_what_it_is_and_not_by_its_entry() {
        let mut s = state(&["chatgpt", "ollama"]);
        // Somebody's own server came first, and OpenAI got another id.
        s.config.providers.push(server("openai", "http://openai.lan:8080/v1"));
        s.config.providers.push(Provider { id: "openai-2".into(), ..freesky_providers::service("openai").unwrap() });
        let gemini = freesky_providers::service("gemini").unwrap();
        s.config.providers.push(Provider { key_env: Some("GEMINI_KEY".into()), ..gemini });
        let view = View::of(&s);
        let called: Vec<_> = view.connected.iter().map(|row| (row.name.as_str(), row.about.as_str())).collect();
        assert_eq!(
            called,
            [
                ("ChatGPT", "ChatGPT plan"),
                ("Ollama", "On this computer"),
                ("openai", "openai.lan:8080"),
                ("OpenAI", "API key"),
                ("Gemini", "API key from GEMINI_KEY"),
            ]
        );
        assert_eq!(view.to_connect, ["anthropic", "openrouter", "lmstudio"]);
        assert_eq!(host("https://me:secret@ai.example.org/v1"), "ai.example.org");
    }

    #[test]
    fn every_service_is_one_the_core_knows() {
        for service in SERVICES {
            let provider = freesky_providers::service(service.id).unwrap();
            assert_eq!(service_of(&provider), Some(service));
            assert_eq!(service.way == Way::Nothing, provider.keyless, "{}", service.id);
            assert!(service.way != Way::Key || service.key_page().is_some(), "{}", service.id);
        }
    }

    #[test]
    fn a_provider_without_a_list_says_why_and_what_may_help() {
        let mut s = state(&["openai", "ollama"]);
        s.config.providers.push(server("mine", "http://mine:1/v1"));
        s.sent(&Command::ListModels { provider: "openai".into() });
        assert_eq!(View::of(&s).connected[0].about, "API key. Asking for its models…");
        for id in ["openai", "ollama", "mine"] {
            s.apply_event(Event::Models { provider: id.into(), models: vec![], error: Some("No.".into()) }, 0);
        }
        let rows = View::of(&s).connected;
        assert!(rows.iter().all(|row| row.failed && row.about == "No."));
        assert!(matches!(&rows[0].renew, Some(Target::Service(service)) if service.id == "openai"));
        assert_eq!(rows[1].renew, None, "there is no key to change");
        assert_eq!(rows[2].renew, Some(Target::Server("http://mine:1/v1".into())));
    }

    #[test]
    fn a_test_is_about_the_model_that_is_chosen_now() {
        let mut s = state(&["openai"]);
        s.config.agent = ModelRef { provider: "openai".into(), model: "a".into(), coordinates: None };
        s.sent(&Command::TestProvider { provider: "openai".into(), model: "a".into() });
        let row = View::of(&s).tasks;
        assert_eq!((row.about.as_str(), row.can_test), (strings::TESTING, false));
        for (error, about) in [(Some("It cannot see."), "It cannot see."), (None, "It works, and answered in 1.2 s.")] {
            let result = TestResult { error: error.map(String::from), latency_ms: 1240 };
            s.tests.insert(("openai".into(), "a".into()), Some(result));
            assert_eq!(View::of(&s).tasks.about, about);
        }
        s.config.agent.model = "b".into();
        assert_eq!(View::of(&s).tasks.about, strings::purpose_about(Purpose::Tasks));
    }

    #[test]
    fn choosing_changes_one_purpose_and_keeps_what_was_set_by_hand() {
        let mut config = state(&["openai"]).config;
        assert!(!is_ready(&config));
        choose(&mut config, Purpose::Tasks, Some(("openai".into(), "a".into())));
        assert!(is_ready(&config) && config.transcriber.is_none() && config.live.is_none());
        config.agent.coordinates = Some(CoordinateSpace::Pixels);
        choose(&mut config, Purpose::Tasks, Some(("openai".into(), "a".into())));
        choose(&mut config, Purpose::Tasks, None);
        assert_eq!((config.agent.model.as_str(), config.agent.coordinates), ("a", Some(CoordinateSpace::Pixels)));
        choose(&mut config, Purpose::Tasks, Some(("openai".into(), "b".into())));
        assert_eq!(config.agent.coordinates, None);

        choose(&mut config, Purpose::Listening, Some(("openai".into(), "ear".into())));
        assert_eq!(chosen(&config, Purpose::Listening).unwrap().model, "ear");
        choose(&mut config, Purpose::Listening, None);
        assert_eq!(config.transcriber, None);
        config.providers.clear();
        assert!(!is_ready(&config), "its provider is gone");
    }
}
