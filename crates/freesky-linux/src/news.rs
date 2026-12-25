//! What applications say by themselves: where the keyboard focus went, and which of
//! their windows came to the front.

use std::{collections::HashMap, sync::Arc};

use atspi::{
    ObjectRef, ObjectRefOwned, Role,
    proxy::accessible::ObjectRefExt,
    zbus::{self, MatchRule, MessageStream, message::Type},
};
use futures_util::{Stream, StreamExt, stream};
use tokio::sync::{OnceCell, mpsc, oneshot, watch};

/// The focused control and everything around it, from the inside out.
pub type Chain = Vec<(ObjectRefOwned, Role)>;

/// Asks the task that receives the events. It answers only after it has taken note of
/// every event that came in before the question.
#[derive(Clone)]
pub struct News {
    ask: mpsc::Sender<Question>,
    /// The application whose focus moved last.
    moved: watch::Receiver<String>,
}

/// Everything one application has said so far.
#[derive(Clone, Default)]
pub struct AppNews {
    /// Grows with every event. The same number twice means that nothing has happened.
    pub count: u64,
    pub focus: Option<Focus>,
    /// The whole window has been searched for the focus, before the first event.
    pub searched: bool,
    /// Windows without a name that came to the front: menus, in toolkits where a menu is
    /// a window. Whether they are still there has to be asked.
    pub floating: Vec<ObjectRefOwned>,
}

#[derive(Clone)]
pub struct Focus {
    pub node: ObjectRefOwned,
    /// Looked up once for each time the focus moves.
    pub chain: Arc<OnceCell<Chain>>,
    /// The popups that are open around it, from the inside out. Likewise.
    pub popups: Arc<OnceCell<Vec<ObjectRefOwned>>>,
}

impl Focus {
    fn on(node: ObjectRefOwned) -> Self {
        Self { node, chain: Arc::default(), popups: Arc::default() }
    }
}

enum Question {
    Of(String, oneshot::Sender<AppNews>),
    /// Somebody found the focus by searching. Only counts if it has not moved since.
    Found {
        app: String,
        node: Option<ObjectRefOwned>,
        count: u64,
    },
    /// A window came to the front, and this is whether it is only a menu.
    Looked {
        app: String,
        node: ObjectRefOwned,
        floats: bool,
    },
}

#[derive(Default)]
struct App {
    news: AppNews,
    /// Windows that are being looked at. Until that is known, nobody gets an answer.
    looking: usize,
    waiting: Vec<oneshot::Sender<AppNews>>,
}

struct Event {
    kind: Kind,
    app: String,
    node: ObjectRefOwned,
    gained: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Focused,
    Active,
}

impl News {
    pub async fn follow(bus: &zbus::Connection) -> Option<Self> {
        let events =
            stream::select(events(bus, "focused", Kind::Focused).await?, events(bus, "active", Kind::Active).await?);
        let (sender, questions) = mpsc::channel(64);
        let (moving, moved) = watch::channel(String::new());
        tokio::spawn(listen(bus.clone(), events.boxed(), questions, sender.downgrade(), moving));
        Some(Self { ask: sender, moved })
    }

    pub async fn of(&self, app: &str) -> Option<AppNews> {
        let (sender, answer) = oneshot::channel();
        self.ask.send(Question::Of(app.to_owned(), sender)).await.ok()?;
        answer.await.ok()
    }

    pub fn is_alive(&self) -> bool {
        !self.ask.is_closed()
    }

    /// Waits until the focus moves in any application, and says in which.
    pub async fn moved(&mut self) -> Option<String> {
        self.moved.changed().await.ok()?;
        Some(self.moved.borrow_and_update().clone())
    }

    pub async fn found(&self, app: &str, node: Option<ObjectRefOwned>, count: u64) {
        let _ = self.ask.send(Question::Found { app: app.to_owned(), node, count }).await;
    }
}

async fn events(bus: &zbus::Connection, state: &str, kind: Kind) -> Option<impl Stream<Item = Event> + use<>> {
    let registry = Some("org.a11y.atspi.Registry");
    let name = format!("object:state-changed:{state}");
    // Some toolkits send nothing unless somebody has registered for it.
    let _ = bus.call_method(registry, "/org/a11y/atspi/registry", registry, "RegisterEvent", &(name.as_str())).await;
    let rule = MatchRule::builder().msg_type(Type::Signal).interface("org.a11y.atspi.Event.Object").ok()?;
    let rule = rule.member("StateChanged").ok()?.add_arg(state).ok()?.build();
    let messages = MessageStream::for_match_rule(rule.to_owned(), bus, Some(512)).await.ok()?;
    Some(messages.filter_map(move |message| async move {
        let message = message.ok()?;
        let header = message.header();
        let (sender, path) = (header.sender()?.to_owned(), header.path()?.to_owned());
        let gained = gained(&message)?;
        let app = sender.to_string();
        Some(Event { kind, app, node: ObjectRef::new(sender, path).into(), gained })
    }))
}

/// Whether the state was gained or lost. Toolkits end this message with different
/// things, so only what they agree on is looked at.
fn gained(message: &zbus::Message) -> Option<bool> {
    let body = message.body();
    let fields: zbus::zvariant::Structure = body.deserialize().ok()?;
    match fields.fields().get(1)? {
        zbus::zvariant::Value::I32(value) => Some(*value == 1),
        _ => None,
    }
}

