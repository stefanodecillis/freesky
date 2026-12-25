//! The bar: one dark pill at the top of the screen, with a small label below it when there is
//! something to say. Built once at startup, so that it opens at once.

use std::{cell::Cell, rc::Rc, time::Duration};

use freesky_api::Rect;
use gtk4::{cairo, gdk, gio, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use crate::{
    state::{BarMode, CaptionKind, PanelKeyboardPolicy, ViewState},
    strings, style,
    ui::{dots::Dots, keyboard::Keyboard, monitor_rect_for_window},
};

const WIDTH: i32 = 300;
/// Around the pill, for its glow and for the small buttons at its corners.
const MARGIN: i32 = 14;
/// Where the pill ends in its usual height, counted from the top of the screen.
pub const BAR_BOTTOM: i32 = MARGIN + 40;
/// The same as in the style sheet.
const CLOSING: Duration = Duration::from_millis(180);

/// What the user does with the bar.
pub struct PanelCallbacks {
    pub on_submit: Box<dyn Fn(String)>,
    pub on_stop: Box<dyn Fn()>,
    pub on_resume: Box<dyn Fn()>,
    pub on_toggle_mic: Box<dyn Fn(bool)>,
    pub on_minimise: Box<dyn Fn()>,
    pub on_escape: Box<dyn Fn()>,
    pub on_show_answer: Box<dyn Fn()>,
    pub on_open_settings: Box<dyn Fn()>,
    pub on_open_first_run: Box<dyn Fn()>,
    pub on_quit: Box<dyn Fn()>,
    pub on_dismiss_note: Box<dyn Fn(u64)>,
    pub on_dismiss_gnome_notice: Box<dyn Fn()>,
    pub on_dismiss_problem: Box<dyn Fn()>,
    pub on_draft_changed: Box<dyn Fn(String)>,
    pub on_geometry_changed: Box<dyn Fn()>,
}

/// What the round button at the right does now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Main {
    StartMic,
    StopMic,
    Send,
    Stop,
    Resume,
}

impl Main {
    fn of(mode: BarMode, has_text: bool) -> Self {
        match mode {
            _ if has_text => Self::Send,
            BarMode::Idle => Self::StartMic,
            BarMode::Listening => Self::StopMic,
            BarMode::Working | BarMode::Asking => Self::Stop,
            BarMode::Paused => Self::Resume,
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::StartMic => "audio-input-microphone-symbolic",
            Self::StopMic | Self::Stop => "media-playback-stop-symbolic",
            Self::Send => "go-up-symbolic",
            Self::Resume => "media-playback-start-symbolic",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::StartMic => strings::A11Y_MIC_START,
            Self::StopMic => strings::A11Y_MIC_STOP,
            Self::Send => strings::A11Y_SEND,
            Self::Stop => strings::A11Y_STOP,
            Self::Resume => strings::A11Y_RESUME,
        }
    }
}

const ALL: [Main; 5] = [Main::StartMic, Main::StopMic, Main::Send, Main::Stop, Main::Resume];

pub struct PanelWindow {
    window: gtk4::ApplicationWindow,
    keyboard: Rc<Keyboard>,
    layer_shell: bool,
    /// Hidden means closed for everybody else, even while the pill still fades.
    open: Rc<Cell<bool>>,
    /// The pill with its corners. The class `closed` moves both.
    top: gtk4::Overlay,
    pill: gtk4::Box,
    live_dot: gtk4::Box,
    text_view: gtk4::TextView,
    hint: gtk4::Label,
    dots: Dots,
    stop: gtk4::Button,
    main: gtk4::Button,
    icons: gtk4::Stack,
    action: Rc<Cell<Main>>,
    corners: [gtk4::Widget; 2],
    caption: gtk4::Revealer,
    caption_box: gtk4::Box,
    caption_text: gtk4::Label,
    caption_detail: gtk4::Label,
    caption_close: gtk4::Button,
    gnome_notice: gtk4::Box,
    gnome_notes: gtk4::Box,
    show_answer: gio::SimpleAction,
    mode: Rc<Cell<BarMode>>,
    escape_can_minimise: Rc<Cell<bool>>,
    last_policy: Rc<Cell<PanelKeyboardPolicy>>,
    callbacks: Rc<PanelCallbacks>,
}

