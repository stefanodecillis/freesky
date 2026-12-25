//! API keys in the desktop's keyring, through the Secret Service.

use std::collections::HashMap;

use async_trait::async_trait;
use freesky_api::platform::SecretStore;
use oo7::dbus::{Collection, Service};

use crate::error::{Result, failed};

/// GNOME Keyring, KWallet, KeePassXC, or whatever else provides the Secret Service.
/// There is no fallback: without one of those, keys are not kept at all.
#[derive(Default)]
pub struct Keyring;

fn attributes(name: &str) -> HashMap<&'static str, String> {
    HashMap::from([("application", "freesky".to_owned()), ("key", name.to_owned())])
}

fn missing() -> freesky_api::platform::PlatformError {
    failed(
        "no keyring is running, so there is nowhere safe to keep an API key. \
         Install one (gnome-keyring, KWallet or KeePassXC), \
         or set `key_env` for this provider to read its key from an environment variable",
    )
}

fn problem(error: oo7::dbus::Error) -> freesky_api::platform::PlatformError {
    match error {
        oo7::dbus::Error::Dismissed => failed("the keyring stayed locked"),
        other => failed(format!("the keyring refused: {other}")),
    }
}

async fn collection() -> Result<Collection> {
    // Encrypted between us and the keyring, so that others on the bus see nothing.
    let service = Service::new().await.map_err(|_| missing())?;
    let collection = match service.default_collection().await {
        Ok(collection) => collection,
        Err(oo7::dbus::Error::NotFound(_)) => {
            let create = service.with_alias_or_create("default", Service::DEFAULT_COLLECTION, None);
            create.await.map_err(problem)?
        }
        Err(_) => return Err(missing()),
    };
    if collection.is_locked().await.map_err(problem)? {
        collection.unlock(None).await.map_err(problem)?;
    }
    Ok(collection)
}

#[async_trait]
impl SecretStore for Keyring {
    async fn get(&self, name: &str) -> Result<Option<String>> {
        let items = collection().await?.search_items(&attributes(name)).await.map_err(problem)?;
        let Some(item) = items.first() else { return Ok(None) };
        let secret = item.secret().await.map_err(problem)?;
        let text = String::from_utf8(secret.as_bytes().to_vec());
        text.map(Some).map_err(|_| failed("the keyring holds something else under this name"))
    }

    async fn set(&self, name: &str, value: &str) -> Result<()> {
        let label = format!("FreeSky: {name}");
        let store = collection().await?;
        store.create_item(&label, &attributes(name), value, true, None).await.map(drop).map_err(problem)
    }

    async fn delete(&self, name: &str) -> Result<()> {
        for item in collection().await?.search_items(&attributes(name)).await.map_err(problem)? {
            item.delete(None).await.map_err(problem)?;
        }
        Ok(())
    }
}
