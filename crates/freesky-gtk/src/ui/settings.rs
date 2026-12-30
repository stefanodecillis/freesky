//! Settings window built with libadwaita PreferencesPage inside a standalone
//! NavigationSplitView window so it is never cramped inside the 420 px bar.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use freesky_api::{
    Command, Config, SessionState,
    config::{ActionSpeed, Decision, General, ModelSpeed, Telemetry, Updates, WorkingAnimation},
};
use gtk4::{glib, prelude::*};
use libadwaita::prelude::*;

use crate::{
    shortcuts::{hyprland_snippet, sway_snippet},
    state::ViewState,
    strings,
    ui::{
        ai::AiGroups,
        apps::{self, App},
        diagnostics::DiagnosticsPage,
        memory::MemoryPage,
        motion::Motion,
        open_page,
        recorder::{ShortcutRow, is_kept_by_gnome},
        telemetry::{Change, UsageGroup},
        updates::{UpdateChoice, UpdateGroup},
    },
    updates::command,
};

const SETTINGS_WIDTH: i32 = 760;
const SETTINGS_HEIGHT: i32 = 580;

const RESUME_OPTIONS: &[Option<u32>] = &[None, Some(1), Some(2), Some(3), Some(5), Some(10)];
const DECISIONS: &[Decision] = &[Decision::Deny, Decision::Confirm, Decision::Automatic, Decision::Allow];

pub struct SettingsCallbacks {
    pub on_config_changed: Box<dyn Fn(Config)>,
    /// From the page about AI.
    pub on_command: Rc<dyn Fn(Command)>,
    pub on_update: Rc<dyn Fn(UpdateChoice)>,
    pub on_geometry_changed: Box<dyn Fn()>,
}

pub struct SettingsWindow {
    window: libadwaita::Window,
    pages: gtk4::ListBox,
    config: Rc<RefCell<Config>>,
    last_rendered_config: RefCell<Option<Config>>,
    times_configured: Cell<u32>,
    syncing: Rc<RefCell<bool>>,
    callbacks: Rc<SettingsCallbacks>,

    ai: Rc<AiGroups>,
    memory: Rc<MemoryPage>,
    updates: UpdateGroup,

    // Appearance page
    animations: Vec<(WorkingAnimation, gtk4::ToggleButton)>,

    // Control page
    action_speed_row: libadwaita::ComboRow,
    model_speed_row: libadwaita::ComboRow,
    keep_focus_row: libadwaita::SwitchRow,
    resume_after_row: libadwaita::ComboRow,
    long_tasks_row: libadwaita::SwitchRow,
    max_turns_row: libadwaita::SpinRow,

    // Voice page
    listen_on_open_row: libadwaita::SwitchRow,
    replies_aloud_row: libadwaita::SwitchRow,
    voice_name_row: libadwaita::EntryRow,

    // Privacy page
    excluded_group: libadwaita::PreferencesGroup,
    /// The core takes no change to these while a task runs.
    guarded: Vec<gtk4::Widget>,
    locked: libadwaita::Banner,
    excluded_rows: RefCell<Vec<gtk4::Widget>>,
    usage: UsageGroup,
    diagnostics: Rc<DiagnosticsPage>,

    // Safety page
    safety_communicate: libadwaita::ComboRow,
    safety_agree: libadwaita::ComboRow,
    safety_delete: libadwaita::ComboRow,
    safety_purchase: libadwaita::ComboRow,
    safety_credential: libadwaita::ComboRow,
    safety_security: libadwaita::ComboRow,
    safety_privileged: libadwaita::ComboRow,
    confirm_unknown_row: libadwaita::SwitchRow,

    // Shortcuts page
    shortcut_toggle_row: ShortcutRow,
    shortcut_stop_row: ShortcutRow,
    shortcut_mute_row: ShortcutRow,
    launch_at_login_row: libadwaita::SwitchRow,
    sway_code_label: gtk4::Label,
    hyprland_code_label: gtk4::Label,

    // Custom instructions page
    instructions_view: gtk4::TextView,
    inside_row: libadwaita::SwitchRow,
}

