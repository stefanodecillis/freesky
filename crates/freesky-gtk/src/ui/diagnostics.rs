//! The page of the settings that shows what FreeSky costs the computer, where its time goes and what went wrong,
//! and says where the user's own measurements go. The core tells it only while somebody looks.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};

use freesky_api::{
    Command, SessionState,
    telemetry::{Diagnostics, Incident, Minute, Signal, Timed, Who},
};
use gtk4::{cairo, prelude::*};
use libadwaita::prelude::*;

use crate::{state::ViewState, strings, ui::telemetry::Change};

/// Of the last hour.
const MINUTES: usize = 60;
const MOST_INCIDENTS: usize = 5;
const CHART_HEIGHT: i32 = 136;
/// Beside and below the lines, for what is written there.
const LEFT: f64 = 44.0;
const BOTTOM: f64 = 24.0;
const TOP: f64 = 8.0;
/// FreeSky and the window server, on light and on dark. Checked for contrast, and for eyes that see fewer colours.
const COLOURS: [[(f64, f64, f64); 2]; 2] =
    [[(0.165, 0.471, 0.839), (0.922, 0.408, 0.204)], [(0.224, 0.529, 0.898), (0.851, 0.349, 0.149)]];

/// A row with one or two numbers at its right.
struct Numbers {
    row: libadwaita::ActionRow,
    first: gtk4::Label,
    second: gtk4::Label,
}

impl Numbers {
    fn new(title: &str) -> Self {
        let row = libadwaita::ActionRow::builder().title(title).build();
        let number = |dim: bool| {
            let label = gtk4::Label::builder().xalign(1.0).build();
            label.add_css_class("numeric");
            if dim {
                label.add_css_class("dim-label");
            }
            label
        };
        let (first, second) = (number(false), number(true));
        second.set_width_chars(8);
        row.add_suffix(&first);
        row.add_suffix(&second);
        Self { row, first, second }
    }
}

/// One of traces, metrics and logs.
struct Receiver {
    row: libadwaita::EntryRow,
    state: gtk4::Label,
    test: gtk4::Button,
    /// The address as the settings have it. What the user is still typing is not overwritten.
    saved: RefCell<Option<String>>,
}

pub struct DiagnosticsPage {
    page: libadwaita::PreferencesPage,
    processes: libadwaita::PreferencesGroup,
    process_rows: RefCell<BTreeMap<Who, Numbers>>,
    chart: Rc<Chart>,
    timings: libadwaita::PreferencesGroup,
    timing_rows: RefCell<BTreeMap<Timed, Numbers>>,
    no_timings: libadwaita::ActionRow,
    incidents: libadwaita::PreferencesGroup,
    incident_rows: RefCell<Vec<libadwaita::ActionRow>>,
    shown: RefCell<Option<Vec<Incident>>>,
    keep: libadwaita::SwitchRow,
    receivers: BTreeMap<Signal, Receiver>,
    token: libadwaita::PasswordEntryRow,
    /// Instead of what is in it, which nobody shows.
    kept_token: libadwaita::ActionRow,
    remove_token: gtk4::Button,
    token_answers: Cell<u32>,
    wrong: gtk4::Label,
    /// The core takes no change to these while a task runs.
    guarded: [libadwaita::PreferencesGroup; 2],
    syncing: Rc<Cell<bool>>,
    times_configured: Cell<Option<u32>>,
}

fn group(title: &str, about: Option<&str>) -> libadwaita::PreferencesGroup {
    let group = libadwaita::PreferencesGroup::builder().title(title).build();
    group.set_description(about);
    group
}