impl PanelWindow {
    pub fn new(app: &libadwaita::Application, layer_shell: bool, callbacks: PanelCallbacks) -> Rc<Self> {
        let callbacks = Rc::new(callbacks);
        let escape_can_minimise = Rc::new(Cell::new(true));
        let last_policy = Rc::new(Cell::new(PanelKeyboardPolicy::OnDemand));
        let mode = Rc::new(Cell::new(BarMode::Idle));
        let action = Rc::new(Cell::new(Main::StartMic));

        let window = gtk4::ApplicationWindow::builder()
            .application(app)
            .title(strings::APP_NAME)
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
            // Start non-interactive so mapping the bar never steals focus on Sway or KWin.
            window.set_keyboard_mode(KeyboardMode::None);
            window.set_exclusive_zone(0);
        }
        let keyboard = Keyboard::new(&window);

        let pill = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
        pill.add_css_class("bar");
        pill.set_halign(gtk4::Align::Center);

        // Lit whenever the screen or the microphone is being recorded.
        let live_dot =
            gtk4::Box::builder().accessible_role(gtk4::AccessibleRole::Img).valign(gtk4::Align::Center).build();
        live_dot.add_css_class("bar-live");
        live_dot.set_visible(false);
        pill.append(&live_dot);

        let text_view = gtk4::TextView::builder()
            .wrap_mode(gtk4::WrapMode::WordChar)
            .accepts_tab(false)
            .top_margin(4)
            .bottom_margin(4)
            .hexpand(true)
            .build();
        text_view.add_css_class("bar-input");
        text_view.update_property(&[gtk4::accessible::Property::Label(strings::A11Y_INPUT_FIELD)]);
        let scroll = gtk4::ScrolledWindow::builder()
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .vscrollbar_policy(gtk4::PolicyType::Automatic)
            .propagate_natural_height(true)
            .min_content_height(26)
            .max_content_height(90)
            .hexpand(true)
            .valign(gtk4::Align::Center)
            .child(&text_view)
            .build();
        scroll.add_css_class("bar-scroll");
        let hint = gtk4::Label::new(Some(strings::HINT_IDLE));
        hint.add_css_class("bar-hint");
        hint.set_xalign(0.0);
        hint.set_halign(gtk4::Align::Fill);
        hint.set_valign(gtk4::Align::Center);
        hint.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        hint.set_can_target(false);
        let input = gtk4::Overlay::new();
        input.set_hexpand(true);
        input.set_valign(gtk4::Align::Center);
        input.set_child(Some(&scroll));
        input.add_overlay(&hint);
        pill.append(&input);

        let dots = Dots::new();
        pill.append(dots.widget());

        // Beside "Resume" only. Everywhere else the round button stops.
        let stop = gtk4::Button::from_icon_name("media-playback-stop-symbolic");
        stop.add_css_class("bar-button");
        stop.set_valign(gtk4::Align::Center);
        stop.set_visible(false);
        stop.set_tooltip_text(Some(strings::A11Y_STOP));
        stop.update_property(&[gtk4::accessible::Property::Label(strings::A11Y_STOP)]);
        stop.connect_clicked({
            let cb = callbacks.clone();
            move |_| (cb.on_stop)()
        });
        pill.append(&stop);

        let icons = gtk4::Stack::builder()
            .transition_type(gtk4::StackTransitionType::Crossfade)
            .transition_duration(140)
            .build();
        for each in ALL {
            icons.add_named(&gtk4::Image::from_icon_name(each.icon()), Some(each.label()));
        }
        let main = gtk4::Button::builder().child(&icons).valign(gtk4::Align::Center).build();
        main.add_css_class("bar-button");
        main.connect_clicked({
            let (cb, action, text_view) = (callbacks.clone(), action.clone(), text_view.clone());
            move |_| match action.get() {
                Main::StartMic => (cb.on_toggle_mic)(true),
                Main::StopMic => (cb.on_toggle_mic)(false),
                Main::Send => submit(&text_view, &cb),
                Main::Stop => (cb.on_stop)(),
                Main::Resume => (cb.on_resume)(),
            }
        });
        pill.append(&main);