impl SettingsWindow {
    pub fn new(app: &libadwaita::Application, callbacks: SettingsCallbacks) -> Rc<Self> {
        let callbacks = Rc::new(callbacks);
        let config = Rc::new(RefCell::new(Config::default()));
        let syncing = Rc::new(RefCell::new(false));

        let window = libadwaita::Window::builder()
            .application(app)
            .title(strings::SETTINGS_TITLE)
            .default_width(SETTINGS_WIDTH)
            .default_height(SETTINGS_HEIGHT)
            .hide_on_close(true)
            .build();

        let stack = gtk4::Stack::new();
        stack.set_transition_type(gtk4::StackTransitionType::Crossfade);
        stack.set_transition_duration(120);

        // Build each preferences page
        let ai = AiGroups::new(callbacks.on_command.clone());
        let ai_page = libadwaita::PreferencesPage::new();
        ai.groups().into_iter().for_each(|group| ai_page.add(group));
        let change_updates = {
            let (config, callbacks) = (config.clone(), callbacks.clone());
            move |change: &dyn Fn(&mut Updates)| {
                let mut next = config.borrow().clone();
                change(&mut next.updates);
                (callbacks.on_config_changed)(next);
            }
        };
        let updates = UpdateGroup::new(Rc::new(change_updates), callbacks.on_update.clone());
        let (general_page, animations, launch_at_login_row) =
            build_general_page(&config, &syncing, &callbacks, &updates);
        let (
            control_page,
            action_speed_row,
            model_speed_row,
            keep_focus_row,
            resume_after_row,
            long_tasks_row,
            max_turns_row,
        ) = build_control_page(&config, &syncing, &callbacks);
        let (voice_page, listen_on_open_row, replies_aloud_row, voice_name_row) =
            build_voice_page(&config, &syncing, &callbacks);
        let memory = MemoryPage::new(callbacks.on_command.clone());
        let change_telemetry = {
            let (config, callbacks) = (config.clone(), callbacks.clone());
            move |change: &dyn Fn(&mut Telemetry)| {
                let mut next = config.borrow().clone();
                change(&mut next.telemetry);
                (callbacks.on_config_changed)(next);
            }
        };
        let change_telemetry: Rc<Change> = Rc::new(change_telemetry);
        let usage = UsageGroup::new(change_telemetry.clone());
        let (privacy_page, excluded_group) = build_privacy_page(&config, &callbacks, &usage);
        let diagnostics = DiagnosticsPage::new(change_telemetry, callbacks.on_command.clone());
        let (
            safety_page,
            safety_communicate,
            safety_agree,
            safety_delete,
            safety_purchase,
            safety_credential,
            safety_security,
            safety_privileged,
            confirm_unknown_row,
        ) = build_safety_page(&config, &syncing, &callbacks);
        let (shortcut_toggle_row, shortcut_stop_row, shortcut_mute_row, sway_code_label, hyprland_code_label) =
            add_shortcuts(&general_page, &config, &callbacks);
        general_page.add(&build_about());
        let (instructions_page, instructions_view) = build_instructions_page(&config, &syncing, &callbacks);
        let (lab_page, inside_row) = build_lab_page(&config, &syncing, &callbacks);

        stack.add_named(&ai_page, Some("ai"));
        stack.add_named(&general_page, Some("general"));
        stack.add_named(&control_page, Some("control"));
        stack.add_named(&voice_page, Some("voice"));
        stack.add_named(memory.widget(), Some("memory"));
        stack.add_named(&privacy_page, Some("privacy"));
        stack.add_named(&safety_page, Some("safety"));
        stack.add_named(&instructions_page, Some("instructions"));
        stack.add_named(diagnostics.widget(), Some("diagnostics"));
        stack.add_named(&lab_page, Some("lab"));

        // Left navigation sidebar
        let nav_items: &[(&str, &str, &str)] = &[
            ("ai", strings::NAV_AI, "network-server-symbolic"),
            // The same order as on macOS.
            ("general", strings::NAV_GENERAL, "preferences-system-symbolic"),
            ("control", strings::NAV_CONTROL, "input-mouse-symbolic"),
            ("voice", strings::NAV_VOICE, "audio-input-microphone-symbolic"),
            ("memory", strings::NAV_MEMORY, "user-bookmarks-symbolic"),
            ("safety", strings::NAV_SAFETY, "security-high-symbolic"),
            ("privacy", strings::NAV_PRIVACY, "view-conceal-symbolic"),
            ("instructions", strings::NAV_INSTRUCTIONS, "document-edit-symbolic"),
            ("diagnostics", strings::NAV_DIAGNOSTICS, "power-profile-performance-symbolic"),
            ("lab", strings::NAV_LAB, "applications-science-symbolic"),
        ];

        let sidebar_list = gtk4::ListBox::new();
        sidebar_list.add_css_class("navigation-sidebar");
        sidebar_list.set_selection_mode(gtk4::SelectionMode::Single);
        // Tab goes on to the page, and not through all the others first.
        sidebar_list.set_tab_behavior(gtk4::ListTabBehavior::Item);

        for (id, label, icon_name) in nav_items {
            let row_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
            row_box.set_margin_top(6);
            row_box.set_margin_bottom(6);
            row_box.set_margin_start(6);
            row_box.set_margin_end(6);
            let icon = gtk4::Image::from_icon_name(icon_name);
            icon.set_pixel_size(16);
            row_box.append(&icon);
            let lbl = gtk4::Label::new(Some(label));
            lbl.set_xalign(0.0);
            row_box.append(&lbl);

            let row = gtk4::ListBoxRow::new();
            row.set_widget_name(id);
            row.set_child(Some(&row_box));
            sidebar_list.append(&row);
        }

        let content_header = libadwaita::HeaderBar::new();
        let content_title = libadwaita::WindowTitle::new(strings::NAV_AI, "");
        content_header.set_title_widget(Some(&content_title));

        {
            let stack = stack.clone();
            let content_title = content_title.clone();
            sidebar_list.connect_row_selected(move |_, row| {
                let Some(row) = row else {
                    return;
                };
                let name = row.widget_name();
                stack.set_visible_child_name(name.as_str());
                if let Some((_, title, _)) = nav_items.iter().find(|(id, _, _)| *id == name.as_str()) {
                    content_title.set_title(title);
                }
            });
        }
        if let Some(first_row) = sidebar_list.row_at_index(0) {
            sidebar_list.select_row(Some(&first_row));
        }

        let sidebar_scroll = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vscrollbar_policy(gtk4::PolicyType::Automatic)
            .child(&sidebar_list)
            .build();
        let sidebar_toolbar = libadwaita::ToolbarView::new();
        let sidebar_header = libadwaita::HeaderBar::new();
        sidebar_header.set_title_widget(Some(&libadwaita::WindowTitle::new(strings::SETTINGS_TITLE, "")));
        sidebar_toolbar.add_top_bar(&sidebar_header);
        let search = add_search(&window, &sidebar_list, &stack);
        let magnifier = gtk4::ToggleButton::builder().icon_name("system-search-symbolic").build();
        magnifier.set_tooltip_text(Some(strings::SETTINGS_SEARCH));
        magnifier.update_property(&[gtk4::accessible::Property::Label(strings::SETTINGS_SEARCH)]);
        magnifier.bind_property("active", &search, "search-mode-enabled").bidirectional().sync_create().build();
        sidebar_header.pack_start(&magnifier);
        sidebar_toolbar.add_top_bar(&search);
        sidebar_toolbar.set_content(Some(&sidebar_scroll));

        let content_toolbar = libadwaita::ToolbarView::new();
        content_toolbar.add_top_bar(&content_header);
        let locked = libadwaita::Banner::new(strings::SETTINGS_LOCKED);
        content_toolbar.add_top_bar(&locked);
        content_toolbar.set_content(Some(&stack));

        let split = libadwaita::NavigationSplitView::new();
        split.set_min_sidebar_width(185.0);
        split.set_max_sidebar_width(220.0);
        split.set_sidebar(Some(&libadwaita::NavigationPage::new(&sidebar_toolbar, strings::SETTINGS_TITLE)));
        split.set_content(Some(&libadwaita::NavigationPage::new(&content_toolbar, strings::NAV_AI)));

        window.set_content(Some(&split));

        // Report own geometry for SetOwnWindows
        {
            let cb = callbacks.clone();
            window.connect_map(move |win| {
                let cb_layout = cb.clone();
                if let Some(surface) = win.surface() {
                    surface.connect_layout(move |_, _, _| (cb_layout.on_geometry_changed)());
                }
                (cb.on_geometry_changed)();
            });
        }
        {
            let cb = callbacks.clone();
            window.connect_unmap(move |_| (cb.on_geometry_changed)());
        }

        Rc::new(Self {
            window,
            pages: sidebar_list,
            guarded: vec![
                safety_page.upcast(),
                instructions_page.upcast(),
                excluded_group.clone().upcast(),
                long_tasks_row.clone().upcast(),
                inside_row.clone().upcast(),
            ],
            locked,
            config,
            last_rendered_config: RefCell::new(None),
            times_configured: Cell::new(0),
            syncing,
            callbacks,
            ai,
            memory,
            updates,
            animations,
            action_speed_row,
            model_speed_row,
            keep_focus_row,
            resume_after_row,
            long_tasks_row,
            max_turns_row,
            listen_on_open_row,
            replies_aloud_row,
            voice_name_row,
            excluded_group,
            excluded_rows: RefCell::new(Vec::new()),
            usage,
            diagnostics,
            safety_communicate,
            safety_agree,
            safety_delete,
            safety_purchase,
            safety_credential,
            safety_security,
            safety_privileged,
            confirm_unknown_row,
            shortcut_toggle_row,
            shortcut_stop_row,
            shortcut_mute_row,
            launch_at_login_row,
            sway_code_label,
            hyprland_code_label,
            instructions_view,
            inside_row,
        })
    }

