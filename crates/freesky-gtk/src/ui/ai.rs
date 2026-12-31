//! Which models do what, what is connected, and what can be. The settings and the first setup show
//! the same three groups.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use freesky_api::{Command, Config, model::Purpose, speech::OnDevice};
use gtk4::{glib, prelude::*};
use libadwaita::prelude::*;

use crate::{
    ai::{self, Choice, ConnectedRow, Entry, RowButton, SERVICES, Target, View},
    state::ViewState,
    strings,
    ui::{connect::ConnectDialog, mark::mark},
};

const PURPOSES: [Purpose; 3] = [Purpose::Tasks, Purpose::Listening, Purpose::Voice];

struct ModelRow {
    purpose: Purpose,
    row: libadwaita::ComboRow,
    button: gtk4::Button,
    /// Before the button, once a test has said whether it works.
    outcome: gtk4::Image,
    does: Cell<RowButton>,
    /// Below the row, while something is downloaded for it.
    progress: gtk4::ProgressBar,
    progress_row: libadwaita::PreferencesRow,
    choices: RefCell<Vec<Choice>>,
    selected: Cell<u32>,
}

pub struct AiGroups {
    models: libadwaita::PreferencesGroup,
    connected: libadwaita::PreferencesGroup,
    connect: libadwaita::PreferencesGroup,
    model_rows: Vec<ModelRow>,
    connected_rows: RefCell<Vec<libadwaita::ActionRow>>,
    /// By the ids of the services.
    service_rows: Vec<(&'static str, libadwaita::ActionRow)>,
    config: RefCell<Config>,
    shown: RefCell<Option<View>>,
    times_configured: Cell<u32>,
    /// What a screen reader has been told about listening on this computer.
    said: RefCell<Option<String>>,
    /// The rows are being changed by us and not by the user.
    syncing: Cell<bool>,
    dialog: RefCell<Option<Rc<ConnectDialog>>>,
    send: Rc<dyn Fn(Command)>,
}

impl AiGroups {
    pub fn new(send: Rc<dyn Fn(Command)>) -> Rc<Self> {
        let models = libadwaita::PreferencesGroup::builder().title(strings::AI_MODELS).build();
        let model_rows: Vec<_> = PURPOSES.into_iter().map(ModelRow::new).collect();
        for row in &model_rows {
            models.add(&row.row);
            models.add(&row.progress_row);
        }

        let connect = libadwaita::PreferencesGroup::builder().title(strings::AI_CONNECT).build();
        let (server, server_button) =
            row_to_connect(None, strings::OWN_SERVER, strings::SERVICE_SERVER, strings::CONNECT);
        let (service_rows, buttons): (Vec<_>, Vec<_>) = SERVICES
            .iter()
            .map(|service| {
                let (row, button) = row_to_connect(Some(service.id), service.name, service.about, service.button);
                if service.way == ai::Way::Nothing && server.parent().is_none() {
                    connect.add(&server);
                }
                connect.add(&row);
                ((service.id, row), button)
            })
            .unzip();

        let this = Rc::new(Self {
            models,
            connected: libadwaita::PreferencesGroup::builder().title(strings::AI_CONNECTED).build(),
            connect,
            model_rows,
            connected_rows: RefCell::default(),
            service_rows,
            config: RefCell::default(),
            shown: RefCell::default(),
            times_configured: Cell::new(0),
            said: RefCell::default(),
            syncing: Cell::new(false),
            dialog: RefCell::default(),
            send,
        });
        for (service, button) in SERVICES.iter().zip(&buttons) {
            this.opens(button, Target::Service(service));
        }
        this.opens(&server_button, Target::Server(String::new()));
        for (n, row) in this.model_rows.iter().enumerate() {
            this.listen(n, row);
        }
        this
    }

    pub fn groups(&self) -> [&libadwaita::PreferencesGroup; 3] {
        [&self.models, &self.connected, &self.connect]
    }

