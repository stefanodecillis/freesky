//! Three-step first-run setup:
//! 1. Connect an AI
//! 2. Allow screen and input control (the system asks)
//! 3. What there is to know, and off it goes

use std::rc::Rc;

use freesky_api::{
    Command,
    config::UsageLevel,
    platform::{Permission, PermissionStatus},
};
use gtk4::{glib, prelude::*};
use libadwaita::prelude::*;

use crate::{
    ai::is_ready,
    shortcuts::files_here,
    state::ViewState,
    strings,
    ui::{
        ai::{AiGroups, button_in},
        telemetry::UsageRow,
    },
};

const ONBOARDING_WIDTH: i32 = 560;
/// Cuts through a row of the list, which shows that there are more.
const ONBOARDING_HEIGHT: i32 = 640;
const STEP_MARGIN: i32 = 24;
const STEPS: [&str; 3] = ["ai", "permissions", "done"];
/// FreeSky can do nothing without these.
const NEEDED: [Permission; 2] = [Permission::ScreenCapture, Permission::InputControl];

pub struct OnboardingCallbacks {
    /// From the step about AI.
    pub on_command: Rc<dyn Fn(Command)>,
    pub on_request_permission: Box<dyn Fn(Permission)>,
    /// Nothing is sent before the setup is finished.
    pub on_usage_level: Box<dyn Fn(UsageLevel)>,
    pub on_finish: Box<dyn Fn()>,
    /// The window was closed on the last page, where there is nothing left to see but Start.
    pub on_leave: Box<dyn Fn()>,
    pub on_geometry_changed: Box<dyn Fn()>,
}

pub struct OnboardingWindow {
    window: libadwaita::Window,
    pages: Pages,
    ai: Rc<AiGroups>,
    ai_title: gtk4::Label,
    ai_about: gtk4::Label,
    /// Those that lead on from the first two steps, and past them.
    ai_buttons: Buttons,
    permission_buttons: Buttons,
    permissions: Vec<PermissionRow>,
    done_title: gtk4::Label,
    done_about: gtk4::Label,
    missing: libadwaita::PreferencesGroup,
    missing_rows: Vec<(Missing, libadwaita::ActionRow)>,
    start: gtk4::Button,
    usage: UsageRow,
}

/// The steps, and the line that says which one it is.
#[derive(Clone)]
struct Pages {
    stack: gtk4::Stack,
    label: gtk4::Label,
}

impl Pages {
    fn show(&self, step: usize) {
        self.stack.set_visible_child_name(STEPS[step]);
        self.label.set_text(&strings::onboarding_step_label(step + 1, STEPS.len()));
    }
}

/// At the end of a step: back at one side, and on at the other.
struct Buttons {
    row: gtk4::Box,
    skip: gtk4::Button,
    next: gtk4::Button,
}

impl Buttons {
    fn new(pages: &Pages, step: usize, next: &str) -> Self {
        let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        if step > 0 {
            let back = gtk4::Button::with_label(strings::ONBOARDING_BACK);
            let pages = pages.clone();
            back.connect_clicked(move |_| pages.show(step - 1));
            row.append(&back);
        }
        // What pushes the others to the edge, whichever of them are there.
        let between = gtk4::Box::builder().hexpand(true).build();
        row.append(&between);
        let skip = gtk4::Button::with_label(strings::ONBOARDING_SKIP);
        let next = gtk4::Button::with_label(next);
        next.add_css_class("suggested-action");
        if step + 1 < STEPS.len() {
            for button in [&skip, &next] {
                let pages = pages.clone();
                button.connect_clicked(move |_| pages.show(step + 1));
            }
            row.append(&skip);
        }
        row.append(&next);
        Self { row, skip, next }
    }

    /// Whoever has done what the step is for has nothing to skip.
    fn render(&self, is_done: bool) {
        self.next.set_sensitive(is_done);
        self.skip.set_visible(!is_done);
    }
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

        let label = gtk4::Label::new(None);
        label.add_css_class("dim-label");
        label.add_css_class("caption");
        label.set_margin_start(8);
        let header = libadwaita::HeaderBar::new();
        header.pack_start(&label);
        header.set_title_widget(Some(&libadwaita::WindowTitle::new(strings::ONBOARDING_TITLE, "")));
        let stack = gtk4::Stack::builder()
            .transition_type(gtk4::StackTransitionType::SlideLeftRight)
            .transition_duration(180)
            .build();
        let pages = Pages { stack, label };