        // Two small buttons at the corners, for whoever reaches for the bar.
        let corner = |button: &gtk4::Widget, side: gtk4::Align, label: &str| {
            button.add_css_class("bar-corner");
            button.set_halign(side);
            button.set_valign(gtk4::Align::Start);
            button.set_tooltip_text(Some(label));
            button.update_property(&[gtk4::accessible::Property::Label(label)]);
        };
        let close = gtk4::Button::from_icon_name("window-close-symbolic");
        corner(close.upcast_ref(), gtk4::Align::Start, strings::A11Y_MINIMISE);
        close.connect_clicked({
            let cb = callbacks.clone();
            move |_| (cb.on_minimise)()
        });
        let entries = gio::Menu::new();
        let menu = gtk4::MenuButton::builder().icon_name("view-more-symbolic").menu_model(&entries).build();
        corner(menu.upcast_ref(), gtk4::Align::End, strings::A11Y_MENU);
        let entry = |name: &str, label: &str, run: fn(&PanelCallbacks)| {
            let action = gio::SimpleAction::new(name, None);
            let cb = callbacks.clone();
            action.connect_activate(move |_, _| run(&cb));
            window.add_action(&action);
            entries.append(Some(label), Some(&format!("win.{name}")));
            action
        };
        let show_answer = entry("show-answer", strings::MENU_LAST_ANSWER, |cb| (cb.on_show_answer)());
        show_answer.set_enabled(false);
        entry("open-settings", strings::MENU_SETTINGS, |cb| (cb.on_open_settings)());
        entry("open-first-run", strings::MENU_FIRST_RUN, |cb| (cb.on_open_first_run)());
        entry("quit-app", strings::MENU_QUIT, |cb| (cb.on_quit)());

        let handle = gtk4::WindowHandle::new();
        handle.set_child(Some(&pill));
        handle.set_margin_top(MARGIN - 4);
        let top = gtk4::Overlay::new();
        top.set_child(Some(&handle));
        top.set_width_request(WIDTH + 16);
        top.set_halign(gtk4::Align::Center);
        top.add_css_class("bar-top");
        top.add_css_class("closed");
        top.add_overlay(&close);
        top.add_overlay(&menu);

        let caption_text = label("bar-caption-text");
        let caption_detail = label("bar-caption-detail");
        let words = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        words.set_hexpand(true);
        words.append(&caption_text);
        words.append(&caption_detail);
        let caption_close = gtk4::Button::from_icon_name("window-close-symbolic");
        caption_close.add_css_class("bar-caption-close");
        caption_close.set_valign(gtk4::Align::Start);
        caption_close.update_property(&[gtk4::accessible::Property::Label(strings::BTN_DISMISS)]);
        caption_close.connect_clicked({
            let cb = callbacks.clone();
            move |_| (cb.on_dismiss_problem)()
        });
        let caption_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        caption_box.add_css_class("bar-caption");
        caption_box.set_halign(gtk4::Align::Center);
        caption_box.append(&words);
        caption_box.append(&caption_close);
        let caption = gtk4::Revealer::builder()
            .transition_type(gtk4::RevealerTransitionType::Crossfade)
            .transition_duration(180)
            .child(&caption_box)
            .build();

        // GNOME shows no drawings of other programs, so what they would say is said here.
        let gnome_notice = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        gnome_notice.append(&note(strings::GNOME_OVERLAY_NOTICE, strings::BTN_DISMISS, {
            let cb = callbacks.clone();
            move || (cb.on_dismiss_gnome_notice)()
        }));
        gnome_notice.set_visible(false);
        let gnome_notes = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        gnome_notes.set_visible(false);

        let column = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        column.set_width_request(WIDTH + 2 * MARGIN + 20);
        column.append(&top);
        column.append(&caption);
        column.append(&gnome_notice);
        column.append(&gnome_notes);
        window.set_child(Some(&column));

        let motion = gtk4::EventControllerMotion::new();
        if layer_shell {
            let (window, policy) = (window.clone(), last_policy.clone());
            motion.connect_motion(move |_, _, _| {
                if window.keyboard_mode() == KeyboardMode::None && policy.get() == PanelKeyboardPolicy::OnDemand {
                    window.set_keyboard_mode(KeyboardMode::OnDemand);
                }
            });
        }
        column.add_controller(motion);