    pub fn render(self: &Rc<Self>, state: &ViewState) {
        let dialog = self.dialog.borrow().clone();
        if let Some(dialog) = dialog {
            dialog.show(state.connecting.as_ref());
        }
        let view = View::of(state);
        // Settings that come back unchanged mean that a choice was refused, and the row shows it still.
        let same_settings = self.times_configured.replace(state.times_configured) == state.times_configured;
        if same_settings && self.shown.borrow().as_ref() == Some(&view) {
            return;
        }
        *self.config.borrow_mut() = state.config.clone();
        self.tell(state);

        self.syncing.set(true);
        let rows = [Some(&view.tasks), Some(&view.listening), view.voice.as_ref()];
        for (widgets, row) in self.model_rows.iter().zip(rows) {
            widgets.row.set_visible(row.is_some());
            widgets.progress_row.set_visible(row.is_some_and(|row| row.progress.is_some()));
            if let Some(row) = row {
                widgets.show(row);
            }
        }
        self.syncing.set(false);
        self.models.set_visible(view.has_models);

        if self.shown.borrow().as_ref().is_none_or(|shown| shown.connected != view.connected) {
            self.connected_rows.borrow_mut().drain(..).for_each(|row| self.connected.remove(&row));
            for connected in &view.connected {
                let row = self.connected_row(connected);
                self.connected.add(&row);
                self.connected_rows.borrow_mut().push(row);
            }
            self.connected.set_visible(!view.connected.is_empty());
        }
        for (id, row) in &self.service_rows {
            row.set_visible(view.to_connect.contains(id));
        }
        *self.shown.borrow_mut() = Some(view);
    }

    /// Whoever sees this page sees how far listening on this computer is. The others hear of each stage once.
    fn tell(&self, state: &ViewState) {
        let news = ai::listens_here(&state.config).then(|| match state.on_device {
            OnDevice::Ready { .. } => strings::CAN_LISTEN.into(),
            OnDevice::Failed { .. } => ai::about_here(state),
            _ => strings::GETTING_READY.to_string(),
        });
        // At the start nobody has said yet how far it is.
        let news = news.filter(|_| state.on_device != OnDevice::Unsupported);
        let before = self.said.replace(news.clone());
        let was_ready_all_along = before.is_none() && state.on_device.is_ready();
        if before == news || was_ready_all_along || self.shown.borrow().is_none() {
            return;
        }
        // The group itself cannot say anything.
        let row = self.model_rows.iter().find(|row| row.purpose == Purpose::Listening && row.button.is_mapped());
        if let Some((row, news)) = row.zip(news) {
            row.button.announce(&news, gtk4::AccessibleAnnouncementPriority::Medium);
        }
    }

    fn listen(self: &Rc<Self>, n: usize, row: &ModelRow) {
        let purpose = row.purpose;
        row.row.connect_selected_notify({
            let this = Rc::downgrade(self);
            move |row| {
                let Some(this) = this.upgrade().filter(|this| !this.syncing.get()) else { return };
                let model_row = &this.model_rows[n];
                let entry = model_row.choices.borrow().get(row.selected() as usize).map(|choice| choice.entry.clone());
                match entry {
                    Some(Entry::Nothing) => this.choose(purpose, None),
                    Some(Entry::Model(provider, model)) => this.choose(purpose, Some((provider, model))),
                    Some(Entry::Other) => {
                        // Until there is a name, it is still the one from before.
                        this.syncing.set(true);
                        row.set_selected(model_row.selected.get());
                        this.syncing.set(false);
                        this.ask_for_name(purpose);
                    }
                    None => {}
                }
            }
        });
        row.button.connect_clicked({
            let this = Rc::downgrade(self);
            move |_| {
                let Some(this) = this.upgrade() else { return };
                match this.model_rows[n].does.get() {
                    RowButton::Test => {}
                    RowButton::SetUp | RowButton::TryAgain => return (this.send)(Command::ListenOnDevice),
                    // Not "None": whoever listened before does so again.
                    RowButton::Cancel => return (this.send)(Command::RemoveOnDevice),
                }
                let model = ai::chosen(&this.config.borrow(), purpose).cloned();
                if let Some(model) = model {
                    (this.send)(Command::TestProvider { provider: model.provider, model: model.model });
                }
            }
        });
    }

