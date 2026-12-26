//! Settings window built with libadwaita PreferencesPage inside a standalone
//! NavigationSplitView window so it is never cramped inside the 420 px bar.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    time::Duration,
};

use freesky_api::{
    Config,
    config::{ActionSpeed, ApiStyle, Decision, ModelRef, ModelSpeed, Provider},
};
use gtk4::{glib, prelude::*};
use libadwaita::prelude::*;

use crate::{
    backend::{
        ModelRole, fetch_models_async, preset_by_id, preset_to_provider, provider_display_name, selectable_presets,
        suggested_models_for,
    },
    shortcuts::{hyprland_snippet, sway_snippet},
    state::{ProviderTestResult, ViewState},
    strings,
};

const SETTINGS_WIDTH: i32 = 760;
const SETTINGS_HEIGHT: i32 = 580;

const RESUME_OPTIONS: &[Option<u32>] = &[None, Some(1), Some(2), Some(3), Some(5), Some(10)];
const API_STYLES: &[ApiStyle] = &[ApiStyle::OpenaiChat, ApiStyle::Openai, ApiStyle::Anthropic, ApiStyle::Gemini];
const DECISIONS: &[Decision] = &[Decision::Deny, Decision::Confirm, Decision::Automatic, Decision::Allow];

pub struct SettingsCallbacks {
    pub on_config_changed: Box<dyn Fn(Config)>,
    pub on_set_key: Box<dyn Fn(String, Option<String>)>,
    pub on_test_provider: Box<dyn Fn(String, String)>,
    pub on_reset_memory: Box<dyn Fn()>,
    pub on_geometry_changed: Box<dyn Fn()>,
}

struct RoleWidgets {
    provider_combo: libadwaita::ComboRow,
    model_entry: libadwaita::EntryRow,
    suggestions_box: gtk4::Box,
    test_btn: gtk4::Button,
    provider_ids: Rc<RefCell<Vec<Option<String>>>>,
}

pub struct SettingsWindow {
    window: libadwaita::Window,
    config: Rc<RefCell<Config>>,
    key_present: Rc<RefCell<BTreeMap<String, bool>>>,
    fetched_models: Rc<RefCell<BTreeMap<String, Vec<String>>>>,
    last_rendered_config: RefCell<Option<Config>>,
    last_rendered_keys: RefCell<Option<BTreeMap<String, bool>>>,
    syncing: Rc<RefCell<bool>>,
    callbacks: Rc<SettingsCallbacks>,

    // Models page
    providers_group: libadwaita::PreferencesGroup,
    provider_rows: RefCell<Vec<gtk4::Widget>>,
    agent_role: RoleWidgets,
    voice_role: RoleWidgets,
    transcription_role: RoleWidgets,
    test_status_label: gtk4::Label,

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
    launch_at_login_row: libadwaita::SwitchRow,
    sway_code_label: gtk4::Label,
    hyprland_code_label: gtk4::Label,

    // Custom instructions page
    instructions_view: gtk4::TextView,
}

impl SettingsWindow {
    pub fn new(app: &libadwaita::Application, callbacks: SettingsCallbacks) -> Rc<Self> {
        let callbacks = Rc::new(callbacks);
        let config = Rc::new(RefCell::new(Config::default()));
        let key_present = Rc::new(RefCell::new(BTreeMap::new()));
        let fetched_models: Rc<RefCell<BTreeMap<String, Vec<String>>>> = Rc::new(RefCell::new(BTreeMap::new()));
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
        let (models_page, providers_group, agent_role, voice_role, transcription_role, test_status_label) =
            build_models_page(&config, &syncing, &callbacks);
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
            launch_at_login_row,
            sway_code_label,
            hyprland_code_label,
        ) = build_shortcuts_page(&config, &syncing, &callbacks);
        let (instructions_page, instructions_view) = build_instructions_page(&config, &syncing, &callbacks);