        // --- Connect an AI ---
        let ai = AiGroups::new(callbacks.on_command.clone());
        let terms =
            gtk4::Label::builder().label(strings::terms_apply()).use_markup(true).wrap(true).xalign(0.0).build();
        terms.add_css_class("caption");
        terms.add_css_class("dim-label");
        let ai_buttons = Buttons::new(&pages, 0, strings::ONBOARDING_CONTINUE);
        let (page, ai_title, ai_about) = step(
            (strings::ONBOARDING_STEP_1_TITLE, strings::ONBOARDING_STEP_1_SUB),
            &ai.groups().map(|group| group.clone().upcast()),
            &[terms.upcast_ref(), ai_buttons.row.upcast_ref()],
        );
        pages.stack.add_named(&page, Some(STEPS[0]));

        // --- Allow screen and input control ---
        let group = libadwaita::PreferencesGroup::new();
        let permissions: Vec<_> =
            NEEDED.into_iter().map(|permission| PermissionRow::new(permission, callbacks.clone())).collect();
        permissions.iter().for_each(|permission| group.add(&permission.row));
        let permission_buttons = Buttons::new(&pages, 1, strings::ONBOARDING_CONTINUE);
        let (page, ..) = step(
            (strings::ONBOARDING_STEP_2_TITLE, strings::ONBOARDING_STEP_2_SUB),
            &[group.upcast()],
            &[permission_buttons.row.upcast_ref()],
        );
        pages.stack.add_named(&page, Some(STEPS[1]));

        // --- Off it goes ---
        // Only to read. Whoever has just begun says it to the bar, which is where they will do it from now on.
        let examples = libadwaita::PreferencesGroup::builder().title(strings::ONBOARDING_EXAMPLES_GROUP).build();
        for example in strings::ONBOARDING_EXAMPLES {
            let title = format!("\u{201c}{example}\u{201d}");
            examples.add(&libadwaita::ActionRow::builder().use_markup(false).title(title).focusable(false).build());
        }
        let missing = libadwaita::PreferencesGroup::new();
        let missing_rows: Vec<_> = Missing::ALL.into_iter().map(|one| (one, one.row(&pages, &callbacks))).collect();
        missing_rows.iter().for_each(|(_, row)| missing.add(row));
        let usage_group = libadwaita::PreferencesGroup::builder().description(strings::ONBOARDING_USAGE_ABOUT).build();
        let usage = UsageRow::new({
            let cb = callbacks.clone();
            move |level| (cb.on_usage_level)(level)
        });
        usage_group.add(&usage.row);
        let start = Buttons::new(&pages, 2, strings::ONBOARDING_START);
        start.next.connect_clicked({
            let (cb, window) = (callbacks.clone(), window.downgrade());
            move |_| {
                window.upgrade().inspect(|window| window.set_visible(false));
                (cb.on_finish)();
            }
        });
        let (page, done_title, done_about) = step(
            (strings::ONBOARDING_STEP_3_TITLE, ""),
            &[missing.clone().upcast(), examples.upcast()],
            // Never below the edge: nothing is sent that somebody could not have seen here.
            &[usage_group.upcast_ref(), start.row.upcast_ref()],
        );
        pages.stack.add_named(&page, Some(STEPS[2]));