    fn choose(&self, purpose: Purpose, model: Option<(String, String)>) {
        let mut config = self.config.borrow().clone();
        ai::choose(&mut config, purpose, model);
        if config != *self.config.borrow() {
            (self.send)(Command::SetConfig { config: Box::new(config) });
        }
    }

    fn ask_for_name(self: &Rc<Self>, purpose: Purpose) {
        let config = self.config.borrow().clone();
        let names: Vec<String> = config.providers.iter().map(ai::name_of).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let from = libadwaita::ComboRow::builder()
            .title(strings::OTHER_MODEL_PROVIDER)
            .model(&gtk4::StringList::new(&names))
            .visible(names.len() > 1)
            .build();
        let now = ai::chosen(&config, purpose).map(|model| model.provider.as_str());
        let now = config.providers.iter().position(|provider| Some(provider.id.as_str()) == now);
        from.set_selected(now.unwrap_or(0) as u32);
        let old = ai::chosen(&config, purpose).filter(|model| !model.is_on_device()).map(|model| model.model.clone());
        let name = libadwaita::EntryRow::builder().title(strings::OTHER_MODEL_NAME).activates_default(true).build();
        let group = libadwaita::PreferencesGroup::new();
        group.add(&name);
        group.add(&from);

        let dialog = libadwaita::AlertDialog::new(Some(strings::OTHER_MODEL_TITLE), Some(strings::OTHER_MODEL_ABOUT));
        dialog.set_extra_child(Some(&group));
        dialog.add_responses(&[("cancel", strings::CANCEL), ("use", strings::OTHER_MODEL_USE)]);
        dialog.set_response_appearance("use", libadwaita::ResponseAppearance::Suggested);
        dialog.set_response_enabled("use", false);
        dialog.set_default_response(Some("use"));
        dialog.set_close_response("cancel");
        dialog.set_focus(Some(&name));
        name.set_text(old.as_deref().unwrap_or_default());
        dialog.set_response_enabled("use", old.is_some());
        name.connect_changed({
            let dialog = dialog.downgrade();
            move |name| {
                if let Some(dialog) = dialog.upgrade() {
                    dialog.set_response_enabled("use", !name.text().trim().is_empty());
                }
            }
        });
        dialog.connect_response(Some("use"), {
            let this = Rc::downgrade(self);
            move |_, _| {
                let Some(this) = this.upgrade() else { return };
                let Some(provider) = config.providers.get(from.selected() as usize) else { return };
                this.choose(purpose, Some((provider.id.clone(), name.text().trim().into())));
            }
        });
        dialog.present(Some(&self.models));
    }