        stack.add_named(&models_page, Some("models"));
        stack.add_named(&control_page, Some("control"));
        stack.add_named(&voice_page, Some("voice"));
        stack.add_named(&privacy_page, Some("privacy"));
        stack.add_named(&safety_page, Some("safety"));
        stack.add_named(&shortcuts_page, Some("shortcuts"));
        stack.add_named(&instructions_page, Some("instructions"));

        // Left navigation sidebar
        let nav_items: &[(&str, &str, &str)] = &[
            ("models", strings::NAV_MODELS, "network-server-symbolic"),
            ("control", strings::NAV_CONTROL, "preferences-system-symbolic"),
            ("voice", strings::NAV_VOICE, "audio-input-microphone-symbolic"),
            ("privacy", strings::NAV_PRIVACY, "security-medium-symbolic"),
            ("safety", strings::NAV_SAFETY, "security-high-symbolic"),
            ("shortcuts", strings::NAV_SHORTCUTS, "input-keyboard-symbolic"),
            ("instructions", strings::NAV_INSTRUCTIONS, "document-edit-symbolic"),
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
        let content_title = libadwaita::WindowTitle::new(strings::NAV_MODELS, "");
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
        split.set_content(Some(&libadwaita::NavigationPage::new(&content_toolbar, strings::NAV_MODELS)));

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
            key_present,
            fetched_models,
            last_rendered_config: RefCell::new(None),
            last_rendered_keys: RefCell::new(None),
            syncing,
            callbacks,
            providers_group,
            provider_rows: RefCell::new(Vec::new()),
            agent_role,
            voice_role,
            transcription_role,
            test_status_label,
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
            launch_at_login_row,
            sway_code_label,
            hyprland_code_label,
            instructions_view,
        })
    }

    pub fn present(&self) {
        self.memory_status_label.set_visible(false);
        self.window.present();
    }

    /// Reconciles settings widgets with `ViewState` without triggering feedback loops.
    pub fn render(&self, state: &ViewState) {
        self.render_test_result(state.provider_test.as_ref());
        if self.times_forgotten.replace(state.times_forgotten) != state.times_forgotten {
            self.memory_status_label.set_visible(true);
        }

        let config_same = self.last_rendered_config.borrow().as_ref() == Some(&state.config);
        let keys_same = self.last_rendered_keys.borrow().as_ref() == Some(&state.key_present);
        if config_same && keys_same {
            return;
        }
        *self.last_rendered_config.borrow_mut() = Some(state.config.clone());
        *self.last_rendered_keys.borrow_mut() = Some(state.key_present.clone());

        *self.syncing.borrow_mut() = true;
        *self.config.borrow_mut() = state.config.clone();
        *self.key_present.borrow_mut() = state.key_present.clone();

        self.rebuild_provider_rows(&state.config.providers, &state.key_present);
        self.sync_role(&self.agent_role, &state.config.providers, Some(&state.config.agent), ModelRole::Agent, false);
        self.sync_role(&self.voice_role, &state.config.providers, state.config.live.as_ref(), ModelRole::Voice, true);
        self.sync_role(
            &self.transcription_role,
            &state.config.providers,
            state.config.transcriber.as_ref(),
            ModelRole::Transcription,
            true,
        );

        self.render_test_result(state.provider_test.as_ref());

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
        self.launch_at_login_row.set_active(state.config.general.launch_at_login);
        self.sway_code_label
            .set_text(&sway_snippet(&state.config.general.shortcut, &state.config.general.stop_shortcut));
        self.hyprland_code_label
            .set_text(&hyprland_snippet(&state.config.general.shortcut, &state.config.general.stop_shortcut));

        // Custom instructions
        let buf = self.instructions_view.buffer();
        let cur = buf.text(&buf.start_iter(), &buf.end_iter(), false).to_string();
        if cur != state.config.general.custom_instructions {
            buf.set_text(&state.config.general.custom_instructions);
        }

        *self.syncing.borrow_mut() = false;
    }

    fn render_test_result(&self, result: Option<&ProviderTestResult>) {
        self.test_status_label.remove_css_class("error");
        self.test_status_label.remove_css_class("success");
        match result {
            None => {
                self.test_status_label.set_visible(false);
            }
            Some(res) => {
                if let Some(err) = &res.error {
                    self.test_status_label.add_css_class("error");
                    self.test_status_label.set_text(&strings::models_test_err(&res.model, err, res.latency_ms));
                } else {
                    self.test_status_label.add_css_class("success");
                    self.test_status_label.set_text(&strings::models_test_ok(&res.model, res.latency_ms));
                }
                self.test_status_label.set_visible(true);
            }
        }
    }

    fn rebuild_provider_rows(&self, providers: &[Provider], keys: &BTreeMap<String, bool>) {
        for widget in self.provider_rows.borrow_mut().drain(..) {
            self.providers_group.remove(&widget);
        }

        for provider in providers {
            let status = if provider.keyless {
                strings::MODELS_KEY_NONE_NEEDED.to_string()
            } else if let Some(env_var) = &provider.key_env {
                strings::models_key_env(env_var)
            } else if keys.get(&provider.id).copied().unwrap_or(false) {
                strings::MODELS_KEY_PRESENT.to_string()
            } else {
                strings::MODELS_KEY_MISSING.to_string()
            };

            let display_name = provider_display_name(&provider.id);
            let expander = libadwaita::ExpanderRow::builder()
                .title(&display_name)
                .subtitle(format!("{} · {}", provider.base_url, status))
                .build();

            if !provider.keyless {
                let key_row = libadwaita::PasswordEntryRow::builder().title(strings::MODELS_API_KEY).build();

                let save_btn = gtk4::Button::with_label(strings::MODELS_SAVE_KEY);
                save_btn.set_valign(gtk4::Align::Center);
                save_btn.add_css_class("suggested-action");
                {
                    let provider_clone = provider.clone();
                    let row = key_row.clone();
                    let cb = self.callbacks.clone();
                    let fetched = self.fetched_models.clone();
                    let status_lbl = self.test_status_label.clone();
                    let agent_box = self.agent_role.suggestions_box.clone();
                    let agent_entry = self.agent_role.model_entry.clone();
                    let voice_box = self.voice_role.suggestions_box.clone();
                    let voice_entry = self.voice_role.model_entry.clone();
                    let trans_box = self.transcription_role.suggestions_box.clone();
                    let trans_entry = self.transcription_role.model_entry.clone();
                    let cfg_ref = self.config.clone();
                    save_btn.connect_clicked(move |_| {
                        let val = row.text().to_string();
                        if !val.trim().is_empty() {
                            let pid = provider_clone.id.clone();
                            (cb.on_set_key)(pid.clone(), Some(val.clone()));
                            row.set_text("");

                            // Populate live model suggestions once a key is set via freesky_providers::list_models.
                            let fetched = fetched.clone();
                            let status_lbl = status_lbl.clone();
                            let provider_for_ui = provider_clone.clone();
                            let cfg_ref = cfg_ref.clone();
                            let agent_box = agent_box.clone();
                            let agent_entry = agent_entry.clone();
                            let voice_box = voice_box.clone();
                            let voice_entry = voice_entry.clone();
                            let trans_box = trans_box.clone();
                            let trans_entry = trans_entry.clone();
                            fetch_models_async(provider_clone.clone(), Some(val), move |result| {
                                if let Ok(models) = result
                                    && !models.is_empty()
                                {
                                    let count = models.len();
                                    fetched.borrow_mut().insert(pid.clone(), models.clone());
                                    status_lbl.remove_css_class("error");
                                    status_lbl.add_css_class("success");
                                    status_lbl.set_text(&strings::models_listed_count(count));
                                    status_lbl.set_visible(true);
                                    let cfg = cfg_ref.borrow();
                                    if cfg.agent.provider == pid {
                                        populate_suggestions(
                                            &agent_box,
                                            &agent_entry,
                                            Some(&provider_for_ui),
                                            ModelRole::Agent,
                                            Some(&models),
                                        );
                                    }
                                    if cfg.live.as_ref().is_some_and(|m| m.provider == pid) {
                                        populate_suggestions(
                                            &voice_box,
                                            &voice_entry,
                                            Some(&provider_for_ui),
                                            ModelRole::Voice,
                                            Some(&models),
                                        );
                                    }
                                    if cfg.transcriber.as_ref().is_some_and(|m| m.provider == pid) {
                                        populate_suggestions(
                                            &trans_box,
                                            &trans_entry,
                                            Some(&provider_for_ui),
                                            ModelRole::Transcription,
                                            Some(&models),
                                        );
                                    }
                                }
                            });
                        }
                    });
                }
                key_row.add_suffix(&save_btn);

                let clear_btn = gtk4::Button::with_label(strings::MODELS_CLEAR_KEY);
                clear_btn.set_valign(gtk4::Align::Center);
                {
                    let pid = provider.id.clone();
                    let row = key_row.clone();
                    let cb = self.callbacks.clone();
                    clear_btn.connect_clicked(move |_| {
                        row.set_text("");
                        (cb.on_set_key)(pid.clone(), None);
                    });
                }
                key_row.add_suffix(&clear_btn);
                expander.add_row(&key_row);

                if let Some(key_url) = preset_by_id(&provider.id).map(|p| p.key_url).filter(|u| !u.is_empty()) {
                    let link_row =
                        libadwaita::ActionRow::builder().title(strings::MODELS_GET_KEY).subtitle(key_url).build();
                    let open_link = gtk4::LinkButton::with_label(key_url, strings::MODELS_GET_KEY);
                    open_link.set_valign(gtk4::Align::Center);
                    link_row.add_suffix(&open_link);
                    expander.add_row(&link_row);
                }
            }

            let meta_row = libadwaita::ActionRow::builder()
                .title(strings::MODELS_API_STYLE)
                .subtitle(strings::api_style_label(provider.style))
                .build();
            if provider.keyless {
                let refresh_btn = gtk4::Button::with_label(strings::MODELS_REFRESH_LIST);
                refresh_btn.set_valign(gtk4::Align::Center);
                {
                    let provider_clone = provider.clone();
                    let fetched = self.fetched_models.clone();
                    let status_lbl = self.test_status_label.clone();
                    let agent_box = self.agent_role.suggestions_box.clone();
                    let agent_entry = self.agent_role.model_entry.clone();
                    let cfg_ref = self.config.clone();
                    refresh_btn.connect_clicked(move |_| {
                        let pid = provider_clone.id.clone();
                        status_lbl.remove_css_class("error");
                        status_lbl.remove_css_class("success");
                        status_lbl.set_text(strings::MODELS_LISTING);
                        status_lbl.set_visible(true);
                        let fetched = fetched.clone();
                        let status_lbl = status_lbl.clone();
                        let provider_for_ui = provider_clone.clone();
                        let cfg_ref = cfg_ref.clone();
                        let agent_box = agent_box.clone();
                        let agent_entry = agent_entry.clone();
                        fetch_models_async(provider_clone.clone(), None, move |result| match result {
                            Ok(models) => {
                                let count = models.len();
                                fetched.borrow_mut().insert(pid.clone(), models.clone());
                                status_lbl.add_css_class("success");
                                status_lbl.set_text(&strings::models_listed_count(count));
                                if cfg_ref.borrow().agent.provider == pid {
                                    populate_suggestions(
                                        &agent_box,
                                        &agent_entry,
                                        Some(&provider_for_ui),
                                        ModelRole::Agent,
                                        Some(&models),
                                    );
                                }
                            }
                            Err(err) => {
                                status_lbl.add_css_class("error");
                                status_lbl.set_text(&err);
                            }
                        });
                    });
                }
                meta_row.add_suffix(&refresh_btn);
            }
            let remove_btn = gtk4::Button::with_label(strings::MODELS_REMOVE_PROVIDER);
            remove_btn.add_css_class("destructive-action");
            remove_btn.set_valign(gtk4::Align::Center);
            {
                let pid = provider.id.clone();
                let cfg_ref = self.config.clone();
                let cb = self.callbacks.clone();
                remove_btn.connect_clicked(move |_| {
                    let mut next = cfg_ref.borrow().clone();
                    next.providers.retain(|p| p.id != pid);
                    (cb.on_config_changed)(next);
                });
            }
            meta_row.add_suffix(&remove_btn);
            expander.add_row(&meta_row);

            self.providers_group.add(&expander);
            self.provider_rows.borrow_mut().push(expander.upcast());
        }
    }

    fn sync_role(
        &self,
        widgets: &RoleWidgets,
        providers: &[Provider],
        selected: Option<&ModelRef>,
        role: ModelRole,
        optional: bool,
    ) {
        let mut labels: Vec<String> = Vec::new();
        let mut ids: Vec<Option<String>> = Vec::new();
        if optional {
            labels.push(strings::MODELS_NONE.to_string());
            ids.push(None);
        }
        for p in providers {
            labels.push(provider_display_name(&p.id));
            ids.push(Some(p.id.clone()));
        }
        if labels.is_empty() {
            labels.push(strings::MODELS_NONE.to_string());
            ids.push(None);
        }

        let str_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        widgets.provider_combo.set_model(Some(&gtk4::StringList::new(&str_refs)));
        *widgets.provider_ids.borrow_mut() = ids.clone();

        let target_provider = selected.map(|m| m.provider.as_str()).filter(|s| !s.is_empty());
        let sel_idx = ids.iter().position(|id| id.as_deref() == target_provider).unwrap_or(0) as u32;
        widgets.provider_combo.set_selected(sel_idx);

        let model_name = selected.map(|m| m.model.as_str()).unwrap_or("");
        if widgets.model_entry.text().as_str() != model_name {
            widgets.model_entry.set_text(model_name);
        }

        let active_provider = target_provider.and_then(|pid| providers.iter().find(|p| p.id == pid));
        widgets.test_btn.set_sensitive(active_provider.is_some() && !model_name.trim().is_empty());

        let fetched = self.fetched_models.borrow();
        let fetched_slice = active_provider.and_then(|p| fetched.get(&p.id)).map(Vec::as_slice);
        populate_suggestions(&widgets.suggestions_box, &widgets.model_entry, active_provider, role, fetched_slice);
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

fn build_models_page(
    config: &Rc<RefCell<Config>>,
    syncing: &Rc<RefCell<bool>>,
    callbacks: &Rc<SettingsCallbacks>,
) -> (libadwaita::PreferencesPage, libadwaita::PreferencesGroup, RoleWidgets, RoleWidgets, RoleWidgets, gtk4::Label) {
    let page = libadwaita::PreferencesPage::new();

    // Providers group
    let providers_group = libadwaita::PreferencesGroup::builder()
        .title(strings::MODELS_PROVIDERS_GROUP)
        .description(strings::MODELS_PROVIDERS_DESC)
        .build();
    page.add(&providers_group);

    // Add provider group (from preset or custom URL)
    let add_group = libadwaita::PreferencesGroup::builder().title(strings::MODELS_ADD_PROVIDER).build();

    let presets = selectable_presets();
    let preset_labels: Vec<&str> = presets.iter().map(|p| p.name).collect();
    let preset_combo =
        libadwaita::ComboRow::builder().title("Preset").model(&gtk4::StringList::new(&preset_labels)).build();
    let add_preset_btn = gtk4::Button::with_label(strings::MODELS_ADD_CONFIRM);
    add_preset_btn.add_css_class("suggested-action");
    add_preset_btn.set_valign(gtk4::Align::Center);
    {
        let combo = preset_combo.clone();
        let cfg_ref = config.clone();
        let cb = callbacks.clone();
        add_preset_btn.connect_clicked(move |_| {
            let all = selectable_presets();
            let idx = combo.selected() as usize;
            let Some(preset) = all.get(idx) else {
                return;
            };
            let mut next = cfg_ref.borrow().clone();
            if !next.providers.iter().any(|p| p.id == preset.id) {
                next.providers.push(preset_to_provider(preset));
                if next.agent.provider.is_empty() {
                    next.agent.provider = preset.id.to_string();
                    next.agent.model = preset.suggested_models.first().copied().unwrap_or("").to_string();
                }
                (cb.on_config_changed)(next);
            }
        });
    }
    preset_combo.add_suffix(&add_preset_btn);
    add_group.add(&preset_combo);

    // Custom URL expander
    let custom_exp = libadwaita::ExpanderRow::builder().title(strings::MODELS_ADD_CUSTOM).build();
    let custom_id = libadwaita::EntryRow::builder().title(strings::MODELS_PROVIDER_ID).build();
    let style_labels: Vec<&str> = API_STYLES.iter().map(|s| strings::api_style_label(*s)).collect();
    let custom_style = libadwaita::ComboRow::builder()
        .title(strings::MODELS_API_STYLE)
        .model(&gtk4::StringList::new(&style_labels))
        .build();
    let custom_url = libadwaita::EntryRow::builder().title(strings::MODELS_BASE_URL).build();
    let custom_keyless = libadwaita::SwitchRow::builder().title(strings::MODELS_KEYLESS).build();

    let custom_action_row = libadwaita::ActionRow::new();
    let add_custom_btn = gtk4::Button::with_label(strings::MODELS_ADD_CONFIRM);
    add_custom_btn.add_css_class("suggested-action");
    add_custom_btn.set_valign(gtk4::Align::Center);
    {
        let id_row = custom_id.clone();
        let style_row = custom_style.clone();
        let url_row = custom_url.clone();
        let keyless_row = custom_keyless.clone();
        let cfg_ref = config.clone();
        let cb = callbacks.clone();
        add_custom_btn.connect_clicked(move |_| {
            let id = id_row.text().trim().to_string();
            let base_url = url_row.text().trim().trim_end_matches('/').to_string();
            if id.is_empty() || base_url.is_empty() {
                return;
            }
            let style = API_STYLES.get(style_row.selected() as usize).copied().unwrap_or(ApiStyle::OpenaiChat);
            let mut next = cfg_ref.borrow().clone();
            next.providers.retain(|p| p.id != id);
            next.providers.push(Provider {
                id,
                style,
                base_url,
                key_env: None,
                keyless: keyless_row.is_active(),
                account: None,
            });
            id_row.set_text("");
            url_row.set_text("");
            (cb.on_config_changed)(next);
        });
    }
    custom_action_row.add_suffix(&add_custom_btn);
    custom_exp.add_row(&custom_id);
    custom_exp.add_row(&custom_style);
    custom_exp.add_row(&custom_url);
    custom_exp.add_row(&custom_keyless);
    custom_exp.add_row(&custom_action_row);
    add_group.add(&custom_exp);
    page.add(&add_group);

    // Roles group
    let roles_group = libadwaita::PreferencesGroup::builder()
        .title(strings::MODELS_ROLES_GROUP)
        .description(strings::MODELS_ROLES_DESC)
        .build();

    let test_status_label = gtk4::Label::new(None);
    test_status_label.set_xalign(0.0);
    test_status_label.set_wrap(true);
    test_status_label.set_margin_top(6);
    test_status_label.set_visible(false);

    let agent_role = build_role_section(
        &roles_group,
        strings::MODELS_ROLE_AGENT,
        strings::MODELS_ROLE_AGENT_SUB,
        ModelRole::Agent,
        config,
        syncing,
        callbacks,
        &test_status_label,
    );
    let voice_role = build_role_section(
        &roles_group,
        strings::MODELS_ROLE_VOICE,
        strings::MODELS_ROLE_VOICE_SUB,
        ModelRole::Voice,
        config,
        syncing,
        callbacks,
        &test_status_label,
    );
    let transcription_role = build_role_section(
        &roles_group,
        strings::MODELS_ROLE_TRANSCRIPTION,
        strings::MODELS_ROLE_TRANSCRIPTION_SUB,
        ModelRole::Transcription,
        config,
        syncing,
        callbacks,
        &test_status_label,
    );

    roles_group.add(&test_status_label);
    page.add(&roles_group);

    (page, providers_group, agent_role, voice_role, transcription_role, test_status_label)
}

#[allow(clippy::too_many_arguments)]
fn build_role_section(
    group: &libadwaita::PreferencesGroup,
    title: &str,
    subtitle: &str,
    role: ModelRole,
    config: &Rc<RefCell<Config>>,
    syncing: &Rc<RefCell<bool>>,
    callbacks: &Rc<SettingsCallbacks>,
    test_status: &gtk4::Label,
) -> RoleWidgets {
    let provider_ids: Rc<RefCell<Vec<Option<String>>>> = Rc::new(RefCell::new(Vec::new()));

    let expander =
        libadwaita::ExpanderRow::builder().title(title).subtitle(subtitle).expanded(role == ModelRole::Agent).build();

    let provider_combo = libadwaita::ComboRow::builder().title(strings::MODELS_PROVIDER_LABEL).build();
    let model_entry = libadwaita::EntryRow::builder().title(strings::MODELS_MODEL_NAME).build();

    let test_btn = gtk4::Button::with_label(strings::MODELS_TEST);
    test_btn.set_valign(gtk4::Align::Center);
    {
        let p_ids = provider_ids.clone();
        let combo = provider_combo.clone();
        let entry = model_entry.clone();
        let cb = callbacks.clone();
        let status_lbl = test_status.clone();
        test_btn.connect_clicked(move |_| {
            let idx = combo.selected() as usize;
            let pid = p_ids.borrow().get(idx).cloned().flatten();
            let model = entry.text().trim().to_string();
            if let Some(provider) = pid
                && !model.is_empty()
            {
                status_lbl.remove_css_class("error");
                status_lbl.remove_css_class("success");
                status_lbl.set_text(strings::MODELS_TESTING);
                status_lbl.set_visible(true);
                (cb.on_test_provider)(provider, model);
            }
        });
    }
    model_entry.add_suffix(&test_btn);

    let suggestions_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    suggestions_box.set_valign(gtk4::Align::Center);
    suggestions_box.set_margin_top(6);
    suggestions_box.set_margin_bottom(6);

    let suggestions_scroll = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Automatic)
        .vscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_width(true)
        .propagate_natural_height(true)
        .max_content_width(420)
        .valign(gtk4::Align::Center)
        .child(&suggestions_box)
        .build();

    let suggestions_row = libadwaita::ActionRow::builder().title(strings::MODELS_SUGGESTIONS).build();
    suggestions_row.add_suffix(&suggestions_scroll);

    // Immediate saving when provider or model changes
    {
        let p_ids = provider_ids.clone();
        let entry = model_entry.clone();
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        provider_combo.connect_selected_notify(move |combo| {
            if *sync.borrow() {
                return;
            }
            let idx = combo.selected() as usize;
            let pid = p_ids.borrow().get(idx).cloned().flatten();
            let model = entry.text().trim().to_string();
            let mut next = cfg_ref.borrow().clone();
            apply_role_change(&mut next, role, pid, model);
            (cb.on_config_changed)(next);
        });
    }
    {
        let p_ids = provider_ids.clone();
        let combo = provider_combo.clone();
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        model_entry.connect_changed(move |entry| {
            if *sync.borrow() {
                return;
            }
            let idx = combo.selected() as usize;
            let pid = p_ids.borrow().get(idx).cloned().flatten();
            let model = entry.text().trim().to_string();
            let mut next = cfg_ref.borrow().clone();
            apply_role_change(&mut next, role, pid, model);
            (cb.on_config_changed)(next);
        });
    }

    expander.add_row(&provider_combo);
    expander.add_row(&model_entry);
    expander.add_row(&suggestions_row);
    group.add(&expander);

    RoleWidgets { provider_combo, model_entry, suggestions_box, test_btn, provider_ids }
}

