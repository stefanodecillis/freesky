//! Connecting a provider: by a key, by signing in with the browser, or by the address of a server.
//! Nothing is kept before the provider has answered.

use std::sync::Arc;

use freesky_api::{
    Config, Event,
    config::{ModelRef, Provider},
    model::{ModelError, ModelInfo, Purpose},
    platform::PlatformError,
    protocol::{ConnectStep, Connection},
};
use tokio_util::sync::CancellationToken;

use crate::{Shared, session::Msg, store::Trouble};

/// What the services have to say, apart from the models themselves.
#[async_trait::async_trait]
pub trait Services: Send + Sync {
    /// One of the services FreeSky knows.
    fn service(&self, id: &str) -> Option<Provider>;

    /// How people call it.
    fn name(&self, id: &str) -> String;

    /// What kind of server answers at an address as people write it.
    async fn find_server(&self, address: &str, key: Option<&str>) -> Result<Provider, ModelError>;

    /// Best first.
    async fn models(&self, provider: &Provider, key: Option<&str>) -> Result<Vec<ModelInfo>, ModelError>;

    /// The one to begin with.
    fn best(&self, models: &[ModelInfo], purpose: Purpose) -> Option<String>;

    /// A name for this computer that says nothing about it.
    fn new_host(&self) -> Result<String, ModelError>;

    /// `open` gets the page to show in the browser.
    async fn sign_in(
        &self,
        service: &str,
        host: &str,
        registration: Option<&str>,
        open: Box<dyn FnOnce(String) + Send>,
    ) -> Result<SignedIn, ModelError>;

    /// The key to use now, and what to keep instead of `secret` if it had to be renewed.
    async fn usable_key(&self, secret: &str) -> Result<(String, Option<String>), ModelError>;