    fn opens(self: &Rc<Self>, button: &gtk4::Button, target: Target) {
        let this = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                this.open(target.clone());
            }
        });
    }

    fn open(self: &Rc<Self>, target: Target) {
        // A second click on the way to the dialog.
        if self.dialog.borrow().is_some() {
            return;
        }
        let dialog = ConnectDialog::open(&self.connect, target, self.send.clone());
        dialog.connect_closed({
            let this = Rc::downgrade(self);
            move || {
                if let Some(this) = this.upgrade() {
                    this.dialog.take();
                }
            }
        });
        *self.dialog.borrow_mut() = Some(dialog);
    }

    fn connected_row(self: &Rc<Self>, connected: &ConnectedRow) -> libadwaita::ActionRow {
        let row = plain_row(&connected.name, &connected.about);
        row.add_prefix(&mark(connected.service, 32));
        if connected.failed {
            let sign = gtk4::Image::new();
            show_outcome(&sign, Some(false));
            row.add_suffix(&sign);
        }
        if connected.again {
            let provider = connected.id.clone();
            let ask = move |this: &Rc<Self>| (this.send)(Command::ListModels { provider: provider.clone() });
            self.add_button(&row, strings::TRY_AGAIN, ask);
        }
        if let Some(target) = connected.renew.clone() {
            let signs_in = matches!(&target, Target::Service(service) if service.way == ai::Way::SignIn);
            let label = match signs_in {
                true => strings::SIGN_IN,
                false if connected.again => strings::NEW_KEY,
                false => strings::ENTER_KEY,
            };
            self.add_button(&row, label, move |this| this.open(target.clone()));
        }
        if connected.is_here() {
            self.add_button(&row, strings::REMOVE, |this| this.ask_to_remove());
            return row;
        }
        let (id, name) = (connected.id.clone(), connected.name.clone());
        self.add_button(&row, strings::DISCONNECT, move |this| this.ask_to_disconnect(&id, &name));
        row
    }

    fn add_button(self: &Rc<Self>, row: &libadwaita::ActionRow, label: &str, run: impl Fn(&Rc<Self>) + 'static) {
        let this = Rc::downgrade(self);
        button_in(row, label).connect_clicked(move |_| {
            if let Some(this) = this.upgrade() {
                run(&this);
            }
        });
    }

    fn ask_to_disconnect(&self, id: &str, name: &str) {
        let command = Command::Disconnect { provider: id.into() };
        self.ask(&strings::disconnect_title(name), strings::DISCONNECT_ABOUT, strings::DISCONNECT, command);
    }

    fn ask_to_remove(&self) {
        let (title, about) = (strings::REMOVE_DOWNLOAD, strings::REMOVE_DOWNLOAD_ABOUT);
        self.ask(title, about, strings::REMOVE, Command::RemoveOnDevice);
    }

    /// Before something goes.
    fn ask(&self, title: &str, about: &str, yes: &str, command: Command) {
        let dialog = libadwaita::AlertDialog::new(Some(title), Some(about));
        dialog.add_responses(&[("cancel", strings::CANCEL), ("yes", yes)]);
        dialog.set_response_appearance("yes", libadwaita::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        dialog.connect_response(Some("yes"), {
            let send = self.send.clone();
            move |_, _| send(command.clone())
        });
        dialog.present(Some(&self.connected));
    }
}

impl ModelRow {
    fn new(purpose: Purpose) -> Self {
        let title = strings::purpose_title(purpose);
        let words =
            gtk4::PropertyExpression::new(gtk4::StringObject::static_type(), None::<&gtk4::Expression>, "string");
        let row = libadwaita::ComboRow::builder()
            .title(title)
            .use_markup(false)
            .enable_search(true)
            .search_match_mode(gtk4::StringFilterMatchMode::Substring)
            .expression(&words)
            .build();
        row.set_factory(Some(&names(None)));
        row.set_list_factory(Some(&names(Some(&row))));
        let outcome = gtk4::Image::new();
        row.add_suffix(&outcome);
        let button = button_in(&row, strings::TEST);
        let progress = gtk4::ProgressBar::builder().margin_start(12).margin_end(12).build();
        progress.set_margin_top(10);
        progress.set_margin_bottom(10);
        progress.update_property(&[gtk4::accessible::Property::Label(strings::GETTING_READY)]);
        let progress_row = libadwaita::PreferencesRow::builder().activatable(false).focusable(false).build();
        progress_row.set_child(Some(&progress));
        Self {
            purpose,
            row,
            button,
            outcome,
            does: Cell::new(RowButton::Test),
            progress,
            progress_row,
            choices: RefCell::default(),
            selected: Cell::new(0),
        }
    }

    fn show(&self, view: &ai::ModelRow) {
        // Only if it is another one: this closes a list that is open.
        if *self.choices.borrow() != view.choices {
            let labels: Vec<&str> = view.choices.iter().map(|choice| choice.label.as_str()).collect();
            self.row.set_model(Some(&gtk4::StringList::new(&labels)));
            *self.choices.borrow_mut() = view.choices.clone();
        }
        self.selected.set(view.selected as u32);
        self.row.set_selected(view.selected as u32);
        self.row.set_subtitle(&view.about);
        if self.does.replace(view.button) != view.button {
            let label = match view.button {
                RowButton::Test => strings::TEST,
                RowButton::SetUp => strings::SET_UP,
                RowButton::Cancel => strings::CANCEL,
                RowButton::TryAgain => strings::TRY_AGAIN,
            };
            self.button.set_label(label);
            name_button(&self.button, label, &self.row);
        }
        self.button.set_sensitive(view.can_press);
        show_outcome(&self.outcome, view.works);
        if let Some((done, bytes)) = view.progress {
            self.progress.set_fraction(done as f64 / bytes.max(1) as f64);
            let value = strings::done_of(done, bytes);
            self.progress.update_property(&[gtk4::accessible::Property::ValueText(&value)]);
        }
    }
}