impl DiagnosticsPage {
    pub fn new(change: Rc<Change>, on_command: Rc<dyn Fn(Command)>) -> Rc<Self> {
        let page = libadwaita::PreferencesPage::new();
        let processes = group(strings::DIAGNOSTICS_NOW, Some(strings::DIAGNOSTICS_NOW_ABOUT));
        let hour = group(strings::DIAGNOSTICS_HOUR, None);
        let chart = Chart::new();
        hour.add(&chart.widget);
        let timings = group(strings::DIAGNOSTICS_TIMINGS, Some(strings::DIAGNOSTICS_TIMINGS_ABOUT));
        let no_timings = libadwaita::ActionRow::builder().title(strings::DIAGNOSTICS_NO_TIMINGS).build();
        timings.add(&no_timings);
        let incidents = group(strings::DIAGNOSTICS_INCIDENTS, None);

        let own = group(strings::MEASUREMENTS_GROUP, Some(strings::MEASUREMENTS_ABOUT));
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
        own.add(&keep);
        let to = group(strings::RECEIVERS_GROUP, Some(strings::RECEIVERS_ABOUT));
        let receivers = Signal::ALL.iter().map(|signal| {
            let receiver = Receiver::new(*signal, change.clone(), on_command.clone());
            to.add(&receiver.row);
            (*signal, receiver)
        });
        let receivers = receivers.collect();
        let kept_token =
            libadwaita::ActionRow::builder().title(strings::TOKEN_KEPT).subtitle(strings::TOKEN_KEPT_ABOUT).build();
        let remove_token = gtk4::Button::with_label(strings::TOKEN_REMOVE);
        remove_token.set_valign(gtk4::Align::Center);
        remove_token.connect_clicked({
            let on_command = on_command.clone();
            move |_| on_command(Command::SetTelemetryToken { token: None })
        });
        kept_token.add_suffix(&remove_token);
        to.add(&kept_token);
        let token = libadwaita::PasswordEntryRow::builder().title(strings::TOKEN).show_apply_button(true).build();
        token.connect_apply({
            let on_command = on_command.clone();
            move |row| {
                let token = row.text().trim().to_string();
                if !token.is_empty() {
                    on_command(Command::SetTelemetryToken { token: Some(token) });
                }
            }
        });
        to.add(&token);
        let about_token =
            gtk4::Label::builder().label(strings::TOKEN_ABOUT).wrap(true).xalign(0.0).margin_top(8).build();
        about_token.add_css_class("caption");
        about_token.add_css_class("dim-label");
        to.add(&about_token);
        let wrong = gtk4::Label::builder().wrap(true).xalign(0.0).margin_top(8).visible(false).build();
        wrong.add_css_class("caption");
        wrong.add_css_class("error");
        to.add(&wrong);

        [&processes, &hour, &timings, &incidents, &own, &to].into_iter().for_each(|group| page.add(group));
        page.connect_map({
            let on_command = on_command.clone();
            move |_| on_command(Command::WatchDiagnostics { on: true })
        });
        page.connect_unmap(move |_| on_command(Command::WatchDiagnostics { on: false }));

        Rc::new(Self {
            page,
            processes,
            process_rows: RefCell::default(),
            chart,
            timings,
            timing_rows: RefCell::default(),
            no_timings,
            incidents,
            incident_rows: RefCell::default(),
            shown: RefCell::default(),
            keep,
            receivers,
            token,
            kept_token,
            remove_token,
            token_answers: Cell::default(),
            wrong,
            guarded: [own, to],
            syncing,
            times_configured: Cell::default(),
        })
    }

    pub fn widget(&self) -> &libadwaita::PreferencesPage {
        &self.page
    }

    pub fn render(&self, state: &ViewState) {
        // A refused change comes back as the old settings, and the switch has to follow.
        if self.times_configured.replace(Some(state.times_configured)) != Some(state.times_configured) {
            self.syncing.set(true);
            self.keep.set_active(state.config.telemetry.keep);
            self.syncing.set(false);
        }
        // It is emptied once it is kept, so that nothing has to be written again if it is refused.
        if self.token_answers.replace(state.token_answers) != state.token_answers && state.token_refused.is_none() {
            self.token.set_text("");
            // Otherwise it offers to keep nothing.
            self.token.set_show_apply_button(false);
            self.token.set_show_apply_button(true);
        }
        let is_locked = state.session == SessionState::Executing;
        self.guarded.iter().for_each(|group| group.set_sensitive(!is_locked));
        let has_token = state.config.telemetry.has_token;
        self.kept_token.set_visible(has_token || state.token_overruled);
        self.kept_token.set_title(if state.token_overruled { strings::TOKEN_ENVIRONMENT } else { strings::TOKEN_KEPT });
        self.remove_token.set_visible(!state.token_overruled);
        self.token.set_visible(!state.token_overruled);
        self.token.set_title(if has_token { strings::TOKEN_NEW } else { strings::TOKEN });
        let wrong: Vec<_> = self
            .receivers
            .iter()
            .filter_map(|(signal, receiver)| receiver.render(*signal, state))
            .chain(state.token_refused.clone())
            .collect();
        self.wrong.set_text(&wrong.join("\n"));
        self.wrong.set_visible(!wrong.is_empty());
        if self.page.is_mapped() {
            self.show(&state.diagnostics);
        }
    }