    pub fn present(&self) {
        self.memory.opened();
        self.window.present();
    }

    /// Where the updates are.
    pub fn present_general(&self) {
        let row = (0..).map_while(|n| self.pages.row_at_index(n)).find(|row| row.widget_name() == "general");
        self.pages.select_row(row.as_ref());
        self.present();
    }

    /// For a question about it.
    pub fn window(&self) -> &libadwaita::Window {
        &self.window
    }

    pub fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    /// Reconciles settings widgets with `ViewState` without triggering feedback loops.
    pub fn render(&self, state: &ViewState) {
        self.ai.render(state);
        self.memory.render(state);
        self.usage.render(state);
        self.diagnostics.render(state);
        self.updates.render(state);

        let is_locked = state.session == SessionState::Executing;
        self.locked.set_revealed(is_locked);
        for widget in &self.guarded {
            widget.set_sensitive(!is_locked);
        }
        self.max_turns_row.set_sensitive(!is_locked && !state.config.control.long_tasks);

        // Settings that come back unchanged mean that a change was refused, and the switch shows it still.
        let same = self.times_configured.replace(state.times_configured) == state.times_configured;
        if same && self.last_rendered_config.borrow().as_ref() == Some(&state.config) {
            return;
        }
        *self.last_rendered_config.borrow_mut() = Some(state.config.clone());

        *self.syncing.borrow_mut() = true;
        *self.config.borrow_mut() = state.config.clone();

        // Appearance
        for (animation, button) in &self.animations {
            button.set_active(*animation == state.config.general.working_animation);
        }

        // Control
        self.action_speed_row.set_selected(match state.config.control.action_speed {
            ActionSpeed::Deliberate => 0,
            ActionSpeed::Balanced => 1,
            ActionSpeed::Fast => 2,
        });
        self.model_speed_row.set_selected(match state.config.control.model_speed {
            ModelSpeed::Default => 0,
            ModelSpeed::Fastest => 1,
        });
        self.keep_focus_row.set_active(state.config.control.keep_focus);
        let resume_idx =
            RESUME_OPTIONS.iter().position(|opt| *opt == state.config.control.resume_after_secs).unwrap_or(3) as u32;
        self.resume_after_row.set_selected(resume_idx);
        self.long_tasks_row.set_active(state.config.control.long_tasks);
        self.max_turns_row.set_value(f64::from(state.config.control.max_turns));

        // Voice
        self.listen_on_open_row.set_active(state.config.voice.listen_on_open);
        self.replies_aloud_row.set_active(state.config.voice.replies_aloud);
        let voice_str = state.config.voice.voice.as_deref().unwrap_or("");
        if self.voice_name_row.text().as_str() != voice_str {
            self.voice_name_row.set_text(voice_str);
        }

        // Privacy
        let excl_desc = if state.capabilities.excludes_apps {
            strings::PRIVACY_EXCLUDED_DESC_BLANK
        } else {
            strings::PRIVACY_EXCLUDED_DESC_PAUSE
        };
        self.excluded_group.set_description(Some(excl_desc));
        self.rebuild_excluded_rows(&state.config.privacy.excluded_apps);

        // Safety
        self.safety_communicate.set_selected(decision_index(state.config.safety.communicate));
        self.safety_agree.set_selected(decision_index(state.config.safety.agree));
        self.safety_delete.set_selected(decision_index(state.config.safety.delete));
        self.safety_purchase.set_selected(decision_index(state.config.safety.purchase));
        self.safety_credential.set_selected(decision_index(state.config.safety.credential));
        self.safety_security.set_selected(decision_index(state.config.safety.security));
        self.safety_privileged.set_selected(decision_index(state.config.safety.privileged));
        self.confirm_unknown_row.set_active(state.config.safety.confirm_unknown_targets);

        // Shortcuts
        self.shortcut_toggle_row.show(&state.config.general.shortcut);
        self.shortcut_stop_row.show(&state.config.general.stop_shortcut);
        self.shortcut_mute_row.show(&state.config.general.mute_shortcut);
        self.launch_at_login_row.set_active(state.config.general.launch_at_login);
        self.sway_code_label.set_text(&sway_snippet(&state.config.general, command()));
        self.hyprland_code_label.set_text(&hyprland_snippet(&state.config.general, command()));

        // Lab. What is on can always be switched off.
        let (possible, on) = (state.capabilities.inside_apps, state.config.lab.inside_apps);
        self.inside_row.set_active(on);
        self.inside_row.set_sensitive(!is_locked && (possible || on));

        // Custom instructions
        let buf = self.instructions_view.buffer();
        let cur = buf.text(&buf.start_iter(), &buf.end_iter(), false).to_string();
        if cur != state.config.general.custom_instructions {
            buf.set_text(&state.config.general.custom_instructions);
        }

        *self.syncing.borrow_mut() = false;
    }

