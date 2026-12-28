//! Settings window built with libadwaita PreferencesPage inside a standalone
//! NavigationSplitView window so it is never cramped inside the 420 px bar.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use freesky_api::{
    Command, Config,
    config::{ActionSpeed, Decision, General, ModelSpeed, WorkingAnimation},
};
use gtk4::{glib, prelude::*};
use libadwaita::prelude::*;

use crate::{
    shortcuts::{hyprland_snippet, sway_snippet},
    state::ViewState,
    strings,
    ui::{ai::AiGroups, motion::Motion},
};

const SETTINGS_WIDTH: i32 = 760;
const SETTINGS_HEIGHT: i32 = 580;

const RESUME_OPTIONS: &[Option<u32>] = &[None, Some(1), Some(2), Some(3), Some(5), Some(10)];
const DECISIONS: &[Decision] = &[Decision::Deny, Decision::Confirm, Decision::Automatic, Decision::Allow];

pub struct SettingsCallbacks {
    pub on_config_changed: Box<dyn Fn(Config)>,
    /// From the page about AI.
    pub on_command: Rc<dyn Fn(Command)>,
    pub on_reset_memory: Box<dyn Fn()>,
    pub on_geometry_changed: Box<dyn Fn()>,
}

pub struct SettingsWindow {
    window: libadwaita::Window,
    config: Rc<RefCell<Config>>,
    last_rendered_config: RefCell<Option<Config>>,
    times_configured: Cell<u32>,
    syncing: Rc<RefCell<bool>>,
    callbacks: Rc<SettingsCallbacks>,

    ai: Rc<AiGroups>,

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
    excluded_rows: RefCell<Vec<gtk4::Widget>>,
    remember_row: libadwaita::SwitchRow,
    memory_status_label: gtk4::Label,
    times_forgotten: Cell<u32>,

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
    shortcut_toggle_row: libadwaita::EntryRow,
    shortcut_stop_row: libadwaita::EntryRow,
    shortcut_mute_row: libadwaita::EntryRow,
    launch_at_login_row: libadwaita::SwitchRow,
    sway_code_label: gtk4::Label,
    hyprland_code_label: gtk4::Label,

    // Custom instructions page
    instructions_view: gtk4::TextView,
    own_desktop_row: libadwaita::SwitchRow,
    /// What to do about it if there cannot be one.
    own_desktop_missing: gtk4::Label,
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
        let (appearance_page, animations) = build_appearance_page(&config, &syncing, &callbacks);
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
        let (privacy_page, excluded_group, remember_row, memory_status_label) =
            build_privacy_page(&config, &syncing, &callbacks);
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
        let (
            shortcuts_page,
            shortcut_toggle_row,
            shortcut_stop_row,
            shortcut_mute_row,
            launch_at_login_row,
            sway_code_label,
            hyprland_code_label,
        ) = build_shortcuts_page(&config, &syncing, &callbacks);
        let (instructions_page, instructions_view) = build_instructions_page(&config, &syncing, &callbacks);
        let (lab_page, own_desktop_row, own_desktop_missing) = build_lab_page(&config, &syncing, &callbacks);

        stack.add_named(&ai_page, Some("ai"));
        stack.add_named(&appearance_page, Some("appearance"));
        stack.add_named(&control_page, Some("control"));
        stack.add_named(&voice_page, Some("voice"));
        stack.add_named(&privacy_page, Some("privacy"));
        stack.add_named(&safety_page, Some("safety"));
        stack.add_named(&shortcuts_page, Some("shortcuts"));
        stack.add_named(&instructions_page, Some("instructions"));
        stack.add_named(&lab_page, Some("lab"));

        // Left navigation sidebar
        let nav_items: &[(&str, &str, &str)] = &[
            ("ai", strings::NAV_AI, "network-server-symbolic"),
            ("appearance", strings::NAV_APPEARANCE, "applications-graphics-symbolic"),
            ("control", strings::NAV_CONTROL, "preferences-system-symbolic"),
            ("voice", strings::NAV_VOICE, "audio-input-microphone-symbolic"),
            ("privacy", strings::NAV_PRIVACY, "security-medium-symbolic"),
            ("safety", strings::NAV_SAFETY, "security-high-symbolic"),
            ("shortcuts", strings::NAV_SHORTCUTS, "input-keyboard-symbolic"),
            ("instructions", strings::NAV_INSTRUCTIONS, "document-edit-symbolic"),
            ("lab", strings::NAV_LAB, "applications-science-symbolic"),
        ];

