//! The page of the settings that shows what FreeSky knows about the user, and lets them change it.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use freesky_api::{Command, Config, protocol::MemoryEntry};
use gtk4::prelude::*;
use libadwaita::prelude::*;

use crate::{state::ViewState, strings};

/// Whose change the core has not answered yet.
#[derive(Clone, Copy, PartialEq)]
enum Waiting {
    New,
    Entry(u64),
}

pub struct MemoryPage {
    page: libadwaita::PreferencesPage,
    enabled: libadwaita::SwitchRow,
    known: libadwaita::PreferencesGroup,
    nothing: libadwaita::ActionRow,
    /// In the order of the entries, which only ever changes at its end.
    rows: RefCell<Vec<(MemoryEntry, libadwaita::EntryRow)>>,
    refused: gtk4::Label,
    add: libadwaita::EntryRow,
    forget: libadwaita::PreferencesGroup,
    waiting: Rc<Cell<Option<Waiting>>>,
    on_command: Rc<dyn Fn(Command)>,
    config: RefCell<Config>,
    /// What the core has told is being shown, so nobody has touched the switch.
    syncing: Cell<bool>,
    times_configured: Cell<u32>,
    times_remembered: Cell<u32>,
}

impl MemoryPage {
    pub fn new(on_command: Rc<dyn Fn(Command)>) -> Rc<Self> {
        let page = libadwaita::PreferencesPage::new();
        let enabled = libadwaita::SwitchRow::builder()
            .title(strings::MEMORY_ENABLED)
            .subtitle(strings::MEMORY_ENABLED_SUB)
            .build();
        let switch = libadwaita::PreferencesGroup::new();
        switch.add(&enabled);

        let known = libadwaita::PreferencesGroup::builder()
            .title(strings::MEMORY_KNOWN)
            .description(strings::MEMORY_KNOWN_ABOUT)
            .build();
        let nothing = libadwaita::ActionRow::builder()
            .title(strings::MEMORY_NOTHING)
            .subtitle(strings::MEMORY_NOTHING_SUB)
            .build();
        known.add(&nothing);

        let add = libadwaita::EntryRow::builder()
            .title(strings::MEMORY_ADD)
            .max_length(MemoryEntry::LONGEST as i32)
            .show_apply_button(true)
            .build();
        let refused = gtk4::Label::builder().xalign(0.0).wrap(true).margin_top(6).visible(false).build();
        refused.add_css_class("error");
        let adding = libadwaita::PreferencesGroup::new();
        adding.add(&add);
        adding.add(&refused);

        let forget_row = libadwaita::ActionRow::builder().title(strings::MEMORY_FORGET_ALL).build();
        let forget_button = gtk4::Button::with_label(strings::MEMORY_FORGET);
        forget_button.add_css_class("destructive-action");
        forget_button.set_valign(gtk4::Align::Center);
        forget_row.add_suffix(&forget_button);
        let forget = libadwaita::PreferencesGroup::new();
        forget.add(&forget_row);

        [&switch, &known, &adding, &forget].into_iter().for_each(|group| page.add(group));

        let this = Rc::new(Self {
            page,
            enabled,
            known,
            nothing,
            rows: RefCell::default(),
            refused,
            add,
            forget,
            waiting: Rc::default(),
            on_command,
            config: RefCell::default(),
            syncing: Cell::default(),
            times_configured: Cell::default(),
            times_remembered: Cell::default(),
        });
        let page = Rc::downgrade(&this);
        this.enabled.connect_active_notify(move |row| {
            let Some(page) = page.upgrade().filter(|page| !page.syncing.get()) else { return };
            let mut config = page.config.borrow().clone();
            config.memory.enabled = row.is_active();
            (page.on_command)(Command::SetConfig { config: Box::new(config) });
        });
        // It is emptied once the entry is there, so that nothing is lost if it is refused.
        let (save, waiting) = (this.on_command.clone(), this.waiting.clone());
        let add = move |row: &libadwaita::EntryRow| {
            let text = row.text().trim().to_string();
            if !text.is_empty() {
                waiting.set(Some(Waiting::New));
                save(Command::SaveMemory { id: None, text });
            }
        };
        this.add.connect_apply(add.clone());
        // Return, when the same has been refused before and there is nothing new to apply.
        this.add.connect_entry_activated(add);
        let clear = this.on_command.clone();
        forget_button.connect_clicked(move |button| ask_to_forget(button, clear.clone()));
        this
    }