    fn show(&self, report: &Diagnostics) {
        let mut rows = self.process_rows.borrow_mut();
        for process in &report.processes {
            let row = rows.entry(process.who).or_insert_with(|| {
                let row = Numbers::new(strings::who(process.who));
                self.processes.add(&row.row);
                row
            });
            row.row.set_subtitle(&strings::who_about(process));
            row.first.set_text(&process.now.map_or(strings::UNKNOWN.into(), strings::share));
            row.second.set_text(&strings::memory(process.memory));
        }
        self.chart.show(&report.minutes);

        self.no_timings.set_visible(report.timings.is_empty());
        let mut rows = self.timing_rows.borrow_mut();
        for timing in &report.timings {
            let row = rows.entry(timing.what).or_insert_with(|| {
                let row = Numbers::new(strings::timed(timing.what));
                row.second.set_width_chars(17);
                self.timings.add(&row.row);
                row
            });
            row.row.set_subtitle(&strings::times(timing.count, timing.failed));
            row.first.set_text(&strings::time(timing.average_ms));
            row.second.set_text(&strings::at_most(timing.longest_ms));
        }

        let latest: Vec<_> = report.incidents.iter().take(MOST_INCIDENTS).copied().collect();
        if self.shown.replace(Some(latest.clone())) == Some(latest.clone()) {
            return;
        }
        self.incident_rows.borrow_mut().drain(..).for_each(|row| self.incidents.remove(&row));
        let mut rows: Vec<_> = latest
            .iter()
            .map(|incident| {
                let row = libadwaita::ActionRow::builder().title(strings::incident(incident)).build();
                row.set_subtitle(&strings::incident_about(incident));
                row
            })
            .collect();
        if rows.is_empty() {
            rows.push(libadwaita::ActionRow::builder().title(strings::DIAGNOSTICS_NO_INCIDENTS).build());
        }
        rows.iter().for_each(|row| self.incidents.add(row));
        *self.incident_rows.borrow_mut() = rows;
    }
}

impl Receiver {
    fn new(signal: Signal, change: Rc<Change>, on_command: Rc<dyn Fn(Command)>) -> Self {
        let row = libadwaita::EntryRow::builder().show_apply_button(true).build();
        let save = move |row: &libadwaita::EntryRow| {
            let address = row.text().trim().to_string();
            change(&move |telemetry| telemetry.receivers.set(signal, address.clone()));
        };
        row.connect_apply(save.clone());
        let state = gtk4::Label::new(None);
        state.add_css_class("caption");
        let test = gtk4::Button::with_label(strings::RECEIVER_TEST);
        test.set_valign(gtk4::Align::Center);
        // Otherwise it is called by the text on it, which is the same in every row.
        test.reset_relation(gtk4::AccessibleRelation::LabelledBy);
        let name = strings::button_of(strings::RECEIVER_TEST, strings::signal(signal));
        test.update_property(&[gtk4::accessible::Property::Label(&name)]);
        test.connect_clicked({
            let row = row.clone();
            move |_| {
                // Whoever tests an address means it.
                if row.is_editable() {
                    save(&row);
                }
                on_command(Command::TestTelemetry { signal, endpoint: row.text().trim().to_string() });
            }
        });
        row.connect_changed({
            let test = test.clone();
            move |row| test.set_sensitive(!row.text().trim().is_empty())
        });
        row.add_suffix(&state);
        row.add_suffix(&test);
        Self { row, state, test, saved: RefCell::default() }
    }