        let sidebar_list = gtk4::ListBox::new();
        sidebar_list.add_css_class("navigation-sidebar");
        sidebar_list.set_selection_mode(gtk4::SelectionMode::Single);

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
        sidebar_toolbar.set_content(Some(&sidebar_scroll));

        let content_toolbar = libadwaita::ToolbarView::new();
        content_toolbar.add_top_bar(&content_header);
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
            config,
            last_rendered_config: RefCell::new(None),
            times_configured: Cell::new(0),
            syncing,
            callbacks,
            ai,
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
            remember_row,
            memory_status_label,
            times_forgotten: Cell::new(0),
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
            own_desktop_row,
            own_desktop_missing,
        })
    }

    pub fn present(&self) {
        self.memory_status_label.set_visible(false);
        self.window.present();
    }

    pub fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    /// Reconciles settings widgets with `ViewState` without triggering feedback loops.
    pub fn render(&self, state: &ViewState) {
        self.ai.render(state);
        if self.times_forgotten.replace(state.times_forgotten) != state.times_forgotten {
            self.memory_status_label.set_visible(true);
        }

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
        self.max_turns_row.set_sensitive(!state.config.control.long_tasks);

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
        self.remember_row.set_active(state.config.privacy.remember);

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
        if self.shortcut_toggle_row.text().as_str() != state.config.general.shortcut {
            self.shortcut_toggle_row.set_text(&state.config.general.shortcut);
        }
        if self.shortcut_stop_row.text().as_str() != state.config.general.stop_shortcut {
            self.shortcut_stop_row.set_text(&state.config.general.stop_shortcut);
        }
        if self.shortcut_mute_row.text().as_str() != state.config.general.mute_shortcut {
            self.shortcut_mute_row.set_text(&state.config.general.mute_shortcut);
        }
        self.launch_at_login_row.set_active(state.config.general.launch_at_login);
        self.sway_code_label.set_text(&sway_snippet(&state.config.general));
        self.hyprland_code_label.set_text(&hyprland_snippet(&state.config.general));

        // Lab. What is on can always be switched off.
        let (possible, on) = (state.capabilities.own_desktop, state.config.lab.own_desktop);
        self.own_desktop_row.set_active(on);
        self.own_desktop_row.set_sensitive(possible || on);
        self.own_desktop_missing.set_visible(!possible);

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
        for app_id in apps {
            let row = libadwaita::ActionRow::builder().title(app_id).build();
            let remove = gtk4::Button::from_icon_name("user-trash-symbolic");
            remove.add_css_class("flat");
            remove.set_valign(gtk4::Align::Center);
            remove.set_tooltip_text(Some(strings::PRIVACY_REMOVE_APP));
            remove.update_property(&[gtk4::accessible::Property::Label(strings::PRIVACY_REMOVE_APP)]);
            {
                let target = app_id.clone();
                let cfg_ref = self.config.clone();
                let cb = self.callbacks.clone();
                remove.connect_clicked(move |_| {
                    let mut next = cfg_ref.borrow().clone();
                    next.privacy.excluded_apps.retain(|a| a != &target);
                    (cb.on_config_changed)(next);
                });
            }
            row.add_suffix(&remove);
            self.excluded_group.add(&row);
            self.excluded_rows.borrow_mut().push(row.upcast());
        }
    }
}