async fn listen(
    bus: zbus::Connection,
    mut events: impl Stream<Item = Event> + Unpin,
    mut questions: mpsc::Receiver<Question>,
    back: mpsc::WeakSender<Question>,
    moving: watch::Sender<String>,
) {
    let mut apps: HashMap<String, App> = HashMap::new();
    loop {
        tokio::select! {
            // The order is the point: a question is answered when no event is left.
            biased;
            event = events.next() => {
                // The connection is gone. Without this task everybody notices.
                let Some(event) = event else { return };
                if event.kind == Kind::Focused && event.gained {
                    moving.send_replace(event.app.clone());
                }
                let app = apps.entry(event.app.clone()).or_default();
                if app.take(&event) && let Some(back) = back.upgrade() {
                    app.looking += 1;
                    tokio::spawn(look(bus.clone(), event.app, event.node, back));
                }
            }
            question = questions.recv() => match question {
                None => return,
                Some(Question::Of(app, answer)) => {
                    let app = apps.entry(app).or_default();
                    if app.looking == 0 {
                        let _ = answer.send(app.news.clone());
                    } else {
                        app.waiting.push(answer);
                    }
                }
                Some(Question::Found { app, node, count }) => {
                    let news = &mut apps.entry(app).or_default().news;
                    if news.count == count {
                        news.focus = node.map(Focus::on);
                        news.searched = true;
                    }
                }
                Some(Question::Looked { app, node, floats }) => apps.entry(app).or_default().looked(node, floats),
            },
        }
    }
}

impl App {
    /// Takes note of an event. `true` if its window has to be looked at.
    fn take(&mut self, event: &Event) -> bool {
        self.news.count += 1;
        match (event.kind, event.gained) {
            (Kind::Focused, true) => {
                self.news.focus = Some(Focus::on(event.node.clone()));
                self.news.searched = true;
            }
            // Losing it is said after gaining it elsewhere, by some.
            (Kind::Focused, false) => {
                if self.news.focus.as_ref().is_some_and(|focus| focus.node == event.node) {
                    self.news.focus = None;
                }
            }
            (Kind::Active, true) => return true,
            (Kind::Active, false) => self.news.floating.retain(|node| *node != event.node),
        }
        false
    }

    fn looked(&mut self, node: ObjectRefOwned, floats: bool) {
        self.looking = self.looking.saturating_sub(1);
        if floats && !self.news.floating.contains(&node) {
            self.news.count += 1;
            self.news.floating.push(node);
        }
        if self.looking == 0 {
            for answer in self.waiting.drain(..) {
                let _ = answer.send(self.news.clone());
            }
        }
    }
}

async fn look(bus: zbus::Connection, app: String, node: ObjectRefOwned, back: mpsc::Sender<Question>) {
    let floats = async {
        let proxy = node.as_accessible_proxy(&bus).await.ok()?;
        let (role, name) = tokio::join!(proxy.get_role(), proxy.name());
        Some(role.ok()? == Role::Window && name.unwrap_or_default().is_empty())
    };
    let floats = floats.await.unwrap_or(false);
    let _ = back.send(Question::Looked { app, node, floats }).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(path: &'static str) -> ObjectRefOwned {
        ObjectRef::new(":1.5".try_into().unwrap(), path.try_into().unwrap()).into()
    }

    fn event(kind: Kind, path: &'static str, gained: bool) -> Event {
        Event { kind, app: ":1.5".into(), node: node(path), gained }
    }

    #[test]
    fn events_are_read_from_every_toolkit() {
        let signal = || zbus::Message::signal("/a", "org.a11y.atspi.Event.Object", "StateChanged").unwrap();
        let nothing = zbus::zvariant::Value::from(0);
        let sender = (":1.5", zbus::zvariant::ObjectPath::try_from("/root").unwrap());
        // GTK 4 says who sent it, the others add properties.
        let gtk4 = signal().build(&("focused", 1, 0, &nothing, &sender)).unwrap();
        let others =
            signal().build(&("focused", 0, 0, &nothing, HashMap::<&str, zbus::zvariant::Value>::new())).unwrap();
        assert_eq!((gained(&gtk4), gained(&others)), (Some(true), Some(false)));
    }

    #[test]
    fn the_focus_is_wherever_it_was_last_said_to_be() {
        let mut app = App::default();
        app.take(&event(Kind::Focused, "/a", true));
        app.take(&event(Kind::Focused, "/b", true));
        app.take(&event(Kind::Focused, "/a", false));
        assert_eq!(app.news.focus.as_ref().unwrap().node, node("/b"));
        app.take(&event(Kind::Focused, "/b", false));
        assert!(app.news.focus.is_none());
        assert_eq!(app.news.count, 4, "every event counts, also those that change nothing");
    }

    #[test]
    fn nobody_is_answered_while_a_new_window_is_unknown() {
        let mut app = App::default();
        assert!(app.take(&event(Kind::Active, "/menu", true)));
        app.looking += 1;
        let (sender, mut answer) = oneshot::channel();
        app.waiting.push(sender);
        assert!(answer.try_recv().is_err());
        app.looked(node("/menu"), true);
        assert_eq!(answer.try_recv().unwrap().floating, [node("/menu")]);
        app.take(&event(Kind::Active, "/menu", false));
        assert!(app.news.floating.is_empty());
    }

    #[tokio::test]
    async fn a_question_waits_for_the_events_before_it() {
        // No bus is needed as long as no window has to be looked at.
        let (feed, events) = futures_util::stream::iter(
            (0..50).map(|n| event(Kind::Focused, if n % 2 == 0 { "/a" } else { "/b" }, true)),
        )
        .chain(stream::pending())
        .boxed()
        .into_future()
        .await;
        let mut app = App::default();
        app.take(&feed.unwrap());
        let mut events = events;
        // What `listen` does, without its connection.
        while let Some(Some(event)) = futures_util::FutureExt::now_or_never(events.next()) {
            app.take(&event);
        }
        assert_eq!((app.news.count, app.news.focus.unwrap().node), (50, node("/b")));
    }
}
