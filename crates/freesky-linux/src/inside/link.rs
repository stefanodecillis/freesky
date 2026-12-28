//! The browser's own way in, the DevTools protocol, over one socket for all its tabs.

use std::{
    collections::HashMap,
    io::ErrorKind,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_tungstenite::tungstenite::Message;

use crate::error::{Result, failed, lost};

/// Longer than a page may be busy, shorter than the core waits.
const PATIENCE: Duration = Duration::from_secs(4);
/// The browser asks the user, who may be anywhere.
const CONSENT: Duration = Duration::from_secs(90);

/// Something that nobody has asked about.
#[derive(Debug)]
pub struct News {
    /// The tab or frame it is about, in the terms of the connection.
    pub session: Option<String>,
    pub method: String,
    pub params: Value,
}

type Answers = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value>>>>>;

pub struct Link {
    outgoing: mpsc::UnboundedSender<Message>,
    answers: Answers,
    next: AtomicU64,
    ended: watch::Receiver<bool>,
}

impl Link {
    /// Waits until the user has allowed it in the browser.
    pub async fn connect(port: u16, path: &str) -> Result<(Self, mpsc::UnboundedReceiver<News>)> {
        let address = format!("ws://127.0.0.1:{port}{path}");
        let connecting = tokio::time::timeout(CONSENT, tokio_tungstenite::connect_async(address)).await;
        let refused = "the user has not allowed it. The browser asks them \"Allow remote debugging?\"";
        let (socket, _) = connecting.map_err(|_| failed(refused))?.map_err(|error| match error {
            tokio_tungstenite::tungstenite::Error::Io(error) if error.kind() == ErrorKind::ConnectionRefused => {
                failed("the browser is not open any more")
            }
            _ => failed(refused),
        })?;
        let (mut sink, mut stream) = socket.split();
        let (outgoing, mut queue) = mpsc::unbounded_channel::<Message>();
        let (news, receiver) = mpsc::unbounded_channel();
        let (over, ended) = watch::channel(false);
        let answers = Answers::default();
        tokio::spawn(async move {
            while let Some(message) = queue.recv().await {
                if sink.send(message).await.is_err() {
                    break;
                }
            }
            let _ = sink.close().await;
        });
        tokio::spawn({
            let answers = answers.clone();
            async move {
                while let Some(Ok(message)) = stream.next().await {
                    let Message::Text(text) = message else { continue };
                    let Ok(mut message) = serde_json::from_str::<Value>(&text) else { continue };
                    if let Some(id) = message["id"].as_u64() {
                        if let Some(answer) = answers.lock().unwrap().remove(&id) {
                            let _ = answer.send(answer_in(&mut message));
                        }
                    } else if let Some(method) = message["method"].as_str() {
                        let (method, session) = (method.to_owned(), message["sessionId"].as_str().map(str::to_owned));
                        let _ = news.send(News { session, method, params: message["params"].take() });
                    }
                }
                let _ = over.send(true);
                answers.lock().unwrap().clear();
            }
        });
        Ok((Self { outgoing, answers, next: AtomicU64::new(1), ended }, receiver))
    }

    pub fn has_ended(&self) -> bool {
        *self.ended.borrow()
    }

    pub async fn call(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value> {
        let answer = self.ask(session, method, params)?;
        match tokio::time::timeout(PATIENCE, answer).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => Err(lost("the browser has ended the connection")),
            Err(_) => Err(failed("the page does not react")),
        }
    }

    /// For what nobody waits for.
    pub fn tell(&self, session: Option<&str>, method: &str, params: Value) {
        let _ = self.ask(session, method, params);
    }

    pub fn ask(&self, session: Option<&str>, method: &str, params: Value) -> Result<oneshot::Receiver<Result<Value>>> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut message = json!({"id": id, "method": method, "params": params});
        if let Some(session) = session {
            message["sessionId"] = session.into();
        }
        let (sender, receiver) = oneshot::channel();
        self.answers.lock().unwrap().insert(id, sender);
        let gone = |_| lost("the browser has ended the connection");
        self.outgoing.send(Message::Text(message.to_string().into())).map_err(gone)?;
        if self.has_ended() {
            self.answers.lock().unwrap().remove(&id);
            return Err(lost("the browser has ended the connection"));
        }
        Ok(receiver)
    }
}

fn answer_in(message: &mut Value) -> Result<Value> {
    match message["error"]["message"].as_str() {
        Some(error) => Err(failed(error)),
        None => Ok(message["result"].take()),
    }
}
