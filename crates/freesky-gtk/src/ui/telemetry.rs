//! What FreeSky measures about itself: what its makers get, and what the user keeps. Two groups on the page
//! about privacy, and the first of them once more at the end of the setup.

use std::{cell::Cell, rc::Rc};

use freesky_api::{
    Command,
    config::{Telemetry, UsageLevel},
};
use gtk4::prelude::*;
use libadwaita::prelude::*;

use crate::{
    state::{TelemetryTest, ViewState},
    strings,
};

/// Off, Minimal or Full.
pub struct UsageRow {
    pub row: libadwaita::ComboRow,
    syncing: Rc<Cell<bool>>,
    shown: Cell<Option<Shown>>,
}

/// What a row shows. The number goes up when a change is refused, and then the old level has to come back.
type Shown = (UsageLevel, bool, u32);

impl UsageRow {
    pub fn new(on_change: impl Fn(UsageLevel) + 'static) -> Self {
        let names = UsageLevel::ALL.map(strings::usage_level);
        let row =
            libadwaita::ComboRow::builder().title(strings::USAGE_ROW).model(&gtk4::StringList::new(&names)).build();
        let syncing = Rc::new(Cell::new(false));
        row.connect_selected_notify({
            let syncing = syncing.clone();
            move |row| {
                let level = UsageLevel::ALL.get(row.selected() as usize).copied();
                if let Some(level) = level.filter(|_| !syncing.get()) {
                    row.set_subtitle(strings::usage_level_about(level));
                    on_change(level);
                }
            }
        });
        Self { row, syncing, shown: Cell::new(None) }
    }

    pub fn render(&self, state: &ViewState) {
        let level = state.usage_overruled.unwrap_or(state.config.telemetry.usage);
        // What the user has just chosen stays until the core has answered.
        let shown = Some((level, state.usage_overruled.is_some(), state.times_configured));
        if self.shown.replace(shown) == shown {
            return;
        }
        self.syncing.set(true);
        self.row.set_selected(UsageLevel::ALL.iter().position(|known| *known == level).unwrap_or(0) as u32);
        self.syncing.set(false);
        self.row.set_sensitive(state.usage_overruled.is_none());
        let about = strings::usage_level_about(level);
        self.row.set_subtitle(if state.usage_overruled.is_some() { strings::SET_BY_ENVIRONMENT } else { about });
    }
}

/// Applies a change to the settings as they are now, and passes them on.
type Change = dyn Fn(&dyn Fn(&mut Telemetry));

pub struct TelemetryGroups {
    usage_group: libadwaita::PreferencesGroup,
    usage: UsageRow,
    own_group: libadwaita::PreferencesGroup,
    keep: libadwaita::SwitchRow,
    endpoint: libadwaita::EntryRow,
    test: gtk4::Button,
    result: gtk4::Label,
    syncing: Rc<Cell<bool>>,
    kept: Cell<Option<u32>>,
    /// The address as the settings have it. What the user is still typing is not overwritten.
    saved: Rc<Cell<Option<String>>>,
}

impl TelemetryGroups {
    pub fn new(change: Rc<Change>, on_command: Rc<dyn Fn(Command)>) -> Rc<Self> {
        let usage_group = libadwaita::PreferencesGroup::builder()
            .title(strings::USAGE_GROUP)
            .description(strings::USAGE_ABOUT)
            .build();
        let usage = UsageRow::new({
            let change = change.clone();
            move |level| change(&move |telemetry| telemetry.usage = level)
        });
        usage_group.add(&usage.row);

        let own_group = libadwaita::PreferencesGroup::builder()
            .title(strings::MEASUREMENTS_GROUP)
            .description(strings::MEASUREMENTS_ABOUT)
            .build();
        let syncing = Rc::new(Cell::new(false));
        let keep = libadwaita::SwitchRow::builder()
            .title(strings::MEASUREMENTS_KEEP)
            .subtitle(strings::MEASUREMENTS_KEEP_SUB)
            .build();
        keep.connect_active_notify({
            let (change, syncing) = (change.clone(), syncing.clone());
            move |row| {
                let on = row.is_active();
                if !syncing.get() {
                    change(&move |telemetry| telemetry.keep = on);
                }
            }
        });
        own_group.add(&keep);

        let endpoint =
            libadwaita::EntryRow::builder().title(strings::MEASUREMENTS_RECEIVER).show_apply_button(true).build();
        endpoint.connect_apply(move |row| {
            let address = row.text().trim().to_string();
            change(&move |telemetry| telemetry.endpoint = address.clone());
        });
        let test = gtk4::Button::with_label(strings::MEASUREMENTS_TEST);
        test.set_valign(gtk4::Align::Center);
        test.connect_clicked({
            let endpoint = endpoint.clone();
            move |_| on_command(Command::TestTelemetry { endpoint: endpoint.text().trim().to_string() })
        });
        endpoint.add_suffix(&test);
        own_group.add(&endpoint);

        let result = gtk4::Label::builder().wrap(true).xalign(0.0).margin_top(8).visible(false).build();
        result.add_css_class("caption");
        own_group.add(&result);

        let saved = Rc::new(Cell::new(None));
        Rc::new(Self {
            usage_group,
            usage,
            own_group,
            keep,
            endpoint,
            test,
            result,
            syncing,
            kept: Cell::new(None),
            saved,
        })
    }

    pub fn groups(&self) -> [&libadwaita::PreferencesGroup; 2] {
        [&self.usage_group, &self.own_group]
    }

    pub fn render(&self, state: &ViewState) {
        self.usage.render(state);
        if self.kept.replace(Some(state.times_configured)) != Some(state.times_configured) {
            self.syncing.set(true);
            self.keep.set_active(state.config.telemetry.keep);
            self.syncing.set(false);
        }

        let overruled = state.endpoint_overruled.as_ref();
        let address = overruled.unwrap_or(&state.config.telemetry.endpoint);
        if self.saved.replace(Some(address.clone())).as_ref() != Some(address) {
            self.endpoint.set_text(address);
        }
        self.endpoint.set_editable(overruled.is_none());
        self.endpoint.set_title(if overruled.is_some() {
            strings::MEASUREMENTS_RECEIVER_ENVIRONMENT
        } else {
            strings::MEASUREMENTS_RECEIVER
        });

        let (text, class) = match &state.telemetry_test {
            None => ("", None),
            Some(TelemetryTest { result: None, .. }) => (strings::MEASUREMENTS_TESTING, None),
            Some(TelemetryTest { result: Some(Ok(())), .. }) => (strings::MEASUREMENTS_TEST_FINE, Some("success")),
            Some(TelemetryTest { result: Some(Err(why)), .. }) => (why.as_str(), Some("error")),
        };
        self.result.set_visible(!text.is_empty());
        self.result.set_text(text);
        for known in ["success", "error"] {
            self.result.remove_css_class(known);
        }
        class.into_iter().for_each(|class| self.result.add_css_class(class));
        self.test.set_sensitive(!matches!(state.telemetry_test, Some(TelemetryTest { result: None, .. })));
    }
}
