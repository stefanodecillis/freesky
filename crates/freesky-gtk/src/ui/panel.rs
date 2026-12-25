//! Compact floating command bar (~420 px wide, top-right on layer-shell,
//! small floating window on GNOME). Built once at startup for instant toggle.

use std::{cell::RefCell, rc::Rc};

use freesky_api::{
    SessionState,
    protocol::{ActionOutcome, Speaker},
};
use gtk4::{gdk, gio, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use crate::{
    state::{PanelKeyboardPolicy, ViewState},
    strings,
    ui::{monitor_rect_for_window, window_size},
};

pub const PANEL_WIDTH: i32 = 420;
pub const PANEL_MARGIN_TOP: i32 = 16;
pub const PANEL_MARGIN_RIGHT: i32 = 16;

/// Callbacks emitted by user actions in the floating panel.
pub struct PanelCallbacks {
    pub on_submit: Box<dyn Fn(String)>,
    pub on_stop: Box<dyn Fn()>,
    pub on_resume: Box<dyn Fn()>,
    pub on_toggle_mic: Box<dyn Fn(bool)>,
    pub on_minimise: Box<dyn Fn()>,
    pub on_open_settings: Box<dyn Fn()>,
    pub on_open_first_run: Box<dyn Fn()>,
    pub on_quit: Box<dyn Fn()>,
    pub on_dismiss_note: Box<dyn Fn(u64)>,
    pub on_dismiss_gnome_notice: Box<dyn Fn()>,
    pub on_dismiss_problem: Box<dyn Fn()>,
    pub on_draft_changed: Box<dyn Fn(String)>,
    pub on_geometry_changed: Box<dyn Fn()>,
}

pub struct PanelWindow {
    window: gtk4::ApplicationWindow,
    layer_shell: bool,
    status_dot: gtk4::Box,
    status_spinner: libadwaita::Spinner,
    status_label: gtk4::Label,
    resume_btn: gtk4::Button,
    stop_btn: gtk4::Button,
    problem_box: gtk4::Box,
    problem_label: gtk4::Label,
    problem_hint: gtk4::Label,
    gnome_notice_box: gtk4::Box,
    gnome_notes_box: gtk4::Box,
    activity_scroll: gtk4::ScrolledWindow,
    activity_box: gtk4::Box,
    messages_box: gtk4::Box,
    action_strip: gtk4::Box,
    action_label: gtk4::Label,
    text_view: gtk4::TextView,
    placeholder_label: gtk4::Label,
    mic_btn: gtk4::ToggleButton,
    mic_meter: gtk4::ProgressBar,
    send_btn: gtk4::Button,
    updating_mic: Rc<RefCell<bool>>,
    escape_can_minimise: Rc<RefCell<bool>>,
    last_policy: RefCell<PanelKeyboardPolicy>,
    callbacks: Rc<PanelCallbacks>,
}

impl PanelWindow {
    pub fn new(app: &libadwaita::Application, layer_shell: bool, callbacks: PanelCallbacks) -> Rc<Self> {
        let callbacks = Rc::new(callbacks);
        let updating_mic = Rc::new(RefCell::new(false));
        let escape_can_minimise = Rc::new(RefCell::new(true));

        let window = gtk4::ApplicationWindow::builder()
            .application(app)
            .title(strings::APP_NAME)
            .default_width(PANEL_WIDTH)
            .resizable(false)
            .decorated(false)
            .build();
        window.add_css_class("freesky-floating");
        window.update_property(&[gtk4::accessible::Property::Label(strings::A11Y_PANEL_WINDOW)]);

        if layer_shell {
            window.init_layer_shell();
            window.set_namespace(Some("freesky-panel"));
            window.set_layer(Layer::Overlay);
            window.set_anchor(Edge::Top, true);
            window.set_anchor(Edge::Right, true);
            window.set_margin(Edge::Top, PANEL_MARGIN_TOP);
            window.set_margin(Edge::Right, PANEL_MARGIN_RIGHT);
            window.set_keyboard_mode(KeyboardMode::OnDemand);
            window.set_exclusive_zone(0);
        }

        // Card container
        let card = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        card.set_width_request(PANEL_WIDTH);
        card.add_css_class("freesky-panel-card");

        // Header strip inside WindowHandle so it can be dragged on GNOME
        let header_handle = gtk4::WindowHandle::new();
        let header = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        header.add_css_class("freesky-panel-header");

        let app_icon = gtk4::Image::from_icon_name("io.github.freesky.FreeSky-symbolic");
        app_icon.set_pixel_size(16);
        app_icon.set_valign(gtk4::Align::Center);
        header.append(&app_icon);

        let status_dot = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        status_dot.add_css_class("freesky-status-dot");
        status_dot.set_valign(gtk4::Align::Center);
        header.append(&status_dot);

        let status_spinner = libadwaita::Spinner::new();
        status_spinner.set_width_request(14);
        status_spinner.set_height_request(14);
        status_spinner.set_valign(gtk4::Align::Center);
        status_spinner.set_visible(false);
        header.append(&status_spinner);

        let status_label = gtk4::Label::new(Some(strings::STATUS_READY));
        status_label.add_css_class("freesky-status-label");
        status_label.add_css_class("freesky-status-idle");
        status_label.set_xalign(0.0);
        status_label.set_hexpand(true);
        status_label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        status_label.set_single_line_mode(true);
        header.append(&status_label);

        let resume_btn = gtk4::Button::with_label(strings::BTN_RESUME);
        resume_btn.add_css_class("suggested-action");
        resume_btn.add_css_class("freesky-resume-btn");
        resume_btn.set_visible(false);
        resume_btn.update_property(&[gtk4::accessible::Property::Label(strings::A11Y_RESUME)]);
        {
            let cb = callbacks.clone();
            resume_btn.connect_clicked(move |_| (cb.on_resume)());
        }
        header.append(&resume_btn);

        let stop_btn = gtk4::Button::new();
        let stop_content = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
        let stop_icon = gtk4::Image::from_icon_name("media-playback-stop-symbolic");
        stop_icon.set_pixel_size(14);
        stop_content.append(&stop_icon);
        stop_content.append(&gtk4::Label::new(Some(strings::BTN_STOP)));
        stop_btn.set_child(Some(&stop_content));
        stop_btn.add_css_class("destructive-action");
        stop_btn.add_css_class("freesky-stop-btn");
        stop_btn.set_visible(false);
        stop_btn.update_property(&[gtk4::accessible::Property::Label(strings::A11Y_STOP)]);
        {
            let cb = callbacks.clone();
            stop_btn.connect_clicked(move |_| (cb.on_stop)());
        }
        header.append(&stop_btn);

        let min_btn = gtk4::Button::from_icon_name("window-minimize-symbolic");
        min_btn.add_css_class("flat");
        min_btn.add_css_class("freesky-icon-btn");
        min_btn.set_tooltip_text(Some(strings::BTN_MINIMISE));
        min_btn.update_property(&[gtk4::accessible::Property::Label(strings::A11Y_MINIMISE)]);
        {
            let cb = callbacks.clone();
            min_btn.connect_clicked(move |_| (cb.on_minimise)());
        }
        header.append(&min_btn);

        // App menu (Settings, First-run setup, Quit)
        let menu_model = gio::Menu::new();
        menu_model.append(Some(strings::MENU_SETTINGS), Some("win.open-settings"));
        menu_model.append(Some(strings::MENU_FIRST_RUN), Some("win.open-first-run"));
        menu_model.append(Some(strings::MENU_QUIT), Some("win.quit-app"));

        let menu_btn = gtk4::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .menu_model(&menu_model)
            .tooltip_text(strings::BTN_MENU)
            .build();
        menu_btn.add_css_class("flat");
        menu_btn.add_css_class("freesky-icon-btn");
        menu_btn.update_property(&[gtk4::accessible::Property::Label(strings::A11Y_MENU)]);
        header.append(&menu_btn);

        let action_settings = gio::SimpleAction::new("open-settings", None);
        {
            let cb = callbacks.clone();
            action_settings.connect_activate(move |_, _| (cb.on_open_settings)());
        }
        let action_first_run = gio::SimpleAction::new("open-first-run", None);
        {
            let cb = callbacks.clone();
            action_first_run.connect_activate(move |_, _| (cb.on_open_first_run)());
        }
        let action_quit = gio::SimpleAction::new("quit-app", None);
        {
            let cb = callbacks.clone();
            action_quit.connect_activate(move |_, _| (cb.on_quit)());
        }
        window.add_action(&action_settings);
        window.add_action(&action_first_run);
        window.add_action(&action_quit);

        header_handle.set_child(Some(&header));
        card.append(&header_handle);

        // Problem banner (hidden by default)
        let problem_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        problem_box.add_css_class("freesky-problem-banner");
        problem_box.set_visible(false);
        let problem_icon = gtk4::Image::from_icon_name("dialog-error-symbolic");
        problem_icon.set_valign(gtk4::Align::Start);
        problem_box.append(&problem_icon);
        let problem_text_col = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        problem_text_col.set_hexpand(true);
        let problem_label = gtk4::Label::new(None);
        problem_label.set_xalign(0.0);
        problem_label.set_wrap(true);
        problem_label.add_css_class("freesky-msg-text");
        let problem_hint = gtk4::Label::new(None);
        problem_hint.set_xalign(0.0);
        problem_hint.set_wrap(true);
        problem_hint.add_css_class("dim-label");
        problem_hint.add_css_class("caption");
        problem_text_col.append(&problem_label);
        problem_text_col.append(&problem_hint);
        problem_box.append(&problem_text_col);
        let problem_dismiss = gtk4::Button::from_icon_name("window-close-symbolic");
        problem_dismiss.add_css_class("flat");
        problem_dismiss.add_css_class("freesky-icon-btn");
        problem_dismiss.set_valign(gtk4::Align::Start);
        problem_dismiss.update_property(&[gtk4::accessible::Property::Label(strings::BTN_DISMISS)]);
        {
            let cb = callbacks.clone();
            problem_dismiss.connect_clicked(move |_| (cb.on_dismiss_problem)());
        }
        problem_box.append(&problem_dismiss);
        card.append(&problem_box);

        // GNOME one-time overlay fallback notice
        let gnome_notice_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        gnome_notice_box.add_css_class("freesky-notice-banner");
        gnome_notice_box.set_visible(false);
        let info_icon = gtk4::Image::from_icon_name("dialog-information-symbolic");
        info_icon.set_valign(gtk4::Align::Start);
        gnome_notice_box.append(&info_icon);
        let notice_lbl = gtk4::Label::new(Some(strings::GNOME_OVERLAY_NOTICE));
        notice_lbl.set_xalign(0.0);
        notice_lbl.set_wrap(true);
        notice_lbl.set_hexpand(true);
        notice_lbl.add_css_class("caption");
        gnome_notice_box.append(&notice_lbl);
        let notice_close = gtk4::Button::from_icon_name("window-close-symbolic");
        notice_close.add_css_class("flat");
        notice_close.add_css_class("freesky-icon-btn");
        notice_close.set_valign(gtk4::Align::Start);
        notice_close.update_property(&[gtk4::accessible::Property::Label(strings::BTN_DISMISS)]);
        {
            let cb = callbacks.clone();
            notice_close.connect_clicked(move |_| (cb.on_dismiss_gnome_notice)());
        }
        gnome_notice_box.append(&notice_close);
        card.append(&gnome_notice_box);

        // GNOME fallback note list
        let gnome_notes_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        gnome_notes_box.set_visible(false);
        card.append(&gnome_notes_box);

        // Bounded activity area (recent messages + running action; hidden when empty)
        let activity_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        activity_box.add_css_class("freesky-activity-box");

        let messages_box = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        activity_box.append(&messages_box);

        let action_strip = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        action_strip.add_css_class("freesky-action-strip");
        action_strip.set_visible(false);
        let action_icon = gtk4::Image::from_icon_name("system-run-symbolic");
        action_icon.set_pixel_size(14);
        action_strip.append(&action_icon);
        let action_label = gtk4::Label::new(None);
        action_label.set_xalign(0.0);
        action_label.set_wrap(true);
        action_label.set_hexpand(true);
        action_label.add_css_class("caption");
        action_strip.append(&action_label);
        activity_box.append(&action_strip);

        let activity_scroll = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vscrollbar_policy(gtk4::PolicyType::Automatic)
            .propagate_natural_height(true)
            .max_content_height(210)
            .child(&activity_box)
            .visible(false)
            .build();
        card.append(&activity_scroll);

        // Composer area
        let composer_wrap = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        composer_wrap.add_css_class("freesky-composer-wrap");

        let composer_frame = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        composer_frame.add_css_class("freesky-composer-frame");
        composer_frame.set_valign(gtk4::Align::Center);

        let text_view = gtk4::TextView::builder()
            .wrap_mode(gtk4::WrapMode::WordChar)
            .accepts_tab(false)
            .top_margin(5)
            .bottom_margin(5)
            .left_margin(2)
            .right_margin(2)
            .hexpand(true)
            .build();
        text_view.add_css_class("freesky-input-view");
        text_view.update_property(&[gtk4::accessible::Property::Label(strings::A11Y_INPUT_FIELD)]);

        let input_scroll = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vscrollbar_policy(gtk4::PolicyType::Automatic)
            .propagate_natural_height(true)
            .min_content_height(30)
            .max_content_height(86)
            .hexpand(true)
            .child(&text_view)
            .build();

        let placeholder_label = gtk4::Label::new(Some(strings::INPUT_PLACEHOLDER));
        placeholder_label.add_css_class("freesky-placeholder");
        placeholder_label.set_halign(gtk4::Align::Start);
        placeholder_label.set_valign(gtk4::Align::Start);
        placeholder_label.set_margin_top(5);
        placeholder_label.set_margin_start(3);
        placeholder_label.set_can_target(false);

        let input_overlay = gtk4::Overlay::new();
        input_overlay.set_hexpand(true);
        input_overlay.set_child(Some(&input_scroll));
        input_overlay.add_overlay(&placeholder_label);
        composer_frame.append(&input_overlay);

        let mic_btn = gtk4::ToggleButton::new();
        mic_btn.set_icon_name("audio-input-microphone-symbolic");
        mic_btn.add_css_class("flat");
        mic_btn.add_css_class("freesky-mic-btn");
        mic_btn.set_valign(gtk4::Align::End);
        mic_btn.set_tooltip_text(Some(strings::A11Y_MIC_START));
        mic_btn.update_property(&[gtk4::accessible::Property::Label(strings::A11Y_MIC_START)]);
        {
            let cb = callbacks.clone();
            let flag = updating_mic.clone();
            mic_btn.connect_toggled(move |btn| {
                if *flag.borrow() {
                    return;
                }
                (cb.on_toggle_mic)(btn.is_active());
            });
        }
        composer_frame.append(&mic_btn);

        let send_btn = gtk4::Button::from_icon_name("go-up-symbolic");
        send_btn.add_css_class("suggested-action");
        send_btn.add_css_class("freesky-send-btn");
        send_btn.set_valign(gtk4::Align::End);
        send_btn.set_sensitive(false);
        send_btn.set_tooltip_text(Some(strings::BTN_SEND));
        send_btn.update_property(&[gtk4::accessible::Property::Label(strings::A11Y_SEND)]);
        {
            let tv = text_view.clone();
            let cb = callbacks.clone();
            send_btn.connect_clicked(move |_| submit_buffer(&tv, &cb));
        }
        composer_frame.append(&send_btn);
        composer_wrap.append(&composer_frame);

        let mic_meter = gtk4::ProgressBar::new();
        mic_meter.add_css_class("freesky-mic-meter");
        mic_meter.set_visible(false);
        composer_wrap.append(&mic_meter);

        card.append(&composer_wrap);
        window.set_child(Some(&card));

        // Buffer changes: toggle placeholder, enable Send, persist draft in ViewState
        {
            let ph = placeholder_label.clone();
            let sb = send_btn.clone();
            let cb = callbacks.clone();
            text_view.buffer().connect_changed(move |buf| {
                let text = buf.text(&buf.start_iter(), &buf.end_iter(), false).to_string();
                ph.set_visible(text.is_empty());
                sb.set_sensitive(!text.trim().is_empty());
                (cb.on_draft_changed)(text);
            });
        }

        // Key handling on TextView: Enter sends, Shift+Enter inserts newline
        {
            let tv = text_view.clone();
            let cb = callbacks.clone();
            let key_ctrl = gtk4::EventControllerKey::new();
            key_ctrl.set_propagation_phase(gtk4::PropagationPhase::Capture);
            key_ctrl.connect_key_pressed(move |_, key, _, mods| {
                let is_enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter);
                if is_enter && !mods.contains(gdk::ModifierType::SHIFT_MASK) {
                    submit_buffer(&tv, &cb);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            text_view.add_controller(key_ctrl);
        }

        // Window-level keys: Esc minimises when idle, Ctrl+D toggles voice/typing
        {
            let cb = callbacks.clone();
            let mic = mic_btn.clone();
            let esc_flag = escape_can_minimise.clone();
            let key_ctrl = gtk4::EventControllerKey::new();
            key_ctrl.set_propagation_phase(gtk4::PropagationPhase::Capture);
            key_ctrl.connect_key_pressed(move |_, key, _, mods| {
                if key == gdk::Key::Escape && *esc_flag.borrow() {
                    (cb.on_minimise)();
                    return glib::Propagation::Stop;
                }
                let is_d = matches!(key, gdk::Key::d | gdk::Key::D);
                if is_d && mods.contains(gdk::ModifierType::CONTROL_MASK) {
                    let next = !mic.is_active();
                    (cb.on_toggle_mic)(next);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            });
            window.add_controller(key_ctrl);
        }

        // Minimising instead of destroying when closed via compositor/WM
        {
            let cb = callbacks.clone();
            window.connect_close_request(move |_| {
                (cb.on_minimise)();
                glib::Propagation::Stop
            });
        }

        // Report own geometry on map, unmap, and surface layout changes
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
            layer_shell,
            status_dot,
            status_spinner,
            status_label,
            resume_btn,
            stop_btn,
            problem_box,
            problem_label,
            problem_hint,
            gnome_notice_box,
            gnome_notes_box,
            activity_scroll,
            activity_box,
            messages_box,
            action_strip,
            action_label,
            text_view,
            placeholder_label,
            mic_btn,
            mic_meter,
            send_btn,
            updating_mic,
            escape_can_minimise,
            last_policy: RefCell::new(PanelKeyboardPolicy::OnDemand),
            callbacks,
        })
    }

    pub fn widget(&self) -> &gtk4::ApplicationWindow {
        &self.window
    }

    pub fn is_visible(&self) -> bool {
        self.window.is_visible()
    }

    /// Shows the pre-built panel instantly.
    ///
    /// When `focus_input` is true (user explicitly opened/toggled the bar),
    /// moves keyboard focus into the composer. When false, shows without
    /// stealing focus from the user's current application.
    pub fn show(&self, focus_input: bool) {
        if self.layer_shell {
            self.window.set_visible(true);
            if focus_input {
                self.text_view.grab_focus();
            }
        } else {
            self.window.set_visible(true);
            if focus_input {
                self.window.present();
                self.text_view.grab_focus();
            }
        }
    }

    /// Hides the panel without destroying it or clearing the draft text.
    pub fn hide(&self) {
        self.window.set_visible(false);
    }

    /// Reconciles all panel widgets with the latest `ViewState`.
    pub fn render(&self, state: &ViewState) {
        *self.escape_can_minimise.borrow_mut() = state.escape_should_minimise();

        // Keyboard interactivity: honour keep_focus without stealing focus from target apps.
        if self.layer_shell {
            let policy = state.panel_keyboard_policy();
            if *self.last_policy.borrow() != policy {
                *self.last_policy.borrow_mut() = policy;
                let mode = match policy {
                    PanelKeyboardPolicy::None => KeyboardMode::None,
                    PanelKeyboardPolicy::OnDemand => KeyboardMode::OnDemand,
                };
                self.window.set_keyboard_mode(mode);
            }
        }

        // Status line and visual state indicator (icon/spinner + text, never colour alone)
        let status_text = state.status_line();
        self.status_label.set_text(&status_text);
        self.status_label.set_tooltip_text(Some(&status_text));

        for cls in ["active", "warning", "listening"] {
            self.status_dot.remove_css_class(cls);
        }
        self.status_label.remove_css_class("freesky-status-idle");

        match state.session {
            SessionState::Idle => {
                self.status_spinner.set_visible(false);
                self.status_dot.set_visible(true);
                self.status_label.add_css_class("freesky-status-idle");
            }
            SessionState::Listening => {
                self.status_spinner.set_visible(false);
                self.status_dot.set_visible(true);
                self.status_dot.add_css_class("listening");
            }
            SessionState::Executing => {
                self.status_dot.set_visible(false);
                self.status_spinner.set_visible(true);
            }
            SessionState::HumanControl | SessionState::AwaitingConfirmation => {
                self.status_spinner.set_visible(false);
                self.status_dot.set_visible(true);
                self.status_dot.add_css_class("warning");
            }
        }

        // Stop is always visible and reachable while a task runs (or capture is active).
        let show_stop = state.is_task_active() || state.capturing_mic;
        self.stop_btn.set_visible(show_stop);
        self.resume_btn.set_visible(state.session == SessionState::HumanControl);

        // Microphone button and level meter
        *self.updating_mic.borrow_mut() = true;
        self.mic_btn.set_active(state.capturing_mic);
        *self.updating_mic.borrow_mut() = false;
        let mic_a11y = if state.capturing_mic { strings::A11Y_MIC_STOP } else { strings::A11Y_MIC_START };
        self.mic_btn.set_tooltip_text(Some(mic_a11y));
        self.mic_btn.update_property(&[gtk4::accessible::Property::Label(mic_a11y)]);
        self.mic_meter.set_visible(state.capturing_mic);
        if state.capturing_mic {
            self.mic_meter.set_fraction(f64::from(state.mic_level));
        }

        // Problem banner
        if let Some(problem) = &state.problem {
            self.problem_label.set_text(&problem.message);
            if let Some(hint) = &problem.hint {
                self.problem_hint.set_text(hint);
                self.problem_hint.set_visible(true);
            } else {
                self.problem_hint.set_visible(false);
            }
            self.problem_box.set_visible(true);
        } else {
            self.problem_box.set_visible(false);
        }

        // GNOME fallback notice + inline notes
        self.gnome_notice_box.set_visible(state.gnome_overlay_notice_pending);
        let fallback_notes = state.panel_fallback_notes();
        clear_box(&self.gnome_notes_box);
        for (id, text) in &fallback_notes {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
            row.add_css_class("freesky-note-row");
            let icon = gtk4::Image::from_icon_name("document-edit-symbolic");
            icon.set_valign(gtk4::Align::Start);
            row.append(&icon);
            let lbl = gtk4::Label::new(Some(text));
            lbl.set_xalign(0.0);
            lbl.set_wrap(true);
            lbl.set_hexpand(true);
            lbl.add_css_class("caption");
            row.append(&lbl);
            let close = gtk4::Button::from_icon_name("window-close-symbolic");
            close.add_css_class("flat");
            close.add_css_class("freesky-icon-btn");
            close.set_valign(gtk4::Align::Start);
            close.update_property(&[gtk4::accessible::Property::Label(strings::BTN_CLOSE_NOTE)]);
            let note_id = *id;
            let cb = self.callbacks.clone();
            close.connect_clicked(move |_| (cb.on_dismiss_note)(note_id));
            row.append(&close);
            self.gnome_notes_box.append(&row);
        }
        self.gnome_notes_box.set_visible(!fallback_notes.is_empty());

        // Recent messages (bounded to MAX_VISIBLE_MESSAGES)
        clear_box(&self.messages_box);
        for msg in &state.messages {
            let row = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
            row.add_css_class("freesky-msg-row");
            match msg.speaker {
                Speaker::User => row.add_css_class("freesky-msg-user"),
                Speaker::Agent => row.add_css_class("freesky-msg-agent"),
            }
            let speaker_lbl = gtk4::Label::new(Some(match msg.speaker {
                Speaker::User => strings::SPEAKER_USER,
                Speaker::Agent => strings::SPEAKER_AGENT,
            }));
            speaker_lbl.add_css_class("freesky-msg-speaker");
            speaker_lbl.set_xalign(0.0);
            row.append(&speaker_lbl);

            let body = gtk4::Label::new(Some(&msg.text));
            body.add_css_class("freesky-msg-text");
            body.set_xalign(0.0);
            body.set_wrap(true);
            body.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
            row.append(&body);
            self.messages_box.append(&row);
        }

        // Running action / recent outcome strip
        self.action_strip.remove_css_class("failed");
        let show_action = if let Some(action) = &state.current_action {
            match &action.outcome {
                None => {
                    self.action_label.set_text(&strings::status_working(&action.summary));
                    true
                }
                Some(ActionOutcome::Failed { message }) => {
                    self.action_strip.add_css_class("failed");
                    self.action_label.set_text(&strings::outcome_failed(message));
                    true
                }
                Some(ActionOutcome::Refused { message }) => {
                    self.action_strip.add_css_class("failed");
                    self.action_label.set_text(&strings::outcome_refused(message));
                    true
                }
                Some(ActionOutcome::Cancelled) if state.session == SessionState::Idle => {
                    self.action_label.set_text(strings::OUTCOME_CANCELLED);
                    true
                }
                Some(ActionOutcome::Done | ActionOutcome::Cancelled) => false,
            }
        } else {
            false
        };
        self.action_strip.set_visible(show_action);

        let has_activity = !state.messages.is_empty() || show_action;
        self.activity_scroll.set_visible(has_activity);
        if has_activity {
            // Keep the newest message/action visible at the bottom of the compact area.
            let scroll = self.activity_scroll.clone();
            glib::idle_add_local_once(move || {
                let adj = scroll.vadjustment();
                adj.set_value(adj.upper());
            });
        }

        // Sync placeholder/send button if draft changed externally
        let buf = self.text_view.buffer();
        let current_text = buf.text(&buf.start_iter(), &buf.end_iter(), false).to_string();
        if current_text != state.draft_text {
            buf.set_text(&state.draft_text);
        }
        self.placeholder_label.set_visible(state.draft_text.is_empty());
        self.send_btn.set_sensitive(!state.draft_text.trim().is_empty());
        let _ = &self.activity_box;
    }

    /// Best-known desktop rectangle for `Command::SetOwnWindows`.
    pub fn desktop_rect(&self) -> Option<freesky_api::Rect> {
        if !self.window.is_visible() {
            return None;
        }
        let mon = monitor_rect_for_window(&self.window)?;
        let (w, h) = window_size(&self.window).unwrap_or((f64::from(PANEL_WIDTH), 110.0));
        if self.layer_shell {
            Some(crate::state::top_right_layer_rect(
                mon,
                f64::from(PANEL_MARGIN_TOP),
                f64::from(PANEL_MARGIN_RIGHT),
                w,
                h,
            ))
        } else {
            Some(crate::state::top_right_layer_rect(mon, 24.0, 24.0, w, h))
        }
    }
}

fn submit_buffer(text_view: &gtk4::TextView, callbacks: &PanelCallbacks) {
    let buf = text_view.buffer();
    let raw = buf.text(&buf.start_iter(), &buf.end_iter(), false).to_string();
    let trimmed = raw.trim().to_string();
    if trimmed.is_empty() {
        return;
    }
    buf.set_text("");
    (callbacks.on_submit)(trimmed);
}

fn clear_box(container: &gtk4::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}