        let panel = Rc::new(Self {
            window,
            keyboard,
            layer_shell,
            open: Rc::default(),
            top,
            pill,
            live_dot,
            text_view,
            hint,
            dots,
            stop,
            main,
            icons,
            action,
            corners: [close.upcast(), menu.upcast()],
            caption,
            caption_box,
            caption_text,
            caption_detail,
            caption_close,
            gnome_notice,
            gnome_notes,
            show_answer,
            mode,
            escape_can_minimise,
            last_policy,
            callbacks,
        });
        panel.listen();
        panel
    }

    fn listen(self: &Rc<Self>) {
        self.text_view.buffer().connect_changed({
            let this = Rc::downgrade(self);
            move |buffer| {
                let Some(this) = this.upgrade() else { return };
                let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string();
                this.show_action(!text.trim().is_empty());
                this.hint.set_visible(text.is_empty());
                (this.callbacks.on_draft_changed)(text);
            }
        });

        // Enter sends, Shift+Enter begins a new line.
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let (text_view, cb) = (self.text_view.clone(), self.callbacks.clone());
            move |_, key, _, modifiers| {
                let is_enter = matches!(key, gdk::Key::Return | gdk::Key::KP_Enter);
                if is_enter && !modifiers.contains(gdk::ModifierType::SHIFT_MASK) {
                    submit(&text_view, &cb);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        });
        self.text_view.add_controller(keys);

        // Escape puts the bar away while nothing runs, Ctrl+D turns the microphone on and off.
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let (cb, escapes, mode) = (self.callbacks.clone(), self.escape_can_minimise.clone(), self.mode.clone());
            move |_, key, _, modifiers| {
                if key == gdk::Key::Escape && escapes.get() {
                    (cb.on_escape)();
                    return glib::Propagation::Stop;
                }
                let is_d = matches!(key, gdk::Key::d | gdk::Key::D);
                if is_d && modifiers.contains(gdk::ModifierType::CONTROL_MASK) {
                    (cb.on_toggle_mic)(mode.get() != BarMode::Listening);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        });
        self.window.add_controller(keys);

        // Closed by the compositor is put away, too.
        self.window.connect_close_request({
            let cb = self.callbacks.clone();
            move |_| {
                (cb.on_minimise)();
                glib::Propagation::Stop
            }
        });
        self.window.connect_map({
            let this = Rc::downgrade(self);
            move |window| {
                let Some(surface) = window.surface() else { return };
                let layout = this.clone();
                surface.connect_layout(move |surface, _, _| {
                    let Some(this) = layout.upgrade() else { return };
                    // Beside the pill a click is for what is behind it.
                    let region = cairo::Region::create();
                    for part in this.parts() {
                        let (x, y) = (part.x.floor() as i32, part.y.floor() as i32);
                        let area = cairo::RectangleInt::new(x, y, part.w.ceil() as i32, part.h.ceil() as i32);
                        let _ = region.union_rectangle(&area);
                    }
                    surface.set_input_region(Some(&region));
                    (this.callbacks.on_geometry_changed)();
                });
                if let Some(this) = this.upgrade() {
                    (this.callbacks.on_geometry_changed)();
                }
            }
        });
        self.window.connect_unmap({
            let cb = self.callbacks.clone();
            move |_| (cb.on_geometry_changed)()
        });
    }

    /// What there is to click, in the coordinates of the window.
    fn parts(&self) -> Vec<Rect> {
        let widgets: [&gtk4::Widget; 6] = [
            self.pill.upcast_ref(),
            &self.corners[0],
            &self.corners[1],
            self.caption_box.upcast_ref(),
            self.gnome_notice.upcast_ref(),
            self.gnome_notes.upcast_ref(),
        ];
        let shown = |widget: &&gtk4::Widget| {
            widget.is_mapped()
                && (self.caption.reveals_child() || *widget != self.caption_box.upcast_ref::<gtk4::Widget>())
        };
        let place = |widget: &gtk4::Widget| widget.compute_bounds(&self.window);
        let rect = |b: gtk4::graphene::Rect| {
            Rect::new(f64::from(b.x()), f64::from(b.y()), f64::from(b.width()), f64::from(b.height()))
        };
        widgets.into_iter().filter(shown).filter_map(place).map(rect).collect()
    }

    pub fn is_visible(&self) -> bool {
        self.open.get()
    }

    /// `focus_input`: the user has asked for the bar and wants to type. Otherwise the keyboard
    /// stays where it is.
    pub fn show(&self, focus_input: bool) {
        if self.layer_shell {
            if focus_input && self.last_policy.get() == PanelKeyboardPolicy::OnDemand {
                self.keyboard.hold();
            } else {
                self.keyboard.release();
            }
        }
        self.open.set(true);
        self.window.set_visible(true);
        if focus_input {
            if !self.layer_shell {
                self.window.present();
            }
            self.text_view.grab_focus();
        }
        // The style moves it from closed to open, which it can only do once it is there.
        let (top, open) = (self.top.clone(), self.open.clone());
        glib::timeout_add_local_once(Duration::from_millis(16), move || {
            if open.get() {
                top.remove_css_class("closed");
            }
        });
    }

    /// Without clearing what has been typed.
    pub fn hide(&self) {
        self.let_go_of_keyboard();
        if !self.open.replace(false) {
            return;
        }
        self.top.add_css_class("closed");
        self.caption.set_reveal_child(false);
        let (window, open) = (self.window.clone(), self.open.clone());
        let after = if style::animations_enabled() { CLOSING } else { Duration::ZERO };
        glib::timeout_add_local_once(after, move || {
            if !open.get() {
                window.set_visible(false);
            }
        });
    }

    /// Gives the keyboard back to the window behind, for instance because the user has sent something.
    pub fn let_go_of_keyboard(&self) {
        if self.layer_shell {
            self.keyboard.release();
        }
    }

    pub fn render(&self, state: &ViewState) {
        self.escape_can_minimise.set(state.escape_should_minimise());
        // Honour keep_focus without taking the keyboard from the application the agent works in.
        let policy = state.panel_keyboard_policy();
        if self.layer_shell && self.last_policy.replace(policy) != policy && policy == PanelKeyboardPolicy::None {
            self.keyboard.release();
        }

        let bar = state.bar();
        self.mode.set(bar.mode);
        for (class, mode) in [
            ("listening", BarMode::Listening),
            ("working", BarMode::Working),
            ("paused", BarMode::Paused),
            ("asking", BarMode::Asking),
        ] {
            set_class(&self.pill, class, mode == bar.mode);
        }
        self.dots.show(bar.mode, state.mic_level);
        if self.hint.text() != bar.hint {
            self.hint.set_text(&bar.hint);
            self.hint.set_tooltip_text(Some(&bar.hint));
            // The same movement under two names: a name that stays starts nothing.
            let odd = !self.hint.has_css_class("new-a");
            set_class(&self.hint, "new-a", odd);
            set_class(&self.hint, "new-b", !odd);
        }
        // It keeps its place during a task, or the text would jump with every picture.
        self.live_dot.set_visible(state.is_capturing() || state.is_task_active());
        set_class(&self.live_dot, "lit", state.is_capturing());
        let recorded = state.capture_indicator_label();
        self.live_dot.set_tooltip_text(Some(recorded));
        self.live_dot.update_property(&[gtk4::accessible::Property::Label(recorded)]);
        self.stop.set_visible(bar.mode == BarMode::Paused);
        self.show_answer.set_enabled(state.last_answer.is_some());

        if let Some(caption) = &bar.caption {
            self.caption_text.set_text(&caption.text);
            self.caption_detail.set_text(caption.detail.as_deref().unwrap_or_default());
            self.caption_detail.set_visible(caption.detail.is_some());
            // One line is enough to see that it was understood.
            let is_request = caption.kind == CaptionKind::Request;
            self.caption_text.set_lines(if is_request { 1 } else { 5 });
            set_class(&self.caption_box, "request", is_request);
            set_class(&self.caption_box, "problem", caption.kind == CaptionKind::Problem);
            self.caption_close.set_visible(state.problem.is_some());
        }
        self.caption.set_reveal_child(bar.caption.is_some() && self.open.get());

        self.gnome_notice.set_visible(state.gnome_overlay_notice_pending);
        while let Some(child) = self.gnome_notes.first_child() {
            self.gnome_notes.remove(&child);
        }
        let notes = state.panel_fallback_notes();
        for (id, text) in &notes {
            let (id, cb) = (*id, self.callbacks.clone());
            self.gnome_notes.append(&note(text, strings::BTN_CLOSE_NOTE, move || (cb.on_dismiss_note)(id)));
        }
        self.gnome_notes.set_visible(!notes.is_empty());

        let buffer = self.text_view.buffer();
        if buffer.text(&buffer.start_iter(), &buffer.end_iter(), false) != state.draft_text {
            buffer.set_text(&state.draft_text);
        }
        self.hint.set_visible(state.draft_text.is_empty());
        self.show_action(!state.draft_text.trim().is_empty());
    }

    fn show_action(&self, has_text: bool) {
        let action = Main::of(self.mode.get(), has_text);
        self.action.set(action);
        self.icons.set_visible_child_name(action.label());
        set_class(&self.main, "filled", action != Main::StartMic);
        self.main.set_tooltip_text(Some(action.label()));
        self.main.update_property(&[gtk4::accessible::Property::Label(action.label())]);
    }

    pub fn monitor(&self) -> Option<gdk::Monitor> {
        gdk::Display::default()?.monitor_at_surface(&self.window.surface()?)
    }

    /// Where the agent must not click: the pill and what is below it, without the room around.
    pub fn desktop_rect(&self) -> Option<Rect> {
        // Wayland does not tell a window where it is, and a guess would protect the wrong place.
        if !self.open.get() || !self.layer_shell {
            return None;
        }
        let monitor = monitor_rect_for_window(&self.window)?;
        let left = monitor.x + (monitor.w - f64::from(self.window.width())) / 2.0;
        let parts = self.parts();
        let edge = |of: fn(&Rect) -> f64, pick: fn(f64, f64) -> f64| parts.iter().map(of).reduce(pick);
        let (x, y) = (edge(|r| r.x, f64::min)?, edge(|r| r.y, f64::min)?);
        let (right, bottom) = (edge(|r| r.x + r.w, f64::max)?, edge(|r| r.y + r.h, f64::max)?);
        Some(Rect::new(left + x, monitor.y + y, right - x, bottom - y))
    }
}