    /// Gives back what is wrong with it, for the line below.
    fn render(&self, signal: Signal, state: &ViewState) -> Option<String> {
        let overruled = state.receivers_overruled.get(&signal);
        let address = overruled.map_or(state.config.telemetry.receivers.of(signal), String::as_str);
        if self.saved.replace(Some(address.into())).as_deref() != Some(address) {
            self.row.set_text(address);
        }
        self.row.set_editable(overruled.is_none());
        self.row.set_title(&strings::receiver(signal, overruled.is_some()));

        let written = self.row.text().trim().to_string();
        // What another address has answered says nothing about this one.
        let test = state.telemetry_tests.get(&signal).filter(|test| test.endpoint == written);
        let (text, class, wrong) = match test.map(|test| &test.result) {
            _ if written.is_empty() => (strings::RECEIVER_OFF, "dim-label", None),
            None => ("", "dim-label", None),
            Some(None) => (strings::RECEIVER_TESTING, "dim-label", None),
            Some(Some(Ok(()))) => (strings::RECEIVER_CONNECTED, "success", None),
            Some(Some(Err(why))) => (strings::RECEIVER_FAILED, "error", Some(why)),
        };
        self.state.set_text(text);
        for known in ["dim-label", "success", "error"] {
            self.state.remove_css_class(known);
        }
        self.state.add_css_class(class);
        self.test.set_sensitive(!written.is_empty() && !matches!(test, Some(test) if test.result.is_none()));
        wrong.map(|why| format!("{}: {why}", strings::signal(signal)))
    }
}

/// Two lines through the last hour: FreeSky, and what draws the screen for it.
struct Chart {
    widget: gtk4::Box,
    area: gtk4::DrawingArea,
    minutes: RefCell<Vec<Minute>>,
}

/// The highest line of the grid, so that the lines have room and the numbers beside it are round.
fn ceiling(minutes: &[Minute]) -> f64 {
    let most = minutes.iter().flat_map(|minute| [minute.freesky, minute.window_server]).flatten().fold(0.0, f32::max);
    [0.1, 0.2, 0.5, 1.0, 2.0, 4.0].into_iter().find(|top| f64::from(most) <= *top).unwrap_or(f64::from(most).ceil())
}

/// How far from the left a minute stands. The latest is at the right, also before there is a whole hour.
fn place(index: usize, count: usize, width: f64) -> f64 {
    let from_the_end = (count - 1 - index) as f64;
    LEFT + (width - LEFT - 2.0) * (1.0 - from_the_end / (MINUTES - 1) as f64)
}

impl Chart {
    fn new() -> Rc<Self> {
        let area = gtk4::DrawingArea::builder()
            .content_height(CHART_HEIGHT)
            .hexpand(true)
            .has_tooltip(true)
            .accessible_role(gtk4::AccessibleRole::Img)
            .build();
        let widget = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        widget.add_css_class("card");
        let legend = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
        for (n, who) in [Who::FreeSky, Who::WindowServer].into_iter().enumerate() {
            let entry = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
            let swatch = gtk4::DrawingArea::builder().content_width(14).content_height(3).build();
            swatch.set_valign(gtk4::Align::Center);
            swatch.set_draw_func(move |_, context, width, height| {
                let (r, g, b) = COLOURS[usize::from(libadwaita::StyleManager::default().is_dark())][n];
                context.set_source_rgb(r, g, b);
                context.rectangle(0.0, 0.0, width.into(), height.into());
                let _ = context.fill();
            });
            let name = gtk4::Label::new(Some(strings::who(who)));
            name.add_css_class("caption");
            entry.append(&swatch);
            entry.append(&name);
            legend.append(&entry);
        }
        for (part, above, below) in [(legend.upcast_ref::<gtk4::Widget>(), 12, 0), (area.upcast_ref(), 0, 10)] {
            part.set_margin_start(12);
            part.set_margin_end(12);
            part.set_margin_top(above);
            part.set_margin_bottom(below);
            widget.append(part);
        }
        let chart = Rc::new(Self { widget, area, minutes: RefCell::default() });
        let this = Rc::downgrade(&chart);
        chart.area.set_draw_func(move |area, context, width, height| {
            if let Some(this) = this.upgrade() {
                this.draw(area, context, width.into(), height.into());
            }
        });
        let this = Rc::downgrade(&chart);
        chart.area.connect_query_tooltip(move |area, x, _, _, tooltip| {
            let Some(this) = this.upgrade() else { return false };
            let (minutes, width) = (this.minutes.borrow(), f64::from(area.width()));
            let near = (0..minutes.len()).min_by_key(|n| (place(*n, minutes.len(), width) - f64::from(x)).abs() as u32);
            let Some(near) = near else { return false };
            tooltip.set_text(Some(&strings::minute(&minutes[near], minutes.len() - 1 - near)));
            true
        });
        chart
    }

