//! The icon in the tray, with the options. Desktops without a tray, such as GNOME as it comes, do
//! not show it; there the same options are in the menu of the bar's text field.

use std::{cell::RefCell, sync::mpsc, thread};

use futures_util::{Stream, stream};
use ksni::{MenuItem, blocking::TrayMethods, menu::StandardItem};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use crate::{state::ViewState, strings, style};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayChoice {
    Toggle,
    Stop,
    ShowAnswer,
    CopyAnswer,
    Settings,
    FirstRun,
    Quit,
}

/// What the menu depends on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct View {
    bar_open: bool,
    active: bool,
    has_answer: bool,
    last_task: Option<String>,
}

struct Item {
    view: View,
    choices: UnboundedSender<TrayChoice>,
}

impl Item {
    fn entry(&self, label: &str, choice: TrayChoice) -> MenuItem<Self> {
        let activate = Box::new(move |item: &mut Self, _| {
            let _ = item.choices.send(choice);
        });
        StandardItem { label: label.into(), activate, ..Default::default() }.into()
    }
}

impl ksni::Tray for Item {
    fn id(&self) -> String {
        strings::APP_ID.into()
    }

    fn title(&self) -> String {
        strings::APP_NAME.into()
    }

    fn icon_name(&self) -> String {
        format!("{}-symbolic", strings::APP_ID)
    }

    fn icon_theme_path(&self) -> String {
        style::icon_directory().to_string_lossy().into_owned()
    }

    fn activate(&mut self, _: i32, _: i32, _: Option<String>) {
        let _ = self.choices.send(TrayChoice::Toggle);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let View { bar_open, active, has_answer, last_task } = self.view.clone();
        let mut items =
            vec![self.entry(if bar_open { strings::MENU_HIDE } else { strings::MENU_SHOW }, TrayChoice::Toggle)];
        if active {
            items.push(self.entry(strings::MENU_STOP, TrayChoice::Stop));
        }
        if has_answer {
            items.push(self.entry(strings::MENU_LAST_ANSWER, TrayChoice::ShowAnswer));
        }
        if has_answer {
            items.push(self.entry(strings::MENU_COPY_ANSWER, TrayChoice::CopyAnswer));
        }
        if let Some(label) = last_task {
            items.push(MenuItem::Separator);
            // Not a mnemonic, should there be an underscore in it.
            let label = label.replace('_', "__");
            items.push(StandardItem { label, enabled: false, ..Default::default() }.into());
        }
        items.push(MenuItem::Separator);
        items.push(self.entry(strings::MENU_SETTINGS, TrayChoice::Settings));
        items.push(self.entry(strings::MENU_FIRST_RUN, TrayChoice::FirstRun));
        items.push(MenuItem::Separator);
        items.push(self.entry(strings::MENU_QUIT, TrayChoice::Quit));
        items
    }
}

/// Lives on a thread of its own: the session bus may take its time.
pub struct Tray {
    views: mpsc::Sender<View>,
    shown: RefCell<View>,
}

impl Tray {
    /// It appears as soon as there is a tray, which may be later than FreeSky.
    pub fn start() -> (Self, impl Stream<Item = TrayChoice> + Unpin) {
        let (views, changes) = mpsc::channel();
        let (choices, chosen) = unbounded_channel();
        thread::spawn(move || {
            let item = Item { view: View::default(), choices };
            let handle = match item.assume_sni_available(true).spawn() {
                Ok(handle) => handle,
                Err(error) => return eprintln!("freesky: no icon in the tray: {error}"),
            };
            for view in changes {
                handle.update(|item| item.view = view);
            }
            handle.shutdown().wait();
        });
        let chosen = stream::unfold(chosen, |mut chosen| async { Some((chosen.recv().await?, chosen)) });
        (Self { views, shown: RefCell::default() }, Box::pin(chosen))
    }

    pub fn render(&self, state: &ViewState) {
        let view = View {
            bar_open: state.panel_visible,
            active: state.is_task_active() || state.is_capturing(),
            has_answer: state.last_answer.is_some(),
            last_task: state.last_task(),
        };
        if self.shown.replace(view.clone()) != view {
            let _ = self.views.send(view);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ksni::Tray as _;

    #[test]
    fn the_menu_offers_what_there_is_to_do() {
        let (choices, mut chosen) = unbounded_channel();
        let mut item = Item { view: View::default(), choices };
        let labels = |item: &Item| -> Vec<String> {
            let label = |entry| match entry {
                MenuItem::Standard(entry) => Some(entry.label),
                _ => None,
            };
            item.menu().into_iter().filter_map(label).collect()
        };
        assert_eq!(labels(&item), ["Show FreeSky", "Settings", "First-run setup", "Quit"]);
        item.view = View { bar_open: true, active: true, has_answer: true, last_task: Some("Last task: a_b".into()) };
        assert_eq!(
            labels(&item)[..5],
            ["Hide FreeSky", "Stop session", "Show last answer", "Copy last answer", "Last task: a__b"]
        );
        let Some(MenuItem::Standard(quit)) = item.menu().pop() else { panic!("no way to quit") };
        (quit.activate)(&mut item, None);
        assert_eq!(chosen.try_recv(), Ok(TrayChoice::Quit));
    }
}