fn set_class(widget: &impl IsA<gtk4::Widget>, class: &str, on: bool) {
    if on { widget.add_css_class(class) } else { widget.remove_css_class(class) }
}

fn label(class: &str) -> gtk4::Label {
    let label = gtk4::Label::new(None);
    label.add_css_class(class);
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
    label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    label.set_lines(5);
    label.set_max_width_chars(42);
    label
}

fn note(text: &str, close_label: &str, on_close: impl Fn() + 'static) -> gtk4::Box {
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    row.add_css_class("bar-caption");
    let words = label("bar-caption-text");
    words.set_text(text);
    words.set_hexpand(true);
    row.append(&words);
    let close = gtk4::Button::from_icon_name("window-close-symbolic");
    close.add_css_class("bar-caption-close");
    close.set_valign(gtk4::Align::Start);
    close.update_property(&[gtk4::accessible::Property::Label(close_label)]);
    close.connect_clicked(move |_| on_close());
    row.append(&close);
    row
}

fn submit(text_view: &gtk4::TextView, callbacks: &PanelCallbacks) {
    let buffer = text_view.buffer();
    let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).trim().to_string();
    if !text.is_empty() {
        buffer.set_text("");
        (callbacks.on_submit)(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_task_can_always_be_stopped_with_the_round_button() {
        assert_eq!(Main::of(BarMode::Working, false), Main::Stop);
        assert_eq!(Main::of(BarMode::Asking, false), Main::Stop);
        // Beside this one there is a button of its own for stopping.
        assert_eq!(Main::of(BarMode::Paused, false), Main::Resume);
        assert_eq!(Main::of(BarMode::Listening, false), Main::StopMic);
        assert_eq!(Main::of(BarMode::Working, true), Main::Send, "a correction");
    }
}
