//! Three-step first-run setup:
//! 1. Connect an AI
//! 2. Allow screen and input control (the system asks)
//! 3. Try a first task

use std::rc::Rc;

use freesky_api::{
    Command,
    config::UsageLevel,
    platform::{Permission, PermissionStatus},
};
use gtk4::prelude::*;
use libadwaita::prelude::*;

use crate::{
    ai::is_ready,
    state::ViewState,
    strings,
    ui::{ai::AiGroups, telemetry::UsageRow},
};

const ONBOARDING_WIDTH: i32 = 560;
/// Cuts through a row of the list, which shows that there are more.
const ONBOARDING_HEIGHT: i32 = 640;
const STEP_MARGIN: i32 = 24;

pub struct OnboardingCallbacks {
    /// From the step about AI.
    pub on_command: Rc<dyn Fn(Command)>,
    pub on_request_permission: Box<dyn Fn(Permission)>,
    /// Nothing is sent before the setup is finished.
    pub on_usage_level: Box<dyn Fn(UsageLevel)>,
    pub on_finish: Box<dyn Fn(Option<String>)>,
    pub on_geometry_changed: Box<dyn Fn()>,
}

pub struct OnboardingWindow {
    window: libadwaita::Window,
    stack: gtk4::Stack,
    step_label: gtk4::Label,
    ai: Rc<AiGroups>,
    continue_btn: gtk4::Button,
    /// Names the shortcut.
    try_it: gtk4::Label,
    run_btn: gtk4::Button,
    screen_status: gtk4::Label,
    screen_btn: gtk4::Button,
    input_status: gtk4::Label,
    input_btn: gtk4::Button,
    usage: UsageRow,
}

impl OnboardingWindow {
    pub fn new(app: &libadwaita::Application, callbacks: OnboardingCallbacks) -> Rc<Self> {
        let callbacks = Rc::new(callbacks);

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

        // --- Step 1: Connect an AI ---
        let step1 = make_step_box(strings::ONBOARDING_STEP_1_TITLE, strings::ONBOARDING_STEP_1_SUB);
        let ai = AiGroups::new(callbacks.on_command.clone());
        let groups = gtk4::Box::new(gtk4::Orientation::Vertical, 24);
        groups.set_margin_start(STEP_MARGIN);
        groups.set_margin_end(STEP_MARGIN);
        groups.set_margin_top(4);
        groups.set_margin_bottom(4);
        ai.groups().into_iter().for_each(|group| groups.append(group));
        let scroll = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vexpand(true)
            .child(&groups)
            .build();
        scroll.add_css_class("undershoot-top");
        scroll.add_css_class("undershoot-bottom");
        // The list goes up to the edge of the window, or it would cut off the shadows of its rows.
        for words in [step1.first_child(), step1.last_child()].into_iter().flatten() {
            words.set_margin_start(STEP_MARGIN);
            words.set_margin_end(STEP_MARGIN);
        }
        step1.set_margin_start(0);
        step1.set_margin_end(0);
        step1.append(&scroll);
        // The list goes on below, and must not look cut off.
        step1.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));

        let terms =
            gtk4::Label::builder().label(strings::terms_apply()).use_markup(true).wrap(true).xalign(0.0).build();
        terms.add_css_class("caption");
        terms.add_css_class("dim-label");
        terms.set_margin_start(STEP_MARGIN);
        terms.set_margin_end(STEP_MARGIN);
        step1.append(&terms);

        let nav1 = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        nav1.set_halign(gtk4::Align::End);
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
            let stack = stack.clone();
            let step_lbl = step_label.clone();
            next1.connect_clicked(move |_| {
                stack.set_visible_child_name("step2");
                step_lbl.set_text(&strings::onboarding_step_label(2, 3));
            });
        }
        nav1.append(&skip1);
        nav1.append(&next1);
        nav1.set_margin_end(STEP_MARGIN);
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
        let step3 = make_step_box(strings::ONBOARDING_STEP_3_TITLE, &strings::onboarding_try("", true));
        let try_it = step3.last_child().and_downcast::<gtk4::Label>().expect("the line below the title");
        let task_entry = gtk4::Entry::builder().placeholder_text(strings::ONBOARDING_FIRST_TASK_PLACEHOLDER).build();
        task_entry.update_property(&[gtk4::accessible::Property::Label(strings::ONBOARDING_STEP_3_TITLE)]);
        step3.append(&task_entry);

        let examples = gtk4::FlowBox::new();
        examples.set_selection_mode(gtk4::SelectionMode::None);
        examples.set_column_spacing(8);
        examples.set_row_spacing(8);
        for example in strings::ONBOARDING_EXAMPLES {
            let btn = gtk4::Button::with_label(example);
            let entry = task_entry.clone();
            let text = (*example).to_string();
            btn.connect_clicked(move |_| entry.set_text(&text));
            examples.insert(&btn, -1);
        }
        step3.append(&examples);

        let usage_group = libadwaita::PreferencesGroup::builder().description(strings::ONBOARDING_USAGE_ABOUT).build();
        usage_group.set_margin_top(12);
        let usage = UsageRow::new({
            let cb = callbacks.clone();
            move |level| (cb.on_usage_level)(level)
        });
        usage_group.add(&usage.row);
        step3.append(&usage_group);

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
            task_entry.connect_activate(move |_| {
                if run_btn.is_sensitive() {
                    run_btn.emit_clicked();
                }
            });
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
            ai,
            continue_btn: next1,
            try_it,
            run_btn,
            screen_status,
            screen_btn,
            input_status,
            input_btn,
            usage,
        })
    }

    pub fn present(&self) {
        self.stack.set_visible_child_name("step1");
        self.step_label.set_text(&strings::onboarding_step_label(1, 3));
        self.window.present();
    }

    pub fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    pub fn render(&self, state: &ViewState) {
        self.ai.render(state);
        self.usage.render(state);
        self.continue_btn.set_sensitive(is_ready(&state.config));
        self.try_it.set_text(&strings::onboarding_try(&state.config.general.shortcut, is_ready(&state.config)));
        self.run_btn.set_sensitive(is_ready(&state.config));

        let screen =
            state.permissions.get(&Permission::ScreenCapture).copied().unwrap_or(PermissionStatus::NotDetermined);
        update_permission_widgets(&self.screen_status, &self.screen_btn, screen);

        let input =
            state.permissions.get(&Permission::InputControl).copied().unwrap_or(PermissionStatus::NotDetermined);
        update_permission_widgets(&self.input_status, &self.input_btn, input);
    }
}

fn make_step_box(title: &str, subtitle: &str) -> gtk4::Box {
    let bx = gtk4::Box::new(gtk4::Orientation::Vertical, 14);
    bx.set_margin_top(20);
    bx.set_margin_bottom(20);
    bx.set_margin_start(STEP_MARGIN);
    bx.set_margin_end(STEP_MARGIN);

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
