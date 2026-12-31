//! Applications as people know them, and choosing one.

use std::rc::Rc;

use gtk4::{gio, prelude::*};
use libadwaita::prelude::*;

use crate::strings;

/// An entry of the settings, which holds only an identifier.
pub struct App {
    pub id: String,
    pub name: String,
    icon: Option<gio::Icon>,
}

impl App {
    fn of(info: &gio::AppInfo) -> Option<Self> {
        let id = info.id()?;
        let id = id.strip_suffix(".desktop").unwrap_or(&id).to_string();
        Some(Self { id, name: info.display_name().into(), icon: info.icon() })
    }

    /// The program may not be installed, or not under this name.
    pub fn named(id: &str) -> Self {
        let known = gio::AppInfo::all().iter().filter_map(Self::of).find(|app| app.id.eq_ignore_ascii_case(id));
        known.unwrap_or_else(|| Self { id: id.into(), name: name_from(id), icon: None })
    }

    pub fn row(&self) -> libadwaita::ActionRow {
        let row = libadwaita::ActionRow::builder().use_markup(false).title(&self.name).subtitle(&self.id).build();
        let missing = || gio::ThemedIcon::new("application-x-executable").upcast();
        let icon = gtk4::Image::from_gicon(&self.icon.clone().unwrap_or_else(missing));
        icon.set_pixel_size(28);
        row.add_prefix(&icon);
        row
    }
}

/// "KeePassXC" from "org.keepassxc.KeePassXC".
fn name_from(id: &str) -> String {
    match id {
        "1password" | "com.onepassword.OnePassword" => "1Password".into(),
        "bitwarden" | "com.bitwarden.desktop" => "Bitwarden".into(),
        "org.gnome.seahorse.Application" => "Passwords and Keys".into(),
        "org.gnome.World.Secrets" => "Secrets".into(),
        "org.kde.kwalletmanager" => "KWallet".into(),
        _ => id.rsplit('.').next().filter(|name| !name.is_empty()).unwrap_or(id).into(),
    }
}

/// Lists what is installed, besides `chosen`.
pub fn choose(over: &impl IsA<gtk4::Widget>, chosen: Vec<String>, on_choice: impl Fn(String) + 'static) {
    let mut apps: Vec<App> = gio::AppInfo::all()
        .iter()
        .filter(|info| info.should_show())
        .filter_map(App::of)
        .filter(|app| !chosen.contains(&app.id))
        .collect();
    apps.sort_by_key(|app| app.name.to_lowercase());

    let dialog =
        libadwaita::Dialog::builder().title(strings::PRIVACY_CHOOSE).content_width(420).content_height(520).build();
    let on_choice: Rc<dyn Fn(String)> = {
        let dialog = dialog.downgrade();
        Rc::new(move |id| {
            on_choice(id);
            dialog.upgrade().inspect(|dialog| {
                dialog.close();
            });
        })
    };
    let search = gtk4::SearchEntry::builder().placeholder_text(strings::PRIVACY_SEARCH).build();
    let list = gtk4::ListBox::builder().selection_mode(gtk4::SelectionMode::None).valign(gtk4::Align::Start).build();
    list.add_css_class("boxed-list");
    let words: Vec<String> = apps.iter().map(|app| format!("{} {}", app.name, app.id).to_lowercase()).collect();
    for app in apps {
        let row = app.row();
        row.set_activatable(true);
        let on_choice = on_choice.clone();
        row.connect_activated(move |_| on_choice(app.id.clone()));
        list.append(&row);
    }
    // One that is not installed here yet, or not found.
    let other = libadwaita::ActionRow::builder().use_markup(false).activatable(true).visible(false).build();
    other.connect_activated({
        let (search, on_choice) = (search.clone(), on_choice.clone());
        move |_| on_choice(search.text().trim().into())
    });
    list.append(&other);
    let nothing = gtk4::Label::builder().label(strings::PRIVACY_NOTHING_FOUND).wrap(true).build();
    nothing.add_css_class("dim-label");
    list.set_placeholder(Some(&nothing));
    search.connect_search_changed({
        let list = list.clone();
        move |search| {
            let wanted = search.text().trim().to_lowercase();
            let mut found = 0;
            for (n, words) in words.iter().enumerate() {
                let matches = words.contains(&wanted);
                found += usize::from(matches);
                list.row_at_index(n as i32).inspect(|row| row.set_visible(matches));
            }
            other.set_title(&strings::privacy_add(search.text().trim()));
            other.set_visible(found == 0 && wanted.contains('.'));
        }
    });
    // Nobody has to go for the pointer after typing a name.
    search.connect_activate({
        let list = list.clone();
        move |search| {
            let rows = (0..).map_while(|n| list.row_at_index(n));
            if let Some(first) =
                rows.into_iter().find(|row| row.is_visible()).filter(|_| !search.text().trim().is_empty())
            {
                first.emit_activate();
            }
        }
    });
    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
    let scroll = gtk4::ScrolledWindow::builder().hscrollbar_policy(gtk4::PolicyType::Never).vexpand(true).build();
    let around = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    around.append(&list);
    around.set_margin_start(16);
    around.set_margin_end(16);
    around.set_margin_top(4);
    around.set_margin_bottom(16);
    search.set_margin_start(16);
    search.set_margin_end(16);
    scroll.set_child(Some(&around));
    column.append(&search);
    column.append(&scroll);
    let toolbar = libadwaita::ToolbarView::new();
    toolbar.add_top_bar(&libadwaita::HeaderBar::new());
    toolbar.set_content(Some(&column));
    dialog.set_child(Some(&toolbar));
    dialog.set_focus(Some(&search));
    dialog.present(Some(over));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_that_is_not_installed_still_has_a_name() {
        for (id, name) in [
            ("org.keepassxc.KeePassXC", "KeePassXC"),
            ("com.onepassword.OnePassword", "1Password"),
            ("firefox", "firefox"),
            ("org.", "org."),
        ] {
            assert_eq!(name_from(id), name);
        }
    }
}
