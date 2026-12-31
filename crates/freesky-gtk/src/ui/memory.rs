//! The page of the settings that shows what FreeSky knows about the user, and lets them change it.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use freesky_api::{Command, Config, protocol::MemoryEntry};
use gtk4::{gdk, glib, prelude::*};
use libadwaita::prelude::*;

use crate::{state::ViewState, strings, ui::settings::offer_undo};

pub struct MemoryPage {
    page: libadwaita::PreferencesPage,
    enabled: libadwaita::SwitchRow,
    known: libadwaita::PreferencesGroup,
    nothing: libadwaita::ActionRow,
    /// In the order of the entries, which only ever changes at its end.
    rows: RefCell<Vec<(MemoryEntry, libadwaita::ActionRow)>>,
    refused: gtk4::Label,
    add: libadwaita::EntryRow,
    forget: libadwaita::PreferencesGroup,
    /// What all entries say.
    others: Rc<RefCell<Vec<String>>>,
    /// The core has not answered yet to what is to be added.
    is_adding: Rc<Cell<bool>>,
    on_command: Rc<dyn Fn(Command)>,
    toasts: libadwaita::ToastOverlay,
    config: RefCell<Config>,
    /// What the core has told is being shown, so nobody has touched the switch.
    syncing: Cell<bool>,
    times_configured: Cell<u32>,
    times_remembered: Cell<u32>,
}