        let toolbar = libadwaita::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&pages.stack));
        window.set_content(Some(&toolbar));
        // Return leads on, from wherever nothing else takes it.
        pages.stack.connect_visible_child_name_notify({
            let window = window.downgrade();
            let leading = [&ai_buttons.next, &permission_buttons.next, &start.next].map(|button| button.downgrade());
            move |stack| {
                let step = STEPS.iter().position(|step| stack.visible_child_name().as_deref() == Some(step));
                let button = step.and_then(|step| leading[step].upgrade());
                // Return never passes over what is missing.
                let button = button.filter(|button| button.has_css_class("suggested-action"));
                window.upgrade().inspect(|window| window.set_default_widget(button.as_ref()));
            }
        });
        window.set_default_widget(Some(&ai_buttons.next));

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

        window.connect_close_request({
            let stack = pages.stack.clone();
            move |_| {
                // On an earlier one, nobody has seen yet what they can choose about usage data.
                if stack.visible_child_name().as_deref() == STEPS.last().copied() {
                    (callbacks.on_leave)();
                }
                glib::Propagation::Proceed
            }
        });

        let start = start.next;
        Rc::new(Self {
            window,
            pages,
            ai,
            ai_title,
            ai_about,
            ai_buttons,
            permission_buttons,
            permissions,
            done_title,
            done_about,
            missing,
            missing_rows,
            start,
            usage,
        })
    }

    pub fn present(&self) {
        self.pages.show(0);
        self.window.present();
    }

    pub fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    pub fn render(&self, state: &ViewState) {
        self.ai.render(state);
        self.usage.render(state);
        self.ai_buttons.render(is_ready(&state.config));
        let is_connected = is_ready(&state.config);
        self.ai_title.set_text(if is_connected {
            strings::ONBOARDING_STEP_1_DONE
        } else {
            strings::ONBOARDING_STEP_1_TITLE
        });
        self.ai_about.set_text(if is_connected {
            strings::ONBOARDING_STEP_1_DONE_SUB
        } else {
            strings::ONBOARDING_STEP_1_SUB
        });
        self.permissions.iter().for_each(|permission| permission.render(status_of(permission.permission, state)));
        self.permission_buttons.render(NEEDED.iter().all(|needed| !is_missing(*needed, state)));

        for (one, row) in &self.missing_rows {
            row.set_visible(one.is_missing(state));
        }
        let is_complete = !Missing::ALL.iter().any(|one| one.is_missing(state));
        self.missing.set_visible(!is_complete);
        if is_complete {
            self.done_title.set_text(strings::ONBOARDING_STEP_3_TITLE);
            let by_hand = files_here() != (false, false);
            self.done_about.set_text(&strings::onboarding_opens(&state.config.general.shortcut, by_hand));
            self.start.add_css_class("suggested-action");
        } else {
            self.done_title.set_text(strings::ONBOARDING_ALMOST);
            self.done_about.set_text(strings::ONBOARDING_ALMOST_SUB);
            // Nobody is held here, but what is missing comes first.
            self.start.remove_css_class("suggested-action");
        }
        if self.pages.stack.visible_child_name().as_deref() == STEPS.last().copied() {
            self.window.set_default_widget(is_complete.then_some(&self.start));
        }
    }
}

/// What has to be there before a task can work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Missing {
    Ai,
    Permission(Permission),
}

impl Missing {
    const ALL: [Self; 3] = [Self::Ai, Self::Permission(NEEDED[0]), Self::Permission(NEEDED[1])];

    fn is_missing(self, state: &ViewState) -> bool {
        match self {
            Self::Ai => !is_ready(&state.config),
            Self::Permission(permission) => is_missing(permission, state),
        }
    }

    /// With the way to the step where it can be done.
    fn row(self, pages: &Pages, callbacks: &Rc<OnboardingCallbacks>) -> libadwaita::ActionRow {
        let (title, about, does, step) = match self {
            Self::Ai => (strings::ONBOARDING_NO_AI, "", strings::CONNECT, 0),
            Self::Permission(permission) => {
                (strings::permission_title(permission), strings::ONBOARDING_NOT_ALLOWED, strings::ONBOARDING_ALLOW, 1)
            }
        };
        let row = libadwaita::ActionRow::builder().title(title).subtitle(about).build();
        let sign = gtk4::Image::from_icon_name("dialog-warning-symbolic");
        sign.add_css_class("warning");
        row.add_prefix(&sign);
        let button = button_in(&row, does);
        let (pages, callbacks) = (pages.clone(), callbacks.clone());
        button.connect_clicked(move |_| {
            pages.show(step);
            if let Self::Permission(permission) = self {
                (callbacks.on_request_permission)(permission);
            }
        });
        row
    }
}

fn status_of(permission: Permission, state: &ViewState) -> PermissionStatus {
    state.permissions.get(&permission).copied().unwrap_or(PermissionStatus::NotDetermined)
}

/// Where a desktop does not have it, nobody can allow it.
fn is_missing(permission: Permission, state: &ViewState) -> bool {
    !matches!(status_of(permission, state), PermissionStatus::Granted | PermissionStatus::Unavailable)
}