    async fn sign_out(&self, secret: &str) -> Result<(), ModelError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedIn {
    /// For the credential store.
    pub secret: String,
    /// Not secret, and kept for the next time.
    pub registration: Option<String>,
}

/// It has answered, and its key is stored.
pub(crate) struct Connected {
    pub provider: Provider,
    pub models: Vec<ModelInfo>,
}

pub(crate) fn begin(shared: &Arc<Shared>, to: Connection) -> CancellationToken {
    let cancel = CancellationToken::new();
    let (shared, over) = (shared.clone(), cancel.clone());
    tokio::spawn(async move {
        let result = tokio::select! {
            biased;
            () = over.cancelled() => return,
            result = connect(&shared, &to) => result,
        };
        match result {
            Ok(connected) => shared.tell(Msg::Connected(connected, over)),
            Err((message, hint)) => shared.connecting(ConnectStep::Failed { message, hint }),
        }
    });
    cancel
}

async fn connect(shared: &Arc<Shared>, to: &Connection) -> Result<Connected, Trouble> {
    let services = &shared.services;
    let given = |key: &Option<String>| key.as_deref().map(str::trim).filter(|key| !key.is_empty()).map(String::from);
    let (mut provider, secret) = match to {
        Connection::Service { service, key } => {
            let provider = services.service(service);
            let provider = provider.ok_or_else(|| (format!("FreeSky does not know \"{service}\"."), None))?;
            let secret = match given(key) {
                Some(key) => Some(key),
                None if provider.keyless => None,
                None => Some(sign_in(shared, service).await?),
            };
            (provider, secret)
        }
        Connection::Server { address, key } => {
            shared.connecting(ConnectStep::Checking);
            let key = given(key);
            let found = services.find_server(address, key.as_deref()).await;
            (found.map_err(|error| server_trouble(&error, key.is_some()))?, key)
        }
    };
    shared.connecting(ConnectStep::Checking);
    let with_key = secret.is_some();
    let failed = |error: ModelError| match to {
        Connection::Service { service, .. } => service_trouble(&error, &services.name(service), &provider),
        Connection::Server { .. } => server_trouble(&error, with_key),
    };
    let mut secret = secret;
    let key = match &secret {
        Some(kept) if provider.account.is_some() => {
            let (key, renewed) = services.usable_key(kept).await.map_err(failed)?;
            // The one before is worth nothing any more.
            secret = renewed.or(secret);
            Some(key)
        }
        key => key.clone(),
    };
    let models = services.models(&provider, key.as_deref()).await.map_err(failed)?;
    if models.is_empty() {
        let hint = "FreeSky needs a model that sees pictures and can use tools.";
        return Err(("It offers no model that FreeSky can use.".into(), Some(hint.into())));
    }
    provider.id = place_for(&shared.config(), &provider);
    if let Some(secret) = &secret {
        shared.secrets.set(&provider.id, secret).await.map_err(|error| not_stored(&error))?;
    }
    Ok(Connected { provider, models })
}

async fn sign_in(shared: &Arc<Shared>, service: &str) -> Result<String, Trouble> {
    let services = &shared.services;
    let name = services.name(service);
    let failed = |error: ModelError| (format!("{name}: {error}."), Some("Try again, or use another account.".into()));
    let mut accounts = shared.store.accounts();
    if accounts.host.is_empty() {
        accounts.host = services.new_host().map_err(failed)?;
        // It has to be the same one next time.
        shared.store.save_accounts(&accounts).map_err(|e| (format!("The settings could not be saved: {e}."), None))?;
    }
    let known = accounts.registrations.get(service).cloned();
    let open = {
        let shared = shared.clone();
        Box::new(move |url| shared.connecting(ConnectStep::Browser { url }))
    };
    let signed_in = services.sign_in(service, &accounts.host, known.as_deref(), open).await;
    if signed_in.is_err() && known.is_some() {
        // It may be of another account, or gone. The next attempt begins from the start.
        accounts.registrations.remove(service);
        let _ = shared.store.save_accounts(&accounts);
    }
    let signed_in = signed_in.map_err(failed)?;
    if let Some(registration) = signed_in.registration {
        accounts.registrations.insert(service.into(), registration);
        let _ = shared.store.save_accounts(&accounts);
    }
    Ok(signed_in.secret)
}

/// Whoever connects the same thing again means the same entry.
fn place_for(config: &Config, new: &Provider) -> String {
    let same = |old: &&Provider| old.base_url == new.base_url && old.account == new.account;
    // A server may be there once for each format, from before one entry could speak them all.
    let same = config.providers.iter().filter(same).find(|old| old.style == new.style);
    if let Some(old) = same {
        return old.id.clone();
    }
    let free = |id: &String| config.providers.iter().all(|old| old.id != *id);
    let numbered = (2..).map(|n| format!("{}-{n}", new.id));
    std::iter::once(new.id.clone()).chain(numbered).find(free).expect("some number is free")
}

/// Puts it into the settings, and to work where nothing else is chosen.
pub(crate) fn add(config: &mut Config, services: &dyn Services, connected: &Connected) {
    let Connected { provider, models } = connected;
    match config.providers.iter_mut().find(|old| old.id == provider.id) {
        Some(old) => *old = provider.clone(),
        None => config.providers.push(provider.clone()),
    }
    let missing = |chosen: Option<&ModelRef>| {
        chosen.is_none_or(|chosen| {
            let is_known = |provider: &Provider| provider.id == chosen.provider;
            chosen.model.is_empty() || !(chosen.is_on_device() || config.providers.iter().any(is_known))
        })
    };
    let choose = |purpose| {
        let model = services.best(models, purpose)?;
        Some(ModelRef { provider: provider.id.clone(), model, coordinates: None })
    };
    let (tasks, listening, voice) =
        (missing(Some(&config.agent)), missing(config.transcriber.as_ref()), missing(config.live.as_ref()));
    if tasks && let Some(model) = choose(Purpose::Tasks) {
        config.agent = model;
    }
    if listening && let Some(model) = choose(Purpose::Listening) {
        config.transcriber = Some(model);
    }
    if voice && let Some(model) = choose(Purpose::Voice) {
        config.live = Some(model);
    }
}

/// Takes it out of the settings, and out of whatever it was chosen for.
pub(crate) fn remove(config: &mut Config, id: &str) {
    config.providers.retain(|provider| provider.id != id);
    if config.agent.provider == id {
        config.agent = ModelRef::default();
    }
    config.live.take_if(|model| model.provider == id);
    config.transcriber.take_if(|model| model.provider == id);
}

pub(crate) fn forget(shared: &Arc<Shared>, provider: Provider) {
    let shared = shared.clone();
    tokio::spawn(async move {
        let secret = shared.secrets.get(&provider.id).await.ok().flatten();
        // First, so that it does not hit what is stored if the user connects it again at once.
        if let Err(error) = shared.secrets.delete(&provider.id).await {
            let hint = "Unlock the system's credential store and try again.";
            let message = format!("The key for {} could not be deleted: {error}.", shared.called(&provider.id));
            shared.events.problem((message, Some(hint.into())));
        }
        if provider.account.is_some()
            && let Some(secret) = secret
            && shared.services.sign_out(&secret).await.is_err()
        {
            let name = shared.services.name(&provider.id);
            let hint = format!("FreeSky is signed out here. To be sure, remove it in the settings of {name} too.");
            shared.events.problem((format!("{name} could not be told."), Some(hint)));
        }
    });
}

pub(crate) fn list(shared: &Arc<Shared>, id: String) {
    let shared = shared.clone();
    tokio::spawn(async move {
        let found = shared.config().providers.iter().find(|provider| provider.id == id).cloned();
        let result = match &found {
            None => Err(("It is not connected any more.".to_string(), None)),
            Some(provider) => match shared.key(provider).await {
                Ok(key) => shared
                    .services
                    .models(provider, key.as_deref())
                    .await
                    .map_err(|error| shared.trouble(&error, &provider.id)),
                Err(trouble) => Err(trouble),
            },
        };
        let (models, error) = match result {
            Ok(models) => (models, None),
            Err((message, _)) => (vec![], Some(message)),
        };
        shared.events.emit(Event::Models { provider: id, models, error });
    });
}

fn not_stored(error: &PlatformError) -> Trouble {
    let hint = "Unlock the system's credential store and try again.";
    (format!("The key could not be stored: {error}."), Some(hint.into()))
}

fn service_trouble(error: &ModelError, name: &str, provider: &Provider) -> Trouble {
    match error {
        ModelError::Unauthorized if provider.account.is_none() => {
            (format!("{name} does not accept this key."), Some("Copy it again, from its beginning to its end.".into()))
        }
        ModelError::Network(_) if provider.keyless => {
            (format!("{name} is not running on this computer."), Some(format!("Start {name}, then try again.")))
        }
        ModelError::Network(_) => (format!("{name} cannot be reached."), Some("Check the internet connection.".into())),
        ModelError::NoCredit(_) if provider.account.is_some() => {
            (format!("{name}: {error}."), Some("Connect another account, or something else.".into()))
        }
        error => (format!("{name}: {error}."), None),
    }
}

fn server_trouble(error: &ModelError, with_key: bool) -> Trouble {
    match error {
        ModelError::Unauthorized if with_key => {
            ("The server does not accept this key.".into(), Some("Check that the whole key is there.".into()))
        }
        ModelError::Unauthorized => {
            ("The server wants a key.".into(), Some("Enter the key it was set up with.".into()))
        }
        ModelError::BadRequest(_) => (
            "This is no address of a server.".into(),
            Some("It looks like my-server:8080 or https://ai.example.org.".into()),
        ),
        ModelError::Network(_) => {
            let hint = "Check the address, that the server is running, and that this computer is in its network.";
            ("Nothing answers at this address.".into(), Some(hint.into()))
        }
        error => (format!("The server cannot be used: {error}."), None),
    }
}