/// Every animation moves here as it does above the bar, so that nobody has to try them out.
fn build_appearance_page(
    config: &Rc<RefCell<Config>>,
    syncing: &Rc<RefCell<bool>>,
    callbacks: &Rc<SettingsCallbacks>,
) -> (libadwaita::PreferencesPage, Vec<(WorkingAnimation, gtk4::ToggleButton)>) {
    let page = libadwaita::PreferencesPage::new();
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
    (page, buttons)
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
    syncing: &Rc<RefCell<bool>>,
    callbacks: &Rc<SettingsCallbacks>,
) -> (libadwaita::PreferencesPage, libadwaita::PreferencesGroup, libadwaita::SwitchRow, gtk4::Label) {
    let page = libadwaita::PreferencesPage::new();

    let excluded_group = libadwaita::PreferencesGroup::builder()
        .title(strings::PRIVACY_EXCLUDED_GROUP)
        .description(strings::PRIVACY_EXCLUDED_DESC_PAUSE)
        .build();
    page.add(&excluded_group);

    let add_app_group = libadwaita::PreferencesGroup::new();
    let add_entry = libadwaita::EntryRow::builder().title(strings::PRIVACY_ADD_APP).build();
    let add_btn = gtk4::Button::with_label(strings::PRIVACY_ADD_BTN);
    add_btn.add_css_class("suggested-action");
    add_btn.set_valign(gtk4::Align::Center);
    {
        let entry = add_entry.clone();
        let cfg_ref = config.clone();
        let cb = callbacks.clone();
        add_btn.connect_clicked(move |_| {
            let app_id = entry.text().trim().to_string();
            if app_id.is_empty() {
                return;
            }
            let mut next = cfg_ref.borrow().clone();
            if !next.privacy.excluded_apps.contains(&app_id) {
                next.privacy.excluded_apps.push(app_id);
                (cb.on_config_changed)(next);
            }
            entry.set_text("");
        });
    }
    add_entry.add_suffix(&add_btn);
    add_app_group.add(&add_entry);
    page.add(&add_app_group);

    let memory_group = libadwaita::PreferencesGroup::builder().title(strings::PRIVACY_MEMORY_GROUP).build();
    let remember_row = libadwaita::SwitchRow::builder()
        .title(strings::PRIVACY_REMEMBER)
        .subtitle(strings::PRIVACY_REMEMBER_SUB)
        .build();
    {
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        remember_row.connect_active_notify(move |row| {
            if *sync.borrow() {
                return;
            }
            let mut next = cfg_ref.borrow().clone();
            next.privacy.remember = row.is_active();
            (cb.on_config_changed)(next);
        });
    }
    memory_group.add(&remember_row);

    let reset_row = libadwaita::ActionRow::builder()
        .title(strings::PRIVACY_RESET_MEMORY)
        .subtitle(strings::PRIVACY_RESET_MEMORY_SUB)
        .build();
    let memory_status_label = gtk4::Label::new(Some(strings::PRIVACY_MEMORY_CLEARED));
    memory_status_label.add_css_class("dim-label");
    memory_status_label.add_css_class("caption");
    memory_status_label.set_xalign(0.0);
    memory_status_label.set_margin_top(6);
    memory_status_label.set_visible(false);

    let reset_btn = gtk4::Button::with_label(strings::PRIVACY_RESET_MEMORY);
    reset_btn.add_css_class("destructive-action");
    reset_btn.set_valign(gtk4::Align::Center);
    {
        let cb = callbacks.clone();
        let status = memory_status_label.clone();
        reset_btn.connect_clicked(move |_| {
            status.set_visible(false);
            (cb.on_reset_memory)();
        });
    }
    reset_row.add_suffix(&reset_btn);
    memory_group.add(&reset_row);
    memory_group.add(&memory_status_label);

    page.add(&memory_group);
    (page, excluded_group, remember_row, memory_status_label)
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

    // One line about each decision
    let legend_group = libadwaita::PreferencesGroup::builder().title(strings::SAFETY_LEGEND_GROUP).build();
    let legend_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    legend_box.add_css_class("freesky-legend-box");
    for line in [
        strings::SAFETY_LEGEND_DENY,
        strings::SAFETY_LEGEND_ASK,
        strings::SAFETY_LEGEND_AUTOMATIC,
        strings::SAFETY_LEGEND_ALLOW,
    ] {
        let lbl = gtk4::Label::new(Some(line));
        lbl.set_xalign(0.0);
        lbl.set_wrap(true);
        lbl.add_css_class("caption");
        legend_box.append(&lbl);
    }
    legend_group.add(&legend_box);
    page.add(&legend_group);

    let group = libadwaita::PreferencesGroup::builder().title(strings::SAFETY_ACTIONS_GROUP).build();

    let make_row = |title: &str, setter: fn(&mut Config, Decision)| -> libadwaita::ComboRow {
        let labels: Vec<&str> = DECISIONS.iter().map(|d| strings::decision_label(*d)).collect();
        let row = libadwaita::ComboRow::builder().title(title).model(&gtk4::StringList::new(&labels)).build();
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

fn build_shortcuts_page(
    config: &Rc<RefCell<Config>>,
    syncing: &Rc<RefCell<bool>>,
    callbacks: &Rc<SettingsCallbacks>,
) -> (
    libadwaita::PreferencesPage,
    libadwaita::EntryRow,
    libadwaita::EntryRow,
    libadwaita::EntryRow,
    libadwaita::SwitchRow,
    gtk4::Label,
    gtk4::Label,
) {
    let page = libadwaita::PreferencesPage::new();
    let group = libadwaita::PreferencesGroup::builder().title(strings::SHORTCUTS_GROUP).build();

    let toggle_row = libadwaita::EntryRow::builder().title(strings::SHORTCUTS_TOGGLE).build();
    let stop_row = libadwaita::EntryRow::builder().title(strings::SHORTCUTS_STOP).build();
    let mute_row = libadwaita::EntryRow::builder().title(strings::SHORTCUTS_MUTE).build();
    let launch_row = libadwaita::SwitchRow::builder()
        .title(strings::SHORTCUTS_LAUNCH_AT_LOGIN)
        .subtitle(strings::SHORTCUTS_LAUNCH_AT_LOGIN_SUB)
        .build();

    let wm_group = libadwaita::PreferencesGroup::builder()
        .title(strings::SHORTCUTS_WM_GROUP)
        .description(strings::SHORTCUTS_WM_DESC)
        .build();

    let (sway_box, sway_code_label) = build_snippet_card(strings::SHORTCUTS_SWAY_TITLE);
    let (hypr_box, hyprland_code_label) = build_snippet_card(strings::SHORTCUTS_HYPRLAND_TITLE);
    wm_group.add(&sway_box);
    wm_group.add(&hypr_box);

    let follow = |row: &libadwaita::EntryRow, shortcut: fn(&mut General) -> &mut String| {
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        let sway_lbl = sway_code_label.clone();
        let hypr_lbl = hyprland_code_label.clone();
        row.connect_changed(move |row| {
            if *sync.borrow() {
                return;
            }
            let mut next = cfg_ref.borrow().clone();
            *shortcut(&mut next.general) = row.text().trim().to_string();
            sway_lbl.set_text(&sway_snippet(&next.general));
            hypr_lbl.set_text(&hyprland_snippet(&next.general));
            (cb.on_config_changed)(next);
        });
    };
    follow(&toggle_row, |general| &mut general.shortcut);
    follow(&stop_row, |general| &mut general.stop_shortcut);
    follow(&mute_row, |general| &mut general.mute_shortcut);
    {
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        launch_row.connect_active_notify(move |row| {
            if *sync.borrow() {
                return;
            }
            let mut next = cfg_ref.borrow().clone();
            next.general.launch_at_login = row.is_active();
            (cb.on_config_changed)(next);
        });
    }

    group.add(&toggle_row);
    group.add(&stop_row);
    group.add(&mute_row);
    group.add(&launch_row);
    page.add(&group);
    page.add(&wm_group);

    (page, toggle_row, stop_row, mute_row, launch_row, sway_code_label, hyprland_code_label)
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
) -> (libadwaita::PreferencesPage, libadwaita::SwitchRow, gtk4::Label) {
    let page = libadwaita::PreferencesPage::new();
    let group = libadwaita::PreferencesGroup::builder().description(strings::LAB_ABOUT).build();
    let row =
        libadwaita::SwitchRow::builder().title(strings::LAB_OWN_DESKTOP).subtitle(strings::LAB_OWN_DESKTOP_SUB).build();
    row.connect_active_notify({
        let (config, syncing, callbacks) = (config.clone(), syncing.clone(), callbacks.clone());
        move |row| {
            if *syncing.borrow() {
                return;
            }
            let mut next = config.borrow().clone();
            next.lab.own_desktop = row.is_active();
            (callbacks.on_config_changed)(next);
        }
    });
    group.add(&row);
    // Not in the row, where it would be as pale as the switch that cannot be used.
    let missing = gtk4::Label::builder().label(strings::LAB_OWN_DESKTOP_MISSING).wrap(true).xalign(0.0).build();
    missing.set_margin_top(12);
    group.add(&missing);
    page.add(&group);
    (page, row, missing)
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