    fn rebuild_excluded_rows(&self, apps: &[String]) {
        for widget in self.excluded_rows.borrow_mut().drain(..) {
            self.excluded_group.remove(&widget);
        }
        // The same program goes by another name in a Flatpak. For the user it is one.
        let mut named: Vec<(App, Vec<String>)> = Vec::new();
        for id in apps {
            let app = App::named(id);
            match named.iter_mut().find(|(known, _)| known.name == app.name) {
                Some((_, ids)) => ids.push(id.clone()),
                None => named.push((app, vec![id.clone()])),
            }
        }
        for (app, ids) in named {
            let row = app.row();
            row.set_subtitle("");
            row.set_tooltip_text(Some(&ids.join(", ")));
            let remove = gtk4::Button::from_icon_name("user-trash-symbolic");
            remove.add_css_class("flat");
            remove.set_valign(gtk4::Align::Center);
            remove.set_tooltip_text(Some(strings::PRIVACY_REMOVE_APP));
            let label = strings::button_of(strings::PRIVACY_REMOVE_APP, &app.name);
            remove.update_property(&[gtk4::accessible::Property::Label(&label)]);
            {
                let cfg_ref = self.config.clone();
                let cb = self.callbacks.clone();
                remove.connect_clicked(move |_| {
                    let mut next = cfg_ref.borrow().clone();
                    next.privacy.excluded_apps.retain(|app| !ids.contains(app));
                    (cb.on_config_changed)(next);
                });
            }
            row.add_suffix(&remove);
            self.excluded_group.add(&row);
            self.excluded_rows.borrow_mut().push(row.upcast());
        }
    }
}

/// Leaves only the pages with something of that name on them. Typing anywhere begins it.
fn add_search(window: &libadwaita::Window, list: &gtk4::ListBox, stack: &gtk4::Stack) -> gtk4::SearchBar {
    let entry = gtk4::SearchEntry::builder().placeholder_text(strings::SETTINGS_SEARCH).hexpand(true).build();
    let bar = gtk4::SearchBar::builder().child(&entry).build();
    bar.connect_entry(&entry);
    let nothing = gtk4::Label::builder().label(strings::SETTINGS_NOTHING_FOUND).margin_top(12).build();
    nothing.add_css_class("dim-label");
    list.set_placeholder(Some(&nothing));
    list.set_filter_func({
        let (entry, stack) = (entry.clone(), stack.clone());
        move |row| {
            let wanted = entry.text().trim().to_lowercase();
            let title = row.child().map(|child| words(&child)).unwrap_or_default();
            let page = stack.child_by_name(&row.widget_name()).map(|page| words(&page)).unwrap_or_default();
            wanted.is_empty() || title.contains(&wanted) || page.contains(&wanted)
        }
    });
    let first = {
        let list = list.clone();
        move || (0..).map_while(|n| list.row_at_index(n)).find(|row| row.is_child_visible())
    };
    entry.connect_search_changed({
        let (list, first) = (list.clone(), first.clone());
        move |entry| {
            list.invalidate_filter();
            if !entry.text().trim().is_empty() {
                list.select_row(first().as_ref());
            }
        }
    });
    entry.connect_activate(move |_| {
        first().inspect(|row| {
            row.grab_focus();
        });
    });
    // Not into a field that somebody is writing in: GTK asks that one first.
    bar.set_key_capture_widget(Some(window));
    bar
}

/// Everything that is written on a page.
fn words(widget: &gtk4::Widget) -> String {
    let mut found = match widget.downcast_ref::<gtk4::Label>() {
        Some(label) => label.text().to_lowercase() + "\n",
        None => String::new(),
    };
    let mut child = widget.first_child();
    while let Some(one) = child {
        found += &words(&one);
        child = one.next_sibling();
    }
    found
}