fn apply_role_change(config: &mut Config, role: ModelRole, provider: Option<String>, model: String) {
    match role {
        ModelRole::Agent => {
            config.agent.provider = provider.unwrap_or_default();
            config.agent.model = model;
        }
        ModelRole::Voice => {
            config.live = provider.map(|p| ModelRef { provider: p, model, coordinates: None });
        }
        ModelRole::Transcription => {
            config.transcriber = provider.map(|p| ModelRef { provider: p, model, coordinates: None });
        }
    }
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
    libadwaita::SwitchRow,
    gtk4::Label,
    gtk4::Label,
) {
    let page = libadwaita::PreferencesPage::new();
    let group = libadwaita::PreferencesGroup::builder().title(strings::SHORTCUTS_GROUP).build();

    let toggle_row = libadwaita::EntryRow::builder().title(strings::SHORTCUTS_TOGGLE).build();
    let stop_row = libadwaita::EntryRow::builder().title(strings::SHORTCUTS_STOP).build();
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

    {
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        let sway_lbl = sway_code_label.clone();
        let hypr_lbl = hyprland_code_label.clone();
        toggle_row.connect_changed(move |row| {
            if *sync.borrow() {
                return;
            }
            let mut next = cfg_ref.borrow().clone();
            next.general.shortcut = row.text().trim().to_string();
            sway_lbl.set_text(&sway_snippet(&next.general.shortcut, &next.general.stop_shortcut));
            hypr_lbl.set_text(&hyprland_snippet(&next.general.shortcut, &next.general.stop_shortcut));
            (cb.on_config_changed)(next);
        });
    }
    {
        let cfg_ref = config.clone();
        let sync = syncing.clone();
        let cb = callbacks.clone();
        let sway_lbl = sway_code_label.clone();
        let hypr_lbl = hyprland_code_label.clone();
        stop_row.connect_changed(move |row| {
            if *sync.borrow() {
                return;
            }
            let mut next = cfg_ref.borrow().clone();
            next.general.stop_shortcut = row.text().trim().to_string();
            sway_lbl.set_text(&sway_snippet(&next.general.shortcut, &next.general.stop_shortcut));
            hypr_lbl.set_text(&hyprland_snippet(&next.general.shortcut, &next.general.stop_shortcut));
            (cb.on_config_changed)(next);
        });
    }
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
    group.add(&launch_row);
    page.add(&group);
    page.add(&wm_group);

    (page, toggle_row, stop_row, launch_row, sway_code_label, hyprland_code_label)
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

fn populate_suggestions(
    suggestions_box: &gtk4::Box,
    model_entry: &libadwaita::EntryRow,
    provider: Option<&Provider>,
    role: ModelRole,
    fetched: Option<&[String]>,
) {
    while let Some(child) = suggestions_box.first_child() {
        suggestions_box.remove(&child);
    }
    for suggestion in suggested_models_for(provider, role, fetched) {
        let chip = gtk4::Button::with_label(&suggestion);
        chip.add_css_class("freesky-chip");
        chip.set_valign(gtk4::Align::Center);
        let entry = model_entry.clone();
        chip.connect_clicked(move |_| entry.set_text(&suggestion));
        suggestions_box.append(&chip);
    }
}

fn decision_index(decision: Decision) -> u32 {
    DECISIONS.iter().position(|d| *d == decision).unwrap_or(1) as u32
}