    fn show(&self, minutes: &[Minute]) {
        if *self.minutes.borrow() == minutes {
            return;
        }
        *self.minutes.borrow_mut() = minutes.to_vec();
        self.area.update_property(&[gtk4::accessible::Property::Label(&strings::chart(minutes))]);
        self.area.queue_draw();
    }

    fn draw(&self, area: &gtk4::DrawingArea, context: &cairo::Context, width: f64, height: f64) {
        let minutes = self.minutes.borrow();
        let ink = area.color();
        let write = |text: &str, x: f64, y: f64, align: f64| {
            let layout = area.create_pango_layout(Some(text));
            layout.set_font_description(Some(&gtk4::pango::FontDescription::from_string("9")));
            let (long, high) = layout.pixel_size();
            context.set_source_rgba(ink.red().into(), ink.green().into(), ink.blue().into(), 0.62);
            context.move_to(x - f64::from(long) * align, y - f64::from(high) / 2.0);
            pangocairo::functions::show_layout(context, &layout);
        };
        if minutes.is_empty() {
            return write(strings::DIAGNOSTICS_FIRST_MINUTE, width / 2.0, height / 2.0, 0.5);
        }
        let (top, floor) = (ceiling(&minutes), height - BOTTOM);
        let y = |share: f64| floor - (floor - TOP) * share / top;
        for share in [0.0, top / 2.0, top] {
            context.set_source_rgba(ink.red().into(), ink.green().into(), ink.blue().into(), 0.12);
            context.set_line_width(1.0);
            context.move_to(LEFT, y(share).round() + 0.5);
            context.line_to(width, y(share).round() + 0.5);
            let _ = context.stroke();
            write(&strings::share(share as f32), LEFT - 8.0, y(share), 1.0);
        }
        write(strings::DIAGNOSTICS_HOUR_AGO, LEFT, height - 9.0, 0.0);
        write(strings::DIAGNOSTICS_THIS_MINUTE, width, height - 9.0, 1.0);

        let lines: [fn(&Minute) -> Option<f32>; 2] = [|minute| minute.freesky, |minute| minute.window_server];
        let colours = COLOURS[usize::from(libadwaita::StyleManager::default().is_dark())];
        // FreeSky last, so that it lies above.
        for (line, (r, g, b)) in lines.into_iter().zip(colours).rev() {
            context.set_source_rgb(r, g, b);
            context.set_line_width(2.0);
            context.set_line_cap(cairo::LineCap::Round);
            context.set_line_join(cairo::LineJoin::Round);
            let mut is_drawing = false;
            for (n, minute) in minutes.iter().enumerate() {
                let Some(share) = line(minute) else {
                    is_drawing = false;
                    continue;
                };
                let (x, y) = (place(n, minutes.len(), width), y(share.into()));
                if is_drawing {
                    context.line_to(x, y);
                } else {
                    context.move_to(x, y);
                    // One minute alone is a dot.
                    context.line_to(x, y);
                }
                is_drawing = true;
            }
            let _ = context.stroke();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_minute_stands_at_the_right_and_the_scale_is_round() {
        let width = 602.0;
        assert_eq!(place(59, 60, width), 600.0);
        assert_eq!(place(0, 60, width), LEFT);
        assert_eq!(place(0, 1, width), 600.0, "The first one, too");
        let with =
            |own: f32, server: f32| [Minute { freesky: Some(own), window_server: Some(server) }, Minute::default()];
        assert_eq!(ceiling(&[]), 0.1);
        assert_eq!(ceiling(&with(0.02, 0.0)), 0.1, "Next to nothing does not look like much");
        assert_eq!(ceiling(&with(0.52, 0.76)), 1.0);
        assert_eq!(ceiling(&with(7.2, 0.76)), 8.0);
    }
}
