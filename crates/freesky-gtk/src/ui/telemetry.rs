//! How much FreeSky's makers get to know: on the page about privacy, and at the end of the setup. What the user
//! keeps for themselves is on the page about diagnostics.

use std::{cell::Cell, rc::Rc};

use freesky_api::config::{Telemetry, UsageLevel};
use gtk4::prelude::*;
use libadwaita::prelude::*;

use crate::{state::ViewState, strings};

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
pub type Change = dyn Fn(&dyn Fn(&mut Telemetry));

/// On the page about privacy.
pub struct UsageGroup {
    pub group: libadwaita::PreferencesGroup,
    usage: UsageRow,
}

impl UsageGroup {
    pub fn new(change: Rc<Change>) -> Self {
        let group = libadwaita::PreferencesGroup::builder()
            .title(strings::USAGE_GROUP)
            .description(strings::USAGE_ABOUT)
            .build();
        let usage = UsageRow::new(move |level| change(&move |telemetry| telemetry.usage = level));
        group.add(&usage.row);
        Self { group, usage }
    }

    pub fn render(&self, state: &ViewState) {
        self.usage.render(state);
    }
}