/// What it is about, then `parts`, which can be longer than the window, and `end` always in sight below them.
/// Gives back the title and the line below it as well.
fn step(
    (title, about): (&str, &str),
    parts: &[gtk4::Widget],
    end: &[&gtk4::Widget],
) -> (gtk4::Box, gtk4::Label, gtk4::Label) {
    let line = |text: &str, class: &str| {
        let label = gtk4::Label::builder().label(text).xalign(0.0).wrap(true).build();
        label.add_css_class(class);
        label
    };
    let (title, about) = (line(title, "title-2"), line(about, "dim-label"));
    let page = gtk4::Box::new(gtk4::Orientation::Vertical, 14);
    page.set_margin_top(20);
    page.set_margin_bottom(20);
    page.append(&title);
    page.append(&about);

    let column = gtk4::Box::new(gtk4::Orientation::Vertical, 24);
    column.set_margin_top(4);
    column.set_margin_bottom(4);
    parts.iter().for_each(|part| column.append(part));
    let scroll =
        gtk4::ScrolledWindow::builder().hscrollbar_policy(gtk4::PolicyType::Never).vexpand(true).child(&column).build();
    scroll.add_css_class("undershoot-top");
    // It goes on below, and must not look cut off.
    scroll.add_css_class("undershoot-bottom");
    page.append(&scroll);
    end.iter().for_each(|part| page.append(*part));
    // What scrolls goes up to the edge of the window, or it would cut off the shadows of the rows.
    let inner = [title.upcast_ref::<gtk4::Widget>(), about.upcast_ref(), column.upcast_ref()];
    for part in inner.into_iter().chain(end.iter().copied()) {
        part.set_margin_start(STEP_MARGIN);
        part.set_margin_end(STEP_MARGIN);
    }
    (page, title, about)
}

struct PermissionRow {
    permission: Permission,
    row: libadwaita::ActionRow,
    allowed: gtk4::Image,
    status: gtk4::Label,
    allow: gtk4::Button,
}

impl PermissionRow {
    fn new(permission: Permission, callbacks: Rc<OnboardingCallbacks>) -> Self {
        let title = strings::permission_title(permission);
        let row =
            libadwaita::ActionRow::builder().title(title).subtitle(strings::permission_description(permission)).build();
        let allowed = gtk4::Image::from_icon_name("object-select-symbolic");
        allowed.add_css_class("success");
        let status = gtk4::Label::builder().valign(gtk4::Align::Center).build();
        row.add_suffix(&allowed);
        row.add_suffix(&status);
        let allow = button_in(&row, strings::ONBOARDING_ALLOW);
        allow.connect_clicked(move |_| (callbacks.on_request_permission)(permission));
        Self { permission, row, allowed, status, allow }
    }

    fn render(&self, status: PermissionStatus) {
        let can_ask = !matches!(status, PermissionStatus::Granted | PermissionStatus::Unavailable);
        self.allowed.set_visible(status == PermissionStatus::Granted);
        self.status.set_text(strings::permission_status_label(status));
        // "Denied" alone would leave them standing there.
        let is_denied = status == PermissionStatus::Denied;
        let about = strings::permission_description(self.permission);
        self.row.set_subtitle(if is_denied { strings::PERMISSION_DENIED } else { about });
        // Nothing has happened yet, and the button says so.
        self.status.set_visible(status != PermissionStatus::NotDetermined);
        self.allow.set_visible(can_ask);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_step_knows_what_is_missing() {
        let missing = |state: &ViewState| Missing::ALL.map(|one| one.is_missing(state));
        let mut state = ViewState::new(true, false);
        assert_eq!(missing(&state), [true, true, true]);
        state.permissions.insert(Permission::ScreenCapture, PermissionStatus::Granted);
        // There is nothing to allow on this desktop, so nobody is asked for it.
        state.permissions.insert(Permission::InputControl, PermissionStatus::Unavailable);
        assert_eq!(missing(&state), [true, false, false]);
        state.config.providers = vec![freesky_providers::service("ollama").unwrap()];
        state.config.agent.provider = "ollama".into();
        state.config.agent.model = "a".into();
        assert_eq!(missing(&state), [false, false, false]);
    }

    #[test]
    fn it_says_how_to_open_freesky_as_it_is_on_this_desktop() {
        let next = "Press Start, then type or say what you want.";
        assert_eq!(strings::onboarding_opens("", false), next);
        assert_eq!(
            strings::onboarding_opens("super+alt+space", false),
            format!("{next} Later, Super+Alt+Space opens FreeSky.")
        );
        assert!(
            strings::onboarding_opens("super+alt+space", true)
                .contains("To open it with Super+Alt+Space, add the line")
        );
    }
}
