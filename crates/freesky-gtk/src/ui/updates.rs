//! New versions, on the page about FreeSky in general: what there is, and how it gets here.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use freesky_api::{
    SessionState,
    config::{UpdateChannel, Updates},
};
use freesky_update::{Status, Version, notes_of};
use gtk4::prelude::*;
use libadwaita::prelude::*;

use crate::{
    state::ViewState,
    strings,
    ui::{open_page, settings::button_with},
    updates,
};

const CHANNELS: [UpdateChannel; 2] = [UpdateChannel::Stable, UpdateChannel::Nightly];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateChoice {
    Look,
    Restart,
}

/// While the agent works, a restart ends what it does. `answered` hears whether that is wanted.
pub fn ask_to_restart(over: Option<&gtk4::Widget>, answered: impl Fn(bool) + 'static) {
    let dialog = libadwaita::AlertDialog::new(Some(strings::RESTART_QUESTION), None);
    dialog.add_responses(&[("later", strings::RESTART_LATER), ("restart", strings::RESTART)]);
    // For whoever was typing when it came up.
    dialog.set_default_response(Some("later"));
    dialog.set_close_response("later");
    dialog.connect_response(None, move |_, response| answered(response == "restart"));
    dialog.present(over);
}

pub struct UpdateGroup {
    pub group: libadwaita::PreferencesGroup,
    version: libadwaita::ActionRow,
    button: gtk4::Button,
    does: Rc<Cell<UpdateChoice>>,
    automatic: libadwaita::SwitchRow,
    channel: libadwaita::ComboRow,
    /// Where to read what is new.
    notes: Rc<RefCell<String>>,
    syncing: Rc<Cell<bool>>,
}

/// Applies a change to the settings as they are now, and passes them on.
type Change = dyn Fn(&dyn Fn(&mut Updates));

impl UpdateGroup {
    pub fn new(change: Rc<Change>, choose: Rc<dyn Fn(UpdateChoice)>) -> Self {
        let group = libadwaita::PreferencesGroup::builder().title(strings::UPDATES).build();
        let running = updates::version();
        let notes: Rc<RefCell<String>> = Rc::default();
        let link = button_with("adw-external-link-symbolic", strings::UPDATES_NOTES);
        link.add_css_class("flat");
        link.connect_clicked({
            let notes = notes.clone();
            move |link| open_page(link, &notes.borrow())
        });
        group.set_header_suffix(Some(&link));

        let version = libadwaita::ActionRow::builder().title(strings::app_version(&running)).build();
        let button = gtk4::Button::builder().valign(gtk4::Align::Center).build();
        let does = Rc::new(Cell::new(UpdateChoice::Look));
        button.connect_clicked({
            let does = does.clone();
            move |_| choose(does.get())
        });
        version.add_suffix(&button);
        group.add(&version);

        let syncing = Rc::new(Cell::new(false));
        let automatic = libadwaita::SwitchRow::builder()
            .title(strings::UPDATES_AUTOMATIC)
            .subtitle(strings::UPDATES_AUTOMATIC_SUB)
            .build();
        automatic.connect_active_notify({
            let (syncing, change) = (syncing.clone(), change.clone());
            move |row| {
                if !syncing.get() {
                    let on = row.is_active();
                    change(&move |updates| updates.automatic = on);
                }
            }
        });
        group.add(&automatic);
        let channel = libadwaita::ComboRow::builder()
            .title(strings::UPDATES_VERSIONS)
            .model(&gtk4::StringList::new(&strings::UPDATES_CHANNELS))
            .build();
        channel.connect_selected_notify({
            let syncing = syncing.clone();
            move |row| {
                if let Some(channel) = CHANNELS.get(row.selected() as usize).copied().filter(|_| !syncing.get()) {
                    change(&move |updates| updates.channel = channel);
                }
            }
        });
        group.add(&channel);
        Self { group, version, button, does, automatic, channel, notes, syncing }
    }

    pub fn render(&self, state: &ViewState) {
        let wanted = &state.config.updates;
        let is_ours = state.updates != Status::NotOurs;
        let says =
            strings::update_status(&state.updates, &updates::version(), updates::is_packaged(), wanted.automatic);
        self.version.set_subtitle(&says);
        // About the version that comes, and else about the one that runs.
        let running = || Version::parse(&updates::version()).map(|version| notes_of(&version)).unwrap_or_default();
        self.notes.replace(if let Status::Ready { notes, .. } = &state.updates { notes.clone() } else { running() });
        let (label, does) = match &state.updates {
            Status::Ready { .. } => (strings::UPDATES_RESTART, UpdateChoice::Restart),
            Status::Failed { .. } => (strings::TRY_AGAIN, UpdateChoice::Look),
            _ => (strings::UPDATES_CHECK, UpdateChoice::Look),
        };
        self.does.set(does);
        self.button.set_label(label);
        self.button.set_visible(is_ours && state.updates.is_final());

        self.syncing.set(true);
        self.automatic.set_active(wanted.automatic);
        self.channel.set_selected(CHANNELS.iter().position(|channel| *channel == wanted.channel).unwrap_or(0) as u32);
        self.syncing.set(false);
        for row in [self.automatic.upcast_ref::<gtk4::Widget>(), self.channel.upcast_ref()] {
            row.set_visible(is_ours);
            row.set_sensitive(state.session != SessionState::Executing);
        }
    }
}
