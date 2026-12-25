//! Three-step first-run setup:
//! 1. Choose a model and key
//! 2. Allow screen and input control (the system asks)
//! 3. Try a first task

use std::{cell::RefCell, rc::Rc};

use freesky_api::{
    Config, Rect,
    config::ModelRef,
    platform::{Permission, PermissionStatus},
};
use gtk4::prelude::*;
use libadwaita::prelude::*;

use crate::{
    backend::{preset_to_provider, selectable_presets},
    state::ViewState,
    strings,
    ui::{monitor_rect_for_window, window_size},
};

const ONBOARDING_WIDTH: i32 = 520;
const ONBOARDING_HEIGHT: i32 = 470;

pub type SaveModelCallback = Box<dyn Fn(Config, Option<(String, String)>)>;

pub struct OnboardingCallbacks {
    pub on_save_model: SaveModelCallback,
    pub on_test_provider: Box<dyn Fn(String, String)>,
    pub on_request_permission: Box<dyn Fn(Permission)>,
    pub on_finish: Box<dyn Fn(Option<String>)>,
    pub on_geometry_changed: Box<dyn Fn()>,
}

pub struct OnboardingWindow {
    window: libadwaita::Window,
    stack: gtk4::Stack,
    step_label: gtk4::Label,
    config: Rc<RefCell<Config>>,
    test_label: gtk4::Label,
    screen_status: gtk4::Label,
    screen_btn: gtk4::Button,
    input_status: gtk4::Label,
    input_btn: gtk4::Button,
}