/// Every animation moves here as it does above the bar, so that nobody has to try them out.
#[allow(clippy::type_complexity)]
fn build_general_page(
    config: &Rc<RefCell<Config>>,
    syncing: &Rc<RefCell<bool>>,
    callbacks: &Rc<SettingsCallbacks>,
    updates: &UpdateGroup,
) -> (libadwaita::PreferencesPage, Vec<(WorkingAnimation, gtk4::ToggleButton)>, libadwaita::SwitchRow) {
    let page = libadwaita::PreferencesPage::new();
    let launch_row = libadwaita::SwitchRow::builder()
        .title(strings::SHORTCUTS_LAUNCH_AT_LOGIN)
        .subtitle(strings::SHORTCUTS_LAUNCH_AT_LOGIN_SUB)
        .build();
    launch_row.connect_active_notify({
        let (config, syncing, callbacks) = (config.clone(), syncing.clone(), callbacks.clone());
        move |row| {
            if *syncing.borrow() {
                return;
            }
            let mut next = config.borrow().clone();
            next.general.launch_at_login = row.is_active();
            (callbacks.on_config_changed)(next);
        }
    });
    let start = libadwaita::PreferencesGroup::new();
    start.add(&launch_row);
    page.add(&start);
    page.add(&updates.group);
    let group =
        libadwaita::PreferencesGroup::builder().title(strings::ANIMATION).description(strings::ANIMATION_ABOUT).build();
    let choices = gtk4::FlowBox::builder()
        .selection_mode(gtk4::SelectionMode::None)
        .homogeneous(true)
        .min_children_per_line(2)
        .max_children_per_line(WorkingAnimation::ALL.len() as u32)
        .column_spacing(6)
        .row_spacing(6)
        .build();
    let mut buttons: Vec<(WorkingAnimation, gtk4::ToggleButton)> = Vec::new();
    for animation in WorkingAnimation::ALL {
        let name = strings::animation_name(animation);
        let place = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        place.append(&gtk4::Label::new(Some(name)));
        let button = gtk4::ToggleButton::builder().child(&place).build();
        button.add_css_class("flat");
        button.add_css_class("animation-choice");
        button.update_property(&[gtk4::accessible::Property::Label(name)]);
        button.set_group(buttons.first().map(|(_, first)| first));
        // Drawn when somebody looks, and forgotten afterwards.
        let shown: Rc<RefCell<Option<Rc<Motion>>>> = Rc::default();
        place.connect_map({
            let shown = shown.clone();
            move |place| {
                let motion = Motion::new(animation);
                place.prepend(motion.widget());
                motion.show(true);
                shown.replace(Some(motion));
            }
        });
        place.connect_unmap(move |place| {
            if let Some(motion) = shown.take() {
                place.remove(motion.widget());
            }
        });
        let (cfg_ref, sync, cb) = (config.clone(), syncing.clone(), callbacks.clone());
        button.connect_toggled(move |button| {
            if *sync.borrow() || !button.is_active() {
                return;
            }
            let mut next = cfg_ref.borrow().clone();
            next.general.working_animation = animation;
            (cb.on_config_changed)(next);
        });
        choices.append(&button);
        // The button itself takes the keyboard, not the place around it.
        if let Some(around) = button.parent() {
            around.set_focusable(false);
        }
        buttons.push((animation, button));
    }
    group.add(&choices);
    page.add(&group);
    (page, buttons, launch_row)
}

fn build_about() -> libadwaita::PreferencesGroup {
    let group = libadwaita::PreferencesGroup::builder().title(strings::ABOUT).build();
    for (title, address) in strings::ABOUT_PAGES {
        let row = libadwaita::ActionRow::builder()
            .title(title)
            .activatable(true)
            .tooltip_text(address)
            .accessible_role(gtk4::AccessibleRole::Link)
            .build();
        row.add_suffix(&gtk4::Image::from_icon_name("adw-external-link-symbolic"));
        row.connect_activated(move |row| open_page(row, address));
        group.add(&row);
    }
    group
}