    pub fn widget(&self) -> &libadwaita::PreferencesPage {
        &self.page
    }

    pub fn render(&self, state: &ViewState) {
        // Settings that come back unchanged mean that a change was refused, and the switch shows it still.
        if self.times_configured.replace(state.times_configured) != state.times_configured {
            self.config.replace(state.config.clone());
            self.syncing.set(true);
            self.enabled.set_active(state.config.memory.enabled);
            self.syncing.set(false);
        }
        if self.times_remembered.replace(state.times_remembered) != state.times_remembered {
            self.show(&state.memory, state.memory_refused.as_deref());
        }
    }

    /// Why something was refused is no news any more when the window is opened again.
    pub fn opened(&self) {
        self.refused.set_visible(false);
    }

    /// Leaves alone what has not changed: the user may be writing there.
    fn show(&self, entries: &[MemoryEntry], refused: Option<&str>) {
        let waiting = self.waiting.take();
        self.refused.set_text(refused.unwrap_or_default());
        self.refused.set_visible(refused.is_some());
        if waiting == Some(Waiting::New) && refused.is_none() {
            self.add.set_text("");
        }
        let mut rows = self.rows.borrow_mut();
        rows.retain(|(old, row)| {
            // What was written there and refused gives way to what is kept.
            let stays = entries.contains(old) && waiting != Some(Waiting::Entry(old.id));
            if !stays {
                self.known.remove(row);
            }
            stays
        });
        // A new row can only be added below, so everything after the first change is added again.
        let same = rows.iter().zip(entries).take_while(|((old, _), entry)| old == *entry).count();
        let moved: Vec<_> = rows.drain(same..).collect();
        moved.iter().for_each(|(_, row)| self.known.remove(row));
        for entry in &entries[same..] {
            let known = moved.iter().find(|(old, _)| old == entry).map(|(_, row)| row.clone());
            let row = known.unwrap_or_else(|| self.row(entry));
            self.known.add(&row);
            rows.push((entry.clone(), row));
        }
        self.nothing.set_visible(entries.is_empty());
        self.forget.set_visible(!entries.is_empty());
    }

    fn row(&self, entry: &MemoryEntry) -> libadwaita::EntryRow {
        let from = if entry.learned { strings::MEMORY_LEARNED } else { strings::MEMORY_WRITTEN };
        let row = libadwaita::EntryRow::builder().title(from).max_length(MemoryEntry::LONGEST as i32).build();
        row.set_text(&entry.text);
        // Afterwards, or the text would count as changed already.
        row.set_show_apply_button(true);
        let id = entry.id;
        let (save, waiting) = (self.on_command.clone(), self.waiting.clone());
        row.connect_apply(move |row| {
            waiting.set(Some(Waiting::Entry(id)));
            let text = row.text().trim().to_string();
            save(if text.is_empty() {
                Command::RemoveMemory { id }
            } else {
                Command::SaveMemory { id: Some(id), text }
            });
        });
        let remove = gtk4::Button::from_icon_name("user-trash-symbolic");
        remove.add_css_class("flat");
        remove.set_valign(gtk4::Align::Center);
        remove.set_tooltip_text(Some(strings::MEMORY_REMOVE));
        remove.update_property(&[gtk4::accessible::Property::Label(&strings::memory_remove(&entry.text))]);
        let removes = self.on_command.clone();
        remove.connect_clicked(move |_| removes(Command::RemoveMemory { id }));
        row.add_suffix(&remove);
        row
    }
}

fn ask_to_forget(near: &gtk4::Button, on_command: Rc<dyn Fn(Command)>) {
    let dialog =
        libadwaita::AlertDialog::new(Some(strings::MEMORY_FORGET_QUESTION), Some(strings::MEMORY_FORGET_ABOUT));
    dialog.add_responses(&[("cancel", strings::CANCEL), ("forget", strings::MEMORY_FORGET)]);
    dialog.set_response_appearance("forget", libadwaita::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("forget"), move |_, _| on_command(Command::ResetMemory));
    dialog.present(Some(near));
}