impl OnboardingWindow {
    pub fn new(app: &libadwaita::Application, callbacks: OnboardingCallbacks) -> Rc<Self> {
        let callbacks = Rc::new(callbacks);
        let config = Rc::new(RefCell::new(Config::default()));

        let window = libadwaita::Window::builder()
            .application(app)
            .title(strings::ONBOARDING_TITLE)
            .default_width(ONBOARDING_WIDTH)
            .default_height(ONBOARDING_HEIGHT)
            .resizable(false)
            .hide_on_close(true)
            .build();

        let toolbar = libadwaita::ToolbarView::new();
        let header = libadwaita::HeaderBar::new();
        let step_label = gtk4::Label::new(Some(&strings::onboarding_step_label(1, 3)));
        step_label.add_css_class("dim-label");
        step_label.add_css_class("caption");
        step_label.set_margin_start(8);
        header.pack_start(&step_label);
        header.set_title_widget(Some(&libadwaita::WindowTitle::new(strings::ONBOARDING_TITLE, "")));
        toolbar.add_top_bar(&header);

        let stack = gtk4::Stack::new();
        stack.set_transition_type(gtk4::StackTransitionType::SlideLeftRight);
        stack.set_transition_duration(180);

        // --- Step 1: Choose a model and key ---
        let step1 = make_step_box(strings::ONBOARDING_STEP_1_TITLE, strings::ONBOARDING_STEP_1_SUB);
        let group1 = libadwaita::PreferencesGroup::new();

        let presets = selectable_presets();
        let preset_names: Vec<&str> = presets.iter().map(|p| p.name).collect();
        let preset_combo = libadwaita::ComboRow::builder()
            .title(strings::MODELS_PROVIDER_LABEL)
            .model(&gtk4::StringList::new(&preset_names))
            .build();
        let first_model = presets.first().and_then(|p| p.suggested_models.first()).copied().unwrap_or("");
        let model_row = libadwaita::EntryRow::builder().title(strings::MODELS_MODEL_NAME).text(first_model).build();
        let key_row = libadwaita::PasswordEntryRow::builder().title(strings::MODELS_API_KEY).build();

        let key_link =
            gtk4::LinkButton::with_label(presets.first().map(|p| p.key_url).unwrap_or(""), strings::MODELS_GET_KEY);
        key_link.set_halign(gtk4::Align::Start);
        key_link.set_visible(presets.first().is_some_and(|p| !p.key_url.is_empty()));

        {
            let model_row = model_row.clone();
            let key_row = key_row.clone();
            let key_link = key_link.clone();
            preset_combo.connect_selected_notify(move |combo| {
                let all = selectable_presets();
                if let Some(preset) = all.get(combo.selected() as usize) {
                    model_row.set_text(preset.suggested_models.first().copied().unwrap_or(""));
                    key_row.set_visible(!preset.keyless);
                    if !preset.key_url.is_empty() {
                        key_link.set_uri(preset.key_url);
                        key_link.set_visible(true);
                    } else {
                        key_link.set_visible(false);
                    }
                }
            });
        }

        group1.add(&preset_combo);
        group1.add(&model_row);
        group1.add(&key_row);
        step1.append(&group1);

        let test_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        let test_btn = gtk4::Button::with_label(strings::MODELS_TEST);
        let test_label = gtk4::Label::new(None);
        test_label.set_xalign(0.0);
        test_label.set_wrap(true);
        test_label.set_hexpand(true);
        test_label.add_css_class("caption");
        test_row.append(&test_btn);
        test_row.append(&key_link);
        test_row.append(&test_label);
        step1.append(&test_row);

        {
            let combo = preset_combo.clone();
            let model = model_row.clone();
            let key = key_row.clone();
            let cfg_ref = config.clone();
            let cb = callbacks.clone();
            let lbl = test_label.clone();
            test_btn.connect_clicked(move |_| {
                let all = selectable_presets();
                let Some(preset) = all.get(combo.selected() as usize) else {
                    return;
                };
                let model_name = model.text().trim().to_string();
                let mut next = cfg_ref.borrow().clone();
                if !next.providers.iter().any(|p| p.id == preset.id) {
                    next.providers.push(preset_to_provider(preset));
                }
                next.agent = ModelRef { provider: preset.id.into(), model: model_name.clone(), coordinates: None };
                let key_val = (!preset.keyless && !key.text().trim().is_empty())
                    .then(|| (preset.id.to_string(), key.text().to_string()));
                (cb.on_save_model)(next, key_val);
                lbl.set_text(strings::MODELS_TESTING);
                (cb.on_test_provider)(preset.id.to_string(), model_name);
            });
        }

        let nav1 = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        nav1.set_halign(gtk4::Align::End);
        nav1.set_vexpand(true);
        nav1.set_valign(gtk4::Align::End);
        let skip1 = gtk4::Button::with_label(strings::ONBOARDING_SKIP);
        let next1 = gtk4::Button::with_label(strings::ONBOARDING_CONTINUE);
        next1.add_css_class("suggested-action");
        {
            let stack = stack.clone();
            let step_lbl = step_label.clone();
            skip1.connect_clicked(move |_| {
                stack.set_visible_child_name("step2");
                step_lbl.set_text(&strings::onboarding_step_label(2, 3));
            });
        }
        {
            let combo = preset_combo.clone();
            let model = model_row.clone();
            let key = key_row.clone();
            let cfg_ref = config.clone();
            let cb = callbacks.clone();
            let stack = stack.clone();
            let step_lbl = step_label.clone();
            next1.connect_clicked(move |_| {
                let all = selectable_presets();
                if let Some(preset) = all.get(combo.selected() as usize) {
                    let mut next = cfg_ref.borrow().clone();
                    if !next.providers.iter().any(|p| p.id == preset.id) {
                        next.providers.push(preset_to_provider(preset));
                    }
                    next.agent = ModelRef {
                        provider: preset.id.into(),
                        model: model.text().trim().to_string(),
                        coordinates: None,
                    };
                    let key_val = (!preset.keyless && !key.text().trim().is_empty())
                        .then(|| (preset.id.to_string(), key.text().to_string()));
                    (cb.on_save_model)(next, key_val);
                }
                stack.set_visible_child_name("step2");
                step_lbl.set_text(&strings::onboarding_step_label(2, 3));
            });
        }
        nav1.append(&skip1);
        nav1.append(&next1);
        step1.append(&nav1);

        // --- Step 2: Allow screen and input control ---
        let step2 = make_step_box(strings::ONBOARDING_STEP_2_TITLE, strings::ONBOARDING_STEP_2_SUB);
        let group2 = libadwaita::PreferencesGroup::new();

        let (screen_row, screen_status, screen_btn) = make_permission_row(Permission::ScreenCapture, callbacks.clone());
        let (input_row, input_status, input_btn) = make_permission_row(Permission::InputControl, callbacks.clone());
        group2.add(&screen_row);
        group2.add(&input_row);
        step2.append(&group2);

        let nav2 = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        nav2.set_halign(gtk4::Align::End);
        nav2.set_vexpand(true);
        nav2.set_valign(gtk4::Align::End);
        let back2 = gtk4::Button::with_label(strings::ONBOARDING_BACK);
        let next2 = gtk4::Button::with_label(strings::ONBOARDING_CONTINUE);
        next2.add_css_class("suggested-action");
        {
            let stack = stack.clone();
            let step_lbl = step_label.clone();
            back2.connect_clicked(move |_| {
                stack.set_visible_child_name("step1");
                step_lbl.set_text(&strings::onboarding_step_label(1, 3));
            });
        }
        {
            let stack = stack.clone();
            let step_lbl = step_label.clone();
            next2.connect_clicked(move |_| {
                stack.set_visible_child_name("step3");
                step_lbl.set_text(&strings::onboarding_step_label(3, 3));
            });
        }
        nav2.append(&back2);
        nav2.append(&next2);
        step2.append(&nav2);

        // --- Step 3: Try a first task ---
        let step3 = make_step_box(strings::ONBOARDING_STEP_3_TITLE, strings::ONBOARDING_STEP_3_SUB);
        let task_entry = gtk4::Entry::builder().placeholder_text(strings::ONBOARDING_FIRST_TASK_PLACEHOLDER).build();
        task_entry.update_property(&[gtk4::accessible::Property::Label(strings::ONBOARDING_STEP_3_TITLE)]);
        step3.append(&task_entry);

        let examples = gtk4::FlowBox::new();
        examples.set_selection_mode(gtk4::SelectionMode::None);
        examples.set_column_spacing(8);
        examples.set_row_spacing(8);
        for example in strings::ONBOARDING_EXAMPLES {
            let btn = gtk4::Button::with_label(example);
            btn.add_css_class("freesky-chip");
            let entry = task_entry.clone();
            let text = (*example).to_string();
            btn.connect_clicked(move |_| entry.set_text(&text));
            examples.insert(&btn, -1);
        }
        step3.append(&examples);

        let nav3 = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        nav3.set_halign(gtk4::Align::End);
        nav3.set_vexpand(true);
        nav3.set_valign(gtk4::Align::End);
        let back3 = gtk4::Button::with_label(strings::ONBOARDING_BACK);
        let open_btn = gtk4::Button::with_label(strings::ONBOARDING_FINISH);
        let run_btn = gtk4::Button::with_label(strings::ONBOARDING_RUN_TASK);
        run_btn.add_css_class("suggested-action");
        {
            let stack = stack.clone();
            let step_lbl = step_label.clone();
            back3.connect_clicked(move |_| {
                stack.set_visible_child_name("step2");
                step_lbl.set_text(&strings::onboarding_step_label(2, 3));
            });
        }
        {
            let cb = callbacks.clone();
            let win = window.clone();
            open_btn.connect_clicked(move |_| {
                win.set_visible(false);
                (cb.on_finish)(None);
            });
        }
        {
            let cb = callbacks.clone();
            let win = window.clone();
            let entry = task_entry.clone();
            run_btn.connect_clicked(move |_| {
                let text = entry.text().trim().to_string();
                win.set_visible(false);
                (cb.on_finish)((!text.is_empty()).then_some(text));
            });
        }
        {
            let run_btn = run_btn.clone();
            task_entry.connect_activate(move |_| run_btn.emit_clicked());
        }
        nav3.append(&back3);
        nav3.append(&open_btn);
        nav3.append(&run_btn);
        step3.append(&nav3);

        stack.add_named(&step1, Some("step1"));
        stack.add_named(&step2, Some("step2"));
        stack.add_named(&step3, Some("step3"));
        toolbar.set_content(Some(&stack));
        window.set_content(Some(&toolbar));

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
            stack,
            step_label,
            config,
            test_label,
            screen_status,
            screen_btn,
            input_status,
            input_btn,
        })
    }

    pub fn present(&self) {
        self.stack.set_visible_child_name("step1");
        self.step_label.set_text(&strings::onboarding_step_label(1, 3));
        self.window.present();
    }

    pub fn render(&self, state: &ViewState) {
        *self.config.borrow_mut() = state.config.clone();

        if let Some(res) = &state.provider_test {
            if let Some(err) = &res.error {
                self.test_label.set_text(&strings::models_test_err(&res.model, err, res.latency_ms));
            } else {
                self.test_label.set_text(&strings::models_test_ok(&res.model, res.latency_ms));
            }
        }

        let screen =
            state.permissions.get(&Permission::ScreenCapture).copied().unwrap_or(PermissionStatus::NotDetermined);
        update_permission_widgets(&self.screen_status, &self.screen_btn, screen);

        let input =
            state.permissions.get(&Permission::InputControl).copied().unwrap_or(PermissionStatus::NotDetermined);
        update_permission_widgets(&self.input_status, &self.input_btn, input);
    }

    pub fn desktop_rect(&self) -> Option<Rect> {
        if !self.window.is_visible() {
            return None;
        }
        let mon = monitor_rect_for_window(&self.window)?;
        let (w, h) = window_size(&self.window).unwrap_or((f64::from(ONBOARDING_WIDTH), f64::from(ONBOARDING_HEIGHT)));
        Some(crate::state::centered_rect(mon, w, h))
    }
}