fn build_control_page(
    config: &Rc<RefCell<Config>>,
    syncing: &Rc<RefCell<bool>>,
    callbacks: &Rc<SettingsCallbacks>,
) -> (
    libadwaita::PreferencesPage,
    libadwaita::ComboRow,
    libadwaita::ComboRow,
    libadwaita::SwitchRow,
    libadwaita::ComboRow,
    libadwaita::SwitchRow,
    libadwaita::SpinRow,
) {
    let page = libadwaita::PreferencesPage::new();
    let group = libadwaita::PreferencesGroup::builder().title(strings::CONTROL_GROUP).build();

    let action_speeds = [
        strings::action_speed_label(ActionSpeed::Deliberate),
        strings::action_speed_label(ActionSpeed::Balanced),
        strings::action_speed_label(ActionSpeed::Fast),
    ];
    let action_speed_row = libadwaita::ComboRow::builder()
        .title(strings::CONTROL_ACTION_SPEED)
        .subtitle(strings::CONTROL_ACTION_SPEED_SUB)
        .model(&gtk4::StringList::new(&action_speeds))
        .build();
    {
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        action_speed_row.connect_selected_notify(move |row| {
            if *sync.borrow() {
                return;
            }
            let mut next = cfg_ref.borrow().clone();
            next.control.action_speed = match row.selected() {
                0 => ActionSpeed::Deliberate,
                2 => ActionSpeed::Fast,
                _ => ActionSpeed::Balanced,
            };
            (cb.on_config_changed)(next);
        });
    }
    group.add(&action_speed_row);

    let model_speeds =
        [strings::model_speed_label(ModelSpeed::Default), strings::model_speed_label(ModelSpeed::Fastest)];
    let model_speed_row = libadwaita::ComboRow::builder()
        .title(strings::CONTROL_MODEL_SPEED)
        .subtitle(strings::CONTROL_MODEL_SPEED_SUB)
        .model(&gtk4::StringList::new(&model_speeds))
        .build();
    {
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        model_speed_row.connect_selected_notify(move |row| {
            if *sync.borrow() {
                return;
            }
            let mut next = cfg_ref.borrow().clone();
            next.control.model_speed = if row.selected() == 1 { ModelSpeed::Fastest } else { ModelSpeed::Default };
            (cb.on_config_changed)(next);
        });
    }
    group.add(&model_speed_row);

    let keep_focus_row = libadwaita::SwitchRow::builder()
        .title(strings::CONTROL_KEEP_FOCUS)
        .subtitle(strings::CONTROL_KEEP_FOCUS_SUB)
        .build();
    {
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        keep_focus_row.connect_active_notify(move |row| {
            if *sync.borrow() {
                return;
            }
            let mut next = cfg_ref.borrow().clone();
            next.control.keep_focus = row.is_active();
            (cb.on_config_changed)(next);
        });
    }
    group.add(&keep_focus_row);

    let resume_labels: Vec<String> = RESUME_OPTIONS
        .iter()
        .map(|opt| match opt {
            None => strings::RESUME_MANUAL.to_string(),
            Some(secs) => strings::resume_after_seconds(*secs),
        })
        .collect();
    let resume_refs: Vec<&str> = resume_labels.iter().map(String::as_str).collect();
    let resume_after_row = libadwaita::ComboRow::builder()
        .title(strings::CONTROL_RESUME_AFTER)
        .subtitle(strings::CONTROL_RESUME_AFTER_SUB)
        .model(&gtk4::StringList::new(&resume_refs))
        .build();
    {
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        resume_after_row.connect_selected_notify(move |row| {
            if *sync.borrow() {
                return;
            }
            let mut next = cfg_ref.borrow().clone();
            next.control.resume_after_secs = RESUME_OPTIONS.get(row.selected() as usize).copied().flatten();
            (cb.on_config_changed)(next);
        });
    }
    group.add(&resume_after_row);

    let long_tasks_row = libadwaita::SwitchRow::builder()
        .title(strings::CONTROL_LONG_TASKS)
        .subtitle(strings::CONTROL_LONG_TASKS_SUB)
        .build();
    {
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        long_tasks_row.connect_active_notify(move |row| {
            if *sync.borrow() {
                return;
            }
            let mut next = cfg_ref.borrow().clone();
            next.control.long_tasks = row.is_active();
            (cb.on_config_changed)(next);
        });
    }
    group.add(&long_tasks_row);

    let max_turns_adj = gtk4::Adjustment::new(100.0, 5.0, 500.0, 5.0, 20.0, 0.0);
    let max_turns_row = libadwaita::SpinRow::builder()
        .title(strings::CONTROL_MAX_TURNS)
        .subtitle(strings::CONTROL_MAX_TURNS_SUB)
        .adjustment(&max_turns_adj)
        .build();
    {
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        max_turns_row.connect_value_notify(move |row| {
            if *sync.borrow() {
                return;
            }
            let mut next = cfg_ref.borrow().clone();
            next.control.max_turns = row.value().round().max(1.0) as u32;
            (cb.on_config_changed)(next);
        });
    }
    group.add(&max_turns_row);

    page.add(&group);
    (page, action_speed_row, model_speed_row, keep_focus_row, resume_after_row, long_tasks_row, max_turns_row)
}

fn build_voice_page(
    config: &Rc<RefCell<Config>>,
    syncing: &Rc<RefCell<bool>>,
    callbacks: &Rc<SettingsCallbacks>,
) -> (libadwaita::PreferencesPage, libadwaita::SwitchRow, libadwaita::SwitchRow, libadwaita::EntryRow) {
    let page = libadwaita::PreferencesPage::new();
    let group = libadwaita::PreferencesGroup::builder().title(strings::VOICE_GROUP).build();

    let listen_on_open_row = libadwaita::SwitchRow::builder()
        .title(strings::VOICE_LISTEN_ON_OPEN)
        .subtitle(strings::VOICE_LISTEN_ON_OPEN_SUB)
        .build();
    {
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        listen_on_open_row.connect_active_notify(move |row| {
            if *sync.borrow() {
                return;
            }
            let mut next = cfg_ref.borrow().clone();
            next.voice.listen_on_open = row.is_active();
            (cb.on_config_changed)(next);
        });
    }
    group.add(&listen_on_open_row);

    let replies_aloud_row = libadwaita::SwitchRow::builder()
        .title(strings::VOICE_SPEAK_REPLIES)
        .subtitle(strings::VOICE_SPEAK_REPLIES_SUB)
        .build();
    {
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        replies_aloud_row.connect_active_notify(move |row| {
            if *sync.borrow() {
                return;
            }
            let mut next = cfg_ref.borrow().clone();
            next.voice.replies_aloud = row.is_active();
            (cb.on_config_changed)(next);
        });
    }
    group.add(&replies_aloud_row);

    let voice_name_row = libadwaita::EntryRow::builder().title(strings::VOICE_NAME).build();
    {
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        voice_name_row.connect_changed(move |row| {
            if *sync.borrow() {
                return;
            }
            let text = row.text().trim().to_string();
            let mut next = cfg_ref.borrow().clone();
            next.voice.voice = if text.is_empty() { None } else { Some(text) };
            (cb.on_config_changed)(next);
        });
    }
    group.add(&voice_name_row);

    page.add(&group);
    (page, listen_on_open_row, replies_aloud_row, voice_name_row)
}

