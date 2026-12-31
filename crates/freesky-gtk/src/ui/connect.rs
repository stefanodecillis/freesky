//! The dialog that connects one service or server: asks for what it needs, shows how far it is, and
//! closes when it is done.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use freesky_api::{
    Command,
    protocol::{ConnectStep, Connection},
};
use gtk4::{gio, prelude::*};
use libadwaita::prelude::*;

use crate::{
    ai::{Target, Way},
    strings,
    ui::mark::mark,
};

const WIDTH: i32 = 400;

pub struct ConnectDialog {
    dialog: libadwaita::Dialog,
    target: Target,
    fields: gtk4::Box,
    address: libadwaita::EntryRow,
    key: libadwaita::PasswordEntryRow,
    connect: gtk4::Button,
    waiting: gtk4::Box,
    waiting_for: gtk4::Label,
    browser: gtk4::Box,
    copy: gtk4::Button,
    trouble: gtk4::Box,
    message: gtk4::Label,
    hint: gtk4::Label,
    /// An attempt is under way. What the core says before that is about another one.
    running: Cell<bool>,
    /// What was opened in the browser.
    page: RefCell<String>,
    send: Rc<dyn Fn(Command)>,
}

impl ConnectDialog {
    /// Begins at once if there is nothing to ask for.
    pub fn open(parent: &impl IsA<gtk4::Widget>, target: Target, send: Rc<dyn Fn(Command)>) -> Rc<Self> {
        let (name, about, asks) = match &target {
            Target::Service(service) => (service.name, service.about, service.way == Way::Key),
            Target::Server(_) => (strings::A_SERVER, strings::SERVER_ABOUT, true),
        };

        let cancel = gtk4::Button::with_label(strings::CANCEL);
        let connect = gtk4::Button::with_label(strings::CONNECT);
        connect.add_css_class("suggested-action");
        let header =
            libadwaita::HeaderBar::builder().show_start_title_buttons(false).show_end_title_buttons(false).build();
        header.pack_start(&cancel);
        header.pack_end(&connect);

        let address = libadwaita::EntryRow::builder().title(strings::ADDRESS).activates_default(true).build();
        address.set_input_purpose(gtk4::InputPurpose::Url);
        let key = libadwaita::PasswordEntryRow::builder().title(strings::API_KEY).activates_default(true).build();
        let entries = libadwaita::PreferencesGroup::new();
        if let Target::Server(known) = &target {
            address.set_text(known);
            key.set_title(strings::KEY_IF_NEEDED);
            entries.add(&address);
        }
        entries.add(&key);
        entries.set_description(Some(strings::KEY_STAYS));
        let fields = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        fields.append(&text(about, "dim-label"));
        fields.append(&entries);
        if let Target::Service(service) = &target
            && let Some(page) = service.key_page()
        {
            let link = gtk4::LinkButton::with_label(page, strings::GET_KEY);
            link.add_css_class("freesky-link");
            link.set_halign(gtk4::Align::Start);
            fields.append(&link);
        }
        fields.set_visible(asks);

        let waiting_for = text("", "");
        waiting_for.set_hexpand(true);
        let waiting = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        waiting.append(&libadwaita::Spinner::builder().width_request(20).height_request(20).build());
        waiting.append(&waiting_for);

        // A page that shows an error does not come back to us, so the user has to say so.
        let again = gtk4::Button::with_label(strings::TRY_AGAIN);
        let copy = gtk4::Button::with_label(strings::COPY_LINK);
        let buttons = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        buttons.append(&again);
        buttons.append(&copy);
        let browser = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        if let Target::Service(service) = &target {
            browser.append(&text(strings::browser_help(service.id), "dim-label"));
        }
        browser.append(&buttons);

        let message = text("", "heading");
        let hint = text("", "dim-label");
        let words = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        words.append(&message);
        words.append(&hint);
        let icon = gtk4::Image::from_icon_name("dialog-warning-symbolic");
        icon.add_css_class("error");
        icon.set_valign(gtk4::Align::Start);
        let trouble = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        trouble.append(&icon);
        trouble.append(&words);

        // Whoever pastes a key sees whose it is.
        let whose = mark(if let Target::Service(service) = &target { Some(service.id) } else { None }, 48);
        whose.set_halign(gtk4::Align::Center);
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 18);
        content.append(&whose);
        content.set_width_request(WIDTH);
        content.set_margin_top(12);
        content.set_margin_bottom(24);
        content.set_margin_start(24);
        content.set_margin_end(24);
        for part in [&fields, &waiting, &browser, &trouble] {
            content.append(part);
        }
        for part in [&waiting, &browser, &trouble] {
            part.set_visible(false);
        }