impl MemoryPage {
    pub fn new(on_command: Rc<dyn Fn(Command)>, toasts: libadwaita::ToastOverlay) -> Rc<Self> {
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
        let adding = libadwaita::PreferencesGroup::builder().description(strings::MEMORY_ADD_ABOUT).build();
        adding.add(&add);
        adding.add(&refused);

        let forget_row = libadwaita::ActionRow::builder().title(strings::MEMORY_FORGET_ALL).build();
        let forget_button = gtk4::Button::with_label(strings::MEMORY_FORGET_ASKS);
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
            others: Rc::default(),
            is_adding: Rc::default(),
            on_command,
            toasts,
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
        let (save, is_adding) = (this.on_command.clone(), this.is_adding.clone());
        let add = move |row: &libadwaita::EntryRow| {
            let text = row.text().trim().to_string();
            if !text.is_empty() {
                is_adding.set(true);
                save(Command::SaveMemory { id: None, text, learned: false });
            }
        };
        this.add.connect_apply(add.clone());
        // Return, when the same has been refused before and there is nothing new to apply.
        this.add.connect_entry_activated(add);
        let clear = this.on_command.clone();
        let toasts = this.toasts.clone();
        forget_button.connect_clicked(move |button| {
            let (clear, toasts) = (clear.clone(), toasts.clone());
            ask_to_forget(button, move || {
                // Or Undo would bring one of them back.
                toasts.dismiss_all();
                clear(Command::ResetMemory);
            });
        });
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

    /// Leaves alone what has not changed: the keyboard may be there.
    fn show(&self, entries: &[MemoryEntry], refused: Option<&str>) {
        let was_adding = self.is_adding.take();
        self.others.replace(entries.iter().map(|entry| entry.text.clone()).collect());
        self.refused.set_text(refused.unwrap_or_default());
        self.refused.set_visible(refused.is_some());
        if was_adding && refused.is_none() {
            self.add.set_text("");
        }
        let mut rows = self.rows.borrow_mut();
        rows.retain(|(old, row)| {
            let stays = entries.contains(old);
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

    /// To read as a whole, however long it is. A field would show one line of it.
    fn row(&self, entry: &MemoryEntry) -> libadwaita::ActionRow {
        let from = if entry.learned { strings::MEMORY_LEARNED } else { strings::MEMORY_WRITTEN };
        let row = libadwaita::ActionRow::builder().use_markup(false).title(&entry.text).subtitle(from).build();
        let button = |icon: &str, does: &str| {
            let button = gtk4::Button::from_icon_name(icon);
            button.add_css_class("flat");
            button.set_valign(gtk4::Align::Center);
            button.set_tooltip_text(Some(does));
            let name = strings::button_of(does, &entry.text);
            button.update_property(&[gtk4::accessible::Property::Label(&name)]);
            row.add_suffix(&button);
            button
        };
        let change = button("document-edit-symbolic", strings::MEMORY_CHANGE);
        change.connect_clicked({
            let (entry, on_command) = (entry.clone(), self.on_command.clone());
            let others = self.others.clone();
            move |button| ask_for_change(button, &entry, others.clone(), on_command.clone())
        });
        let remove = button("user-trash-symbolic", strings::MEMORY_REMOVE);
        remove.connect_clicked({
            let (entry, on_command, toasts) = (entry.clone(), self.on_command.clone(), self.toasts.clone());
            move |_| {
                on_command(Command::RemoveMemory { id: entry.id });
                let (MemoryEntry { text, learned, .. }, on_command) = (entry.clone(), on_command.clone());
                offer_undo(&toasts, strings::MEMORY_REMOVED, move || {
                    on_command(Command::SaveMemory { id: None, text: text.clone(), learned });
                });
            }
        });
        row
    }
}

fn ask_for_change(
    near: &gtk4::Button,
    entry: &MemoryEntry,
    all: Rc<RefCell<Vec<String>>>,
    on_command: Rc<dyn Fn(Command)>,
) {
    let text = gtk4::TextView::builder()
        .wrap_mode(gtk4::WrapMode::WordChar)
        .accepts_tab(false)
        .top_margin(6)
        .bottom_margin(6)
        .left_margin(6)
        .right_margin(6)
        .build();
    text.update_property(&[gtk4::accessible::Property::Label(strings::MEMORY_CHANGE_TITLE)]);
    let words = text.buffer();
    words.set_text(&entry.text);
    let scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .min_content_height(96)
        .child(&text)
        .build();
    scroll.add_css_class("freesky-instructions-frame");
    let dialog = libadwaita::AlertDialog::new(Some(strings::MEMORY_CHANGE_TITLE), None);
    dialog.set_extra_child(Some(&scroll));
    dialog.add_responses(&[("cancel", strings::CANCEL), ("save", strings::MEMORY_SAVE)]);
    dialog.set_response_appearance("save", libadwaita::ResponseAppearance::Suggested);
    dialog.set_response_enabled("save", false);
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");
    dialog.set_focus(Some(&text));
    let written = |words: &gtk4::TextBuffer| {
        // An entry is one line.
        let text = words.text(&words.start_iter(), &words.end_iter(), false).replace('\n', " ");
        text.trim().to_string()
    };
    words.connect_changed({
        let (dialog, old) = (dialog.downgrade(), entry.text.clone());
        move |words| {
            let most = MemoryEntry::LONGEST as i32;
            if words.char_count() > most {
                words.delete(&mut words.iter_at_offset(most), &mut words.end_iter());
                return;
            }
            // Taking all of it away is what the other button is for.
            let new = written(words);
            // Said here, while it can still be corrected.
            let is_there = new != old && all.borrow().contains(&new);
            dialog.upgrade().inspect(|dialog| {
                dialog.set_body(if is_there { strings::MEMORY_THERE } else { "" });
                dialog.set_response_enabled("save", !new.is_empty() && new != old && !is_there);
            });
        }
    });
    // An entry is one line, so Return saves it, as it would in a field.
    let keys = gtk4::EventControllerKey::new();
    keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
    keys.connect_key_pressed({
        let text = text.downgrade();
        move |_, key, _, _| {
            if !matches!(key, gdk::Key::Return | gdk::Key::KP_Enter) {
                return glib::Propagation::Proceed;
            }
            text.upgrade().inspect(|text| text.activate_default());
            glib::Propagation::Stop
        }
    });
    text.add_controller(keys);
    let id = entry.id;
    dialog.connect_response(Some("save"), move |_, _| {
        on_command(Command::SaveMemory { id: Some(id), text: written(&words), learned: false });
    });
    dialog.present(Some(near));
}

fn ask_to_forget(near: &gtk4::Button, forget: impl Fn() + 'static) {
    let dialog =
        libadwaita::AlertDialog::new(Some(strings::MEMORY_FORGET_QUESTION), Some(strings::MEMORY_FORGET_ABOUT));
    dialog.add_responses(&[("cancel", strings::CANCEL), ("forget", strings::MEMORY_FORGET)]);
    dialog.set_response_appearance("forget", libadwaita::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.connect_response(Some("forget"), move |_, _| forget());
    dialog.present(Some(near));
}
