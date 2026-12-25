use std::fmt::Display;

use freesky_api::platform::PlatformError;

pub type Result<T> = std::result::Result<T, PlatformError>;

pub fn failed(message: impl Display) -> PlatformError {
    PlatformError::Failed { message: message.to_string() }
}

pub fn unsupported(what: impl Into<String>) -> PlatformError {
    PlatformError::Unsupported { what: what.into() }
}

pub fn lost(reason: impl Into<String>) -> PlatformError {
    PlatformError::SessionLost { reason: reason.into() }
}

/// Says what was being attempted when something underneath failed.
pub trait Context<T> {
    fn context(self, what: &str) -> Result<T>;
}

impl<T, E: Display> Context<T> for std::result::Result<T, E> {
    fn context(self, what: &str) -> Result<T> {
        self.map_err(|error| failed(format!("{what}: {error}")))
    }
}