fn make_step_box(title: &str, subtitle: &str) -> gtk4::Box {
    let bx = gtk4::Box::new(gtk4::Orientation::Vertical, 14);
    bx.set_margin_top(20);
    bx.set_margin_bottom(20);
    bx.set_margin_start(24);
    bx.set_margin_end(24);

    let title_lbl = gtk4::Label::new(Some(title));
    title_lbl.add_css_class("title-2");
    title_lbl.set_xalign(0.0);
    title_lbl.set_wrap(true);
    bx.append(&title_lbl);

    let sub_lbl = gtk4::Label::new(Some(subtitle));
    sub_lbl.add_css_class("dim-label");
    sub_lbl.set_xalign(0.0);
    sub_lbl.set_wrap(true);
    bx.append(&sub_lbl);

    bx
}

fn make_permission_row(
    permission: Permission,
    callbacks: Rc<OnboardingCallbacks>,
) -> (libadwaita::ActionRow, gtk4::Label, gtk4::Button) {
    let row = libadwaita::ActionRow::builder()
        .title(strings::permission_title(permission))
        .subtitle(strings::permission_description(permission))
        .build();

    let status_lbl = gtk4::Label::new(Some(strings::permission_status_label(PermissionStatus::NotDetermined)));
    status_lbl.add_css_class("caption");
    status_lbl.add_css_class("dim-label");
    status_lbl.set_valign(gtk4::Align::Center);

    let allow_btn = gtk4::Button::with_label(strings::ONBOARDING_ALLOW);
    allow_btn.set_valign(gtk4::Align::Center);
    allow_btn.connect_clicked(move |_| (callbacks.on_request_permission)(permission));

    row.add_suffix(&status_lbl);
    row.add_suffix(&allow_btn);
    (row, status_lbl, allow_btn)
}

fn update_permission_widgets(status_lbl: &gtk4::Label, btn: &gtk4::Button, status: PermissionStatus) {
    status_lbl.set_text(strings::permission_status_label(status));
    let granted_or_unavail = matches!(status, PermissionStatus::Granted | PermissionStatus::Unavailable);
    btn.set_sensitive(!granted_or_unavail);
    btn.set_visible(status != PermissionStatus::Granted);
}