fn build_privacy_page(
    config: &Rc<RefCell<Config>>,
    callbacks: &Rc<SettingsCallbacks>,
    usage: &UsageGroup,
) -> (libadwaita::PreferencesPage, libadwaita::PreferencesGroup) {
    let page = libadwaita::PreferencesPage::new();
    // Above the applications, which are many: whoever looks for this should not have to search.
    page.add(&usage.group);

    let excluded_group = libadwaita::PreferencesGroup::builder()
        .title(strings::PRIVACY_EXCLUDED_GROUP)
        .description(strings::PRIVACY_EXCLUDED_DESC_PAUSE)
        .build();
    page.add(&excluded_group);

    let add = gtk4::Button::with_label(strings::PRIVACY_ADD_APP);
    add.add_css_class("flat");
    add.set_valign(gtk4::Align::Center);
    add.connect_clicked({
        let (config, callbacks) = (config.clone(), callbacks.clone());
        move |button| {
            let (current, callbacks) = (config.clone(), callbacks.clone());
            apps::choose(button, config.borrow().privacy.excluded_apps.clone(), move |id| {
                let mut next = current.borrow().clone();
                if !next.privacy.excluded_apps.contains(&id) {
                    next.privacy.excluded_apps.push(id);
                    (callbacks.on_config_changed)(next);
                }
            });
        }
    });
    excluded_group.set_header_suffix(Some(&add));
    (page, excluded_group)
}

#[allow(clippy::type_complexity)]
fn build_safety_page(
    config: &Rc<RefCell<Config>>,
    syncing: &Rc<RefCell<bool>>,
    callbacks: &Rc<SettingsCallbacks>,
) -> (
    libadwaita::PreferencesPage,
    libadwaita::ComboRow,
    libadwaita::ComboRow,
    libadwaita::ComboRow,
    libadwaita::ComboRow,
    libadwaita::ComboRow,
    libadwaita::ComboRow,
    libadwaita::ComboRow,
    libadwaita::SwitchRow,
) {
    let page = libadwaita::PreferencesPage::new();

    let group = libadwaita::PreferencesGroup::builder()
        .title(strings::SAFETY_ACTIONS_GROUP)
        .description(strings::SAFETY_ABOUT)
        .build();

    let make_row = |(title, about): (&str, &str), setter: fn(&mut Config, Decision)| -> libadwaita::ComboRow {
        let labels: Vec<&str> = DECISIONS.iter().map(|d| strings::decision_label(*d)).collect();
        let row =
            libadwaita::ComboRow::builder().title(title).subtitle(about).model(&gtk4::StringList::new(&labels)).build();
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        row.connect_selected_notify(move |r| {
            if *sync.borrow() {
                return;
            }
            let decision = DECISIONS.get(r.selected() as usize).copied().unwrap_or(Decision::Confirm);
            let mut next = cfg_ref.borrow().clone();
            setter(&mut next, decision);
            (cb.on_config_changed)(next);
        });
        group.add(&row);
        row
    };

    let communicate = make_row(strings::SAFETY_COMMUNICATE, |c, d| c.safety.communicate = d);
    let agree = make_row(strings::SAFETY_AGREE, |c, d| c.safety.agree = d);
    let delete = make_row(strings::SAFETY_DELETE, |c, d| c.safety.delete = d);
    let purchase = make_row(strings::SAFETY_PURCHASE, |c, d| c.safety.purchase = d);
    let credential = make_row(strings::SAFETY_CREDENTIAL, |c, d| c.safety.credential = d);
    let security = make_row(strings::SAFETY_SECURITY, |c, d| c.safety.security = d);
    let privileged = make_row(strings::SAFETY_PRIVILEGED, |c, d| c.safety.privileged = d);

    let confirm_unknown_row = libadwaita::SwitchRow::builder()
        .title(strings::SAFETY_UNKNOWN_TARGETS)
        .subtitle(strings::SAFETY_UNKNOWN_TARGETS_SUB)
        .build();
    {
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        confirm_unknown_row.connect_active_notify(move |row| {
            if *sync.borrow() {
                return;
            }
            let mut next = cfg_ref.borrow().clone();
            next.safety.confirm_unknown_targets = row.is_active();
            (cb.on_config_changed)(next);
        });
    }
    group.add(&confirm_unknown_row);

    page.add(&group);
    (page, communicate, agree, delete, purchase, credential, security, privileged, confirm_unknown_row)
}

fn add_shortcuts(
    page: &libadwaita::PreferencesPage,
    config: &Rc<RefCell<Config>>,
    callbacks: &Rc<SettingsCallbacks>,
) -> (ShortcutRow, ShortcutRow, ShortcutRow, gtk4::Label, gtk4::Label) {
    let group = libadwaita::PreferencesGroup::builder().title(strings::SHORTCUTS_GROUP).build();

    let wm_group = libadwaita::PreferencesGroup::builder()
        .title(strings::SHORTCUTS_WM_GROUP)
        .description(strings::SHORTCUTS_WM_DESC)
        .build();

    let (sway_box, sway_code_label) = build_snippet_card(strings::SHORTCUTS_SWAY_TITLE);
    let (hypr_box, hyprland_code_label) = build_snippet_card(strings::SHORTCUTS_HYPRLAND_TITLE);
    wm_group.add(&sway_box);
    wm_group.add(&hypr_box);

    let row = |title: &str, shortcut: fn(&mut General) -> &mut String| {
        let (config, callbacks) = (config.clone(), callbacks.clone());
        let known = config.clone();
        let refused = move |keys: &str| {
            let mut others = known.borrow().general.clone();
            // Its own may be pressed again.
            shortcut(&mut others).clear();
            if [&others.shortcut, &others.stop_shortcut, &others.mute_shortcut].iter().any(|other| *other == keys) {
                return Some(strings::SHORTCUTS_TAKEN);
            }
            is_kept_by_gnome(keys).then_some(strings::SHORTCUTS_GNOME)
        };
        let row = ShortcutRow::new(title, refused, move |keys| {
            let mut next = config.borrow().clone();
            *shortcut(&mut next.general) = keys;
            (callbacks.on_config_changed)(next);
        });
        group.add(&row.row);
        row
    };
    let toggle_row = row(strings::SHORTCUTS_TOGGLE, |general| &mut general.shortcut);
    let stop_row = row(strings::SHORTCUTS_STOP, |general| &mut general.stop_shortcut);
    let mute_row = row(strings::SHORTCUTS_MUTE, |general| &mut general.mute_shortcut);
    page.add(&group);
    let bar = libadwaita::PreferencesGroup::builder().title(strings::BAR_KEYS_GROUP).build();
    for (keys, does) in strings::BAR_KEYS {
        let row = libadwaita::ActionRow::builder().title(does).build();
        let keys = gtk4::Label::new(Some(keys));
        keys.add_css_class("dim-label");
        row.add_suffix(&keys);
        bar.add(&row);
    }
    page.add(&bar);
    page.add(&wm_group);

    (toggle_row, stop_row, mute_row, sway_code_label, hyprland_code_label)
}

