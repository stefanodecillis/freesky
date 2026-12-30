//! Listening on this computer itself, without a provider. It needs one download.

use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::model::{ModelError, Transcriber};

/// How far that is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum OnDevice {
    /// The processor is too old for it.
    #[default]
    Unsupported,
    Absent {
        bytes: u64,
    },
    Downloading {
        done: u64,
        bytes: u64,
        /// The connection is lost. It goes on by itself when that is back.
        waiting: bool,
    },
    Failed {
        why: SetupFault,
        /// For [`SetupFault::NoRoom`]: so many bytes have to be freed.
        needed: u64,
        bytes: u64,
    },
    Ready {
        bytes: u64,
    },
}

impl OnDevice {
    pub fn is_ready(self) -> bool {
        matches!(self, Self::Ready { .. })
    }
}

/// What the user has to do something about. A lost connection is not among it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupFault {
    NoRoom,
    /// It cannot be written.
    Disk,
    /// It is not what it should be, also not the second time.
    Damaged,
    /// Nobody offers it any more.
    Gone,
}

#[async_trait]
pub trait OnDeviceSpeech: Send + Sync {
    fn state(&self) -> watch::Receiver<OnDevice>;

    /// Downloads what is missing. Does nothing while that is under way or done, and begins again after a
    /// failure.
    fn install(&self);

    /// Gives a download up and removes what there is of it. What is complete stays.
    fn cancel(&self);

    /// Removes everything.
    fn remove(&self);

    /// For one conversation: what it needs is in memory until this is dropped.
    async fn transcriber(&self) -> Result<Arc<dyn Transcriber>, ModelError>;
}
