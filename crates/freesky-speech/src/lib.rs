//! Writes down what the user says, on their own computer: no provider, no key, and the recording stays here.
//!
//! It needs one file of 279 MB, which [`install`] downloads when the user has chosen this.

use std::{path::PathBuf, sync::Arc};

use async_trait::async_trait;
use freesky_api::{
    model::{ModelError, Transcriber},
    speech::{OnDevice, OnDeviceSpeech},
};
use tokio::{sync::watch, task::spawn_blocking};

mod engine;
mod install;
mod words;

use engine::Ear;
use install::{Installer, Pack, Site};

/// Granite Speech 5.0 470M TurboCTC by IBM, Apache 2.0, in the format of transcribe.cpp. The page says how to
/// make the same file, byte for byte, from the one of IBM.
fn pack() -> Pack {
    // Our own copy, with its licence beside it. It comes from huggingface.co/vladers/granite-speech-5.0-470m-turboctc-GGUF.
    let page = "https://github.com/stefanodecillis/freesky/releases/download/speech-granite-5.0-470m";
    let file = "granite-speech-5.0-470m-turboctc-Q4_K_M.gguf";
    Pack {
        url: format!("{page}/{file}"),
        sha256: "959646de88d43100a82459da1c0c9d3a2b1a7536b54338b9c4fc9535bdb30970".into(),
        bytes: 279_170_720,
        file: file.into(),
    }
}

/// `dir` is for nothing else. Must be called inside a tokio runtime.
pub fn start(dir: PathBuf) -> Arc<dyn OnDeviceSpeech> {
    if engine::can_listen() { Arc::new(Here(Installer::start(pack(), Site::at(dir)))) } else { Arc::new(TooOld) }
}

struct Here(Installer);

#[async_trait]
impl OnDeviceSpeech for Here {
    fn state(&self) -> watch::Receiver<OnDevice> {
        self.0.state()
    }

    fn install(&self) {
        self.0.install();
    }

    fn cancel(&self) {
        self.0.cancel();
    }

    fn remove(&self) {
        self.0.remove();
    }

    async fn transcriber(&self) -> Result<Arc<dyn Transcriber>, ModelError> {
        if !self.0.state().borrow().is_ready() {
            return Err(ModelError::BadRequest("it is not set up yet".into()));
        }
        let file = self.0.file().to_path_buf();
        if let Ok(Ok(ear)) = spawn_blocking(move || Ear::open(&file)).await {
            return Ok(Arc::new(ear));
        }
        // The disk may have lost some of it. If it is whole, a new one would not help either.
        let why = if self.0.is_whole().await { "there may be too little memory" } else { "the download is damaged" };
        Err(ModelError::Server(format!("the speech recognition did not start: {why}")))
    }
}

struct TooOld;

#[async_trait]
impl OnDeviceSpeech for TooOld {
    fn state(&self) -> watch::Receiver<OnDevice> {
        watch::channel(OnDevice::Unsupported).1
    }

    fn install(&self) {}

    fn cancel(&self) {}

    fn remove(&self) {}

    async fn transcriber(&self) -> Result<Arc<dyn Transcriber>, ModelError> {
        Err(ModelError::BadRequest("this computer's processor is too old for it".into()))
    }
}