/// The labels a dropdown makes by itself cut names off after 20 letters. `list_of`: with a mark at
/// the one that is chosen there.
pub fn names(list_of: Option<&libadwaita::ComboRow>) -> gtk4::SignalListItemFactory {
    let factory = gtk4::SignalListItemFactory::new();
    let chosen = list_of.map(|row| row.property_expression_weak("selected-item"));
    factory.connect_setup(move |_, item| {
        let label = gtk4::Label::builder()
            .xalign(if chosen.is_some() { 0.0 } else { 1.0 })
            .hexpand(true)
            .ellipsize(gtk4::pango::EllipsizeMode::End)
            .max_width_chars(36)
            .build();
        let line = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        line.append(&label);
        let own = gtk4::ListItem::this_expression("item");
        let name = own.chain_property::<gtk4::StringObject>("string");
        name.bind(&label, "label", Some(item));
        if let Some(chosen) = &chosen {
            let mark = gtk4::Image::from_icon_name("object-select-symbolic");
            line.append(&mark);
            let opacity =
                glib::closure!(|_: Option<glib::Object>, own: Option<glib::Object>, chosen: Option<glib::Object>| {
                    if own == chosen { 1.0_f64 } else { 0.0 }
                });
            let opacity = gtk4::ClosureExpression::new::<f64>([own.upcast_ref(), chosen.upcast_ref()], opacity);
            opacity.bind(&mark, "opacity", Some(item));
        } else {
            // Or a long error beside it would leave no room for more than one letter.
            let letters = glib::closure!(|_: Option<glib::Object>, name: Option<&str>| {
                // A little more than there are letters: "None" is wider than four average ones.
                name.map_or(0, |name| (name.chars().count() + 2).min(24) as i32)
            });
            name.chain_closure::<i32>(letters).bind(&label, "width-chars", Some(item));
        }
        if let Some(item) = item.downcast_ref::<gtk4::ListItem>() {
            item.set_child(Some(&line));
        }
    });
    factory
}

/// The words beside it say the same. `None` if there is nothing to say yet.
fn show_outcome(sign: &gtk4::Image, works: Option<bool>) {
    let (icon, class) =
        if works == Some(true) { ("object-select-symbolic", "success") } else { ("dialog-warning-symbolic", "error") };
    sign.set_icon_name(Some(icon));
    sign.set_css_classes(&[class]);
    sign.set_visible(works.is_some());
}

/// What a server says in an error may look like markup.
fn plain_row(title: &str, subtitle: &str) -> libadwaita::ActionRow {
    libadwaita::ActionRow::builder().use_markup(false).title(title).subtitle(subtitle).build()
}

/// At the end of a row, and named after it.
pub fn button_in(row: &impl IsA<libadwaita::ActionRow>, label: &str) -> gtk4::Button {
    let button = gtk4::Button::with_label(label);
    button.set_valign(gtk4::Align::Center);
    row.as_ref().add_suffix(&button);
    name_button(&button, label, row);
    button
}

/// Otherwise it is called by the text on it, which is the same in every row.
fn name_button(button: &gtk4::Button, label: &str, row: &impl IsA<libadwaita::ActionRow>) {
    let name = strings::button_of(label, &row.as_ref().title());
    button.reset_relation(gtk4::AccessibleRelation::LabelledBy);
    button.update_property(&[gtk4::accessible::Property::Label(&name)]);
}

/// The whole row is the button.
fn row_to_connect(
    service: Option<&str>,
    name: &str,
    about: &str,
    label: &str,
) -> (libadwaita::ActionRow, gtk4::Button) {
    let row = plain_row(name, about);
    row.add_prefix(&mark(service, 32));
    let button = button_in(&row, label);
    row.set_activatable_widget(Some(&button));
    // The row has just given it its own name.
    name_button(&button, label, &row);
    (row, button)
}
