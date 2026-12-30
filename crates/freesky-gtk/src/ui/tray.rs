//! The icon in the tray, with the options. Desktops without a tray, such as GNOME as it comes, do
//! not show it; there the same options are in the menu of the bar's text field.

use std::{cell::RefCell, sync::mpsc, thread};

use futures_util::{Stream, stream};
use ksni::{
    MenuItem,
    blocking::TrayMethods,
    menu::{StandardItem, Submenu},
};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use crate::{state::ViewState, strings, style, ui::updates::UpdateChoice};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayChoice {
    Toggle,
    Stop,
    ShowAnswer,
    CopyAnswer,
    Settings,
    FirstRun,
    Look,
    Restart,
    Quit,
}

/// What the menu depends on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct View {
    bar_open: bool,
    active: bool,
    has_answer: bool,
    can_copy: bool,
    /// How it ended, and what was done.
    last_task: Option<Vec<String>>,
    /// What can be done about a new version.
    update: Option<UpdateChoice>,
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
        let View { bar_open, active, has_answer, can_copy, last_task, update } = self.view.clone();
        let mut items =
            vec![self.entry(if bar_open { strings::MENU_HIDE } else { strings::MENU_SHOW }, TrayChoice::Toggle)];
        if active {
            items.push(self.entry(strings::MENU_STOP, TrayChoice::Stop));
        }
        if has_answer {
            items.push(self.entry(strings::MENU_LAST_ANSWER, TrayChoice::ShowAnswer));
        }
        if can_copy {
            items.push(self.entry(strings::MENU_COPY_ANSWER, TrayChoice::CopyAnswer));
        }
        if let Some(lines) = last_task {
            // Not mnemonics, should there be underscores in them.
            let line =
                |text: &String| StandardItem { label: text.replace('_', "__"), enabled: false, ..Default::default() };
            let mut submenu: Vec<MenuItem<Self>> = lines.iter().map(|text| line(text).into()).collect();
            if submenu.len() > 1 {
                submenu.insert(1, MenuItem::Separator);
            }
            items.push(MenuItem::Separator);
            items.push(Submenu { label: strings::MENU_LAST_TASK.into(), submenu, ..Default::default() }.into());
        }
        items.push(MenuItem::Separator);
        items.push(self.entry(strings::MENU_SETTINGS, TrayChoice::Settings));
        items.push(self.entry(strings::MENU_FIRST_RUN, TrayChoice::FirstRun));
        items.extend(update.map(|choice| match choice {
            UpdateChoice::Look => self.entry(strings::MENU_CHECK_UPDATES, TrayChoice::Look),
            UpdateChoice::Restart => self.entry(strings::MENU_RESTART, TrayChoice::Restart),
        }));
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
            has_answer: state.can_show_last_answer(),
            can_copy: state.last_answer.is_some(),
            last_task: state.last_task(),
            update: state.update_choice(),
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
                MenuItem::Submenu(entry) => Some(entry.label),
                _ => None,
            };
            item.menu().into_iter().filter_map(label).collect()
        };
        assert_eq!(labels(&item), ["Show FreeSky", "Settings", "First-run setup", "Quit"]);
        item.view = View {
            bar_open: true,
            active: true,
            has_answer: true,
            can_copy: true,
            last_task: Some(vec!["Sent a_b.".into(), "Click".into()]),
            update: Some(UpdateChoice::Look),
        };
        assert_eq!(
            labels(&item)[..5],
            ["Hide FreeSky", "Stop session", "Show last answer", "Copy last answer", "Last task"]
        );
        assert_eq!(labels(&item)[7..], ["Check for updates", "Quit"]);
        item.view.update = Some(UpdateChoice::Restart);
        assert_eq!(labels(&item)[7..], ["Restart to update", "Quit"]);
        let details = item.menu().into_iter().find_map(|entry| match entry {
            MenuItem::Submenu(entry) => Some(entry.submenu.len()),
            _ => None,
        });
        assert_eq!(details, Some(3), "how it ended, a line, and what was done");
        let Some(MenuItem::Standard(quit)) = item.menu().pop() else { panic!("no way to quit") };
        (quit.activate)(&mut item, None);
        assert_eq!(chosen.try_recv(), Ok(TrayChoice::Quit));
    }
}