fn build_snippet_card(title: &str) -> (gtk4::Box, gtk4::Label) {
    let outer = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
    outer.set_margin_bottom(10);

    let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let title_lbl = gtk4::Label::new(Some(title));
    title_lbl.add_css_class("heading");
    title_lbl.set_xalign(0.0);
    title_lbl.set_hexpand(true);
    header.append(&title_lbl);

    let code_lbl = gtk4::Label::new(None);
    code_lbl.add_css_class("freesky-code-box");
    code_lbl.set_xalign(0.0);
    code_lbl.set_selectable(true);
    code_lbl.set_wrap(true);

    let copy_btn = gtk4::Button::with_label(strings::SHORTCUTS_COPY);
    copy_btn.add_css_class("flat");
    {
        let code = code_lbl.clone();
        copy_btn.connect_clicked(move |btn| {
            if let Some(display) = gtk4::gdk::Display::default() {
                display.clipboard().set_text(code.text().as_str());
                btn.set_label(strings::SHORTCUTS_COPIED);
                let btn_weak = btn.downgrade();
                glib::timeout_add_local_once(Duration::from_millis(1400), move || {
                    if let Some(b) = btn_weak.upgrade() {
                        b.set_label(strings::SHORTCUTS_COPY);
                    }
                });
            }
        });
    }
    header.append(&copy_btn);
    outer.append(&header);
    outer.append(&code_lbl);
    (outer, code_lbl)
}

fn build_lab_page(
    config: &Rc<RefCell<Config>>,
    syncing: &Rc<RefCell<bool>>,
    callbacks: &Rc<SettingsCallbacks>,
) -> (libadwaita::PreferencesPage, libadwaita::SwitchRow) {
    let page = libadwaita::PreferencesPage::new();
    let group = libadwaita::PreferencesGroup::builder().description(strings::LAB_ABOUT).build();
    let row = libadwaita::SwitchRow::builder().title(strings::LAB_INSIDE).subtitle(strings::LAB_INSIDE_SUB).build();
    row.connect_active_notify({
        let (config, syncing, callbacks) = (config.clone(), syncing.clone(), callbacks.clone());
        move |row| {
            if *syncing.borrow() {
                return;
            }
            let mut next = config.borrow().clone();
            next.lab.inside_apps = row.is_active();
            (callbacks.on_config_changed)(next);
        }
    });
    group.add(&row);
    let how = gtk4::Label::builder().label(strings::LAB_INSIDE_HOW).wrap(true).selectable(true).xalign(0.0).build();
    how.add_css_class("dim-label");
    how.set_margin_top(12);
    group.add(&how);
    page.add(&group);
    (page, row)
}

fn build_instructions_page(
    config: &Rc<RefCell<Config>>,
    syncing: &Rc<RefCell<bool>>,
    callbacks: &Rc<SettingsCallbacks>,
) -> (libadwaita::PreferencesPage, gtk4::TextView) {
    let page = libadwaita::PreferencesPage::new();
    let group = libadwaita::PreferencesGroup::builder()
        .title(strings::INSTRUCTIONS_GROUP)
        .description(strings::INSTRUCTIONS_DESC)
        .build();

    let text_view = gtk4::TextView::builder()
        .wrap_mode(gtk4::WrapMode::WordChar)
        .top_margin(6)
        .bottom_margin(6)
        .left_margin(6)
        .right_margin(6)
        .build();
    text_view.update_property(&[gtk4::accessible::Property::Label(strings::INSTRUCTIONS_GROUP)]);

    let scroll = gtk4::ScrolledWindow::builder()
        .min_content_height(220)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .child(&text_view)
        .build();
    scroll.add_css_class("freesky-instructions-frame");
    group.add(&scroll);

    // Save immediately on edits (light 250 ms debounce to avoid spamming writes per keystroke).
    let pending_timer: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));
    {
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        let timer = pending_timer.clone();
        text_view.buffer().connect_changed(move |buf| {
            if *sync.borrow() {
                return;
            }
            if let Some(src) = timer.borrow_mut().take() {
                src.remove();
            }
            let text = buf.text(&buf.start_iter(), &buf.end_iter(), false).to_string();
            let cfg_ref = cfg_ref.clone();
            let cb = cb.clone();
            let timer_done = timer.clone();
            let id = glib::timeout_add_local_once(Duration::from_millis(250), move || {
                *timer_done.borrow_mut() = None;
                let mut next = cfg_ref.borrow().clone();
                next.general.custom_instructions = text;
                (cb.on_config_changed)(next);
            });
            *timer.borrow_mut() = Some(id);
        });
    }

    page.add(&group);
    (page, text_view)
}

fn decision_index(decision: Decision) -> u32 {
    DECISIONS.iter().position(|d| *d == decision).unwrap_or(1) as u32
}