        let toolbar = libadwaita::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&content));
        let dialog = libadwaita::Dialog::builder()
            .title(strings::connect_title(name))
            .follows_content_size(true)
            .child(&toolbar)
            .default_widget(&connect)
            .build();

        let this = Rc::new(Self {
            dialog,
            target,
            fields,
            address,
            key,
            connect,
            waiting,
            waiting_for,
            browser,
            copy,
            trouble,
            message,
            hint,
            running: Cell::new(false),
            page: RefCell::default(),
            send,
        });
        let on_click = |button: &gtk4::Button, run: fn(&Rc<Self>)| {
            let this = Rc::downgrade(&this);
            button.connect_clicked(move |_| {
                if let Some(this) = this.upgrade() {
                    run(&this);
                }
            });
        };
        on_click(&cancel, |this| {
            this.dialog.close();
        });
        on_click(&this.connect, Self::begin);
        on_click(&again, |this| {
            // The core gives the attempt before it up.
            this.running.set(false);
            this.begin();
        });
        this.copy.connect_clicked({
            let this = Rc::downgrade(&this);
            move |button| {
                let Some(this) = this.upgrade() else { return };
                button.clipboard().set_text(&this.page.borrow());
                button.set_label(strings::SHORTCUTS_COPIED);
            }
        });
        for entry in [&this.address, this.key.upcast_ref::<libadwaita::EntryRow>()] {
            let this = Rc::downgrade(&this);
            entry.connect_changed(move |_| {
                if let Some(this) = this.upgrade() {
                    this.connect.set_sensitive(this.is_complete());
                }
            });
        }
        this.dialog.connect_closed({
            let this = Rc::downgrade(&this);
            move |_| {
                if let Some(this) = this.upgrade()
                    && this.running.take()
                {
                    (this.send)(Command::CancelConnect);
                }
            }
        });

        this.connect.set_sensitive(this.is_complete());
        this.connect.set_visible(asks);
        if asks {
            // Whoever is here a second time has the right address.
            let has_address = !this.address.text().is_empty() || matches!(this.target, Target::Service(_));
            let first: &gtk4::Widget = if has_address { this.key.upcast_ref() } else { this.address.upcast_ref() };
            this.dialog.set_focus(Some(first));
        }
        this.dialog.present(Some(parent));
        if !asks {
            this.begin();
        }
        this
    }

    pub fn connect_closed(&self, run: impl Fn() + 'static) {
        self.dialog.connect_closed(move |_| run());
    }

    fn is_complete(&self) -> bool {
        match &self.target {
            Target::Service(service) => service.way != Way::Key || !self.key.text().trim().is_empty(),
            Target::Server(_) => !self.address.text().trim().is_empty(),
        }
    }

    fn begin(self: &Rc<Self>) {
        if self.running.get() || !self.is_complete() {
            return;
        }
        let key = Some(self.key.text().trim().to_string()).filter(|key| !key.is_empty());
        let to = match &self.target {
            Target::Service(service) => Connection::Service { service: service.id.into(), key },
            Target::Server(_) => Connection::Server { address: self.address.text().trim().into(), key },
        };
        self.running.set(true);
        self.page.borrow_mut().clear();
        self.trouble.set_visible(false);
        self.fields.set_sensitive(false);
        self.connect.set_sensitive(false);
        self.wait_for(strings::CONNECTING);
        (self.send)(Command::Connect { to });
    }

    /// `step`: how far the core is, `None` if it has not said anything yet.
    pub fn show(self: &Rc<Self>, step: Option<&ConnectStep>) {
        if !self.running.get() {
            return;
        }
        match step {
            None => {}
            Some(ConnectStep::Checking) => {
                self.browser.set_visible(false);
                self.wait_for(strings::CHECKING);
            }
            Some(ConnectStep::Browser { url }) => {
                // This is called for every change of anything, and one page is enough.
                if *self.page.borrow() != *url {
                    self.page.replace(url.clone());
                    self.copy.set_label(strings::COPY_LINK);
                    self.browser.set_visible(true);
                    self.wait_for(strings::IN_THE_BROWSER);
                    self.open_page();
                }
            }
            Some(ConnectStep::Failed { message, hint }) => self.fail(message, hint.as_deref()),
            Some(ConnectStep::Done { .. } | ConnectStep::Cancelled) => {
                self.running.set(false);
                self.dialog.close();
            }
        }
    }

    fn wait_for(&self, what: &str) {
        self.waiting_for.set_text(what);
        self.waiting.set_visible(true);
    }

    fn fail(&self, message: &str, hint: Option<&str>) {
        self.running.set(false);
        self.waiting.set_visible(false);
        self.browser.set_visible(false);
        self.message.set_text(message);
        self.hint.set_text(hint.unwrap_or_default());
        self.hint.set_visible(hint.is_some());
        self.trouble.set_visible(true);
        self.trouble.announce(message, gtk4::AccessibleAnnouncementPriority::High);
        self.fields.set_sensitive(true);
        self.connect.set_label(strings::TRY_AGAIN);
        self.connect.set_visible(true);
        self.connect.set_sensitive(true);
        if self.fields.is_visible() {
            // As when it was opened: an address that was known already is not what is wrong.
            let is_new_address = matches!(&self.target, Target::Server(known) if known.is_empty());
            let first: &gtk4::Widget = if is_new_address { self.address.upcast_ref() } else { self.key.upcast_ref() };
            first.grab_focus();
        } else {
            self.connect.grab_focus();
        }
    }

    fn open_page(self: &Rc<Self>) {
        let window = self.dialog.root().and_downcast::<gtk4::Window>();
        let this = Rc::downgrade(self);
        gtk4::UriLauncher::new(&self.page.borrow()).launch(window.as_ref(), gio::Cancellable::NONE, move |opened| {
            if opened.is_err()
                && let Some(this) = this.upgrade()
                && this.browser.is_visible()
            {
                this.wait_for(strings::NO_BROWSER);
            }
        });
    }
}

fn text(words: &str, class: &str) -> gtk4::Label {
    let label = gtk4::Label::builder()
        .label(words)
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(gtk4::pango::WrapMode::WordChar)
        .max_width_chars(40)
        .build();
    if !class.is_empty() {
        label.add_css_class(class);
    }
    label
}
