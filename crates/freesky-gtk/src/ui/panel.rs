//! The bar: one dark pill at the top of the screen, with a small label below it when there is
//! something to say. Built once at startup, so that it opens at once.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use freesky_api::{Rect, config::WorkingAnimation};
use gtk4::{cairo, gdk, gio, glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use crate::{
    state::{BarMode, CaptionKind, PanelKeyboardPolicy, ViewState},
    strings, style,
    ui::{
        canvas::Part,
        keyboard::Keyboard,
        meter::Meter,
        monitor_rect_for_window,
        motion::{Motion, SIDE},
        updates::UpdateChoice,
    },
};

const WIDTH: i32 = 300;
/// Around the pill, for its shadow and for the small button at its corner.
const MARGIN: i32 = 14;
/// So far down goes the bar during a task, to make room for the animation above it. The same as in the
/// style sheet. The animation reaches a little over the upper edge of the pill.
const LIFT: i32 = 40;
/// So far down the animation begins, or the cloud, which has the most room below it, would hover above the pill.
const DROP: i32 = 2;
/// Where the pill ends during a task in its usual height, counted from the top of the screen.
pub const BAR_BOTTOM: i32 = MARGIN + LIFT + 40;
/// Longer than it takes to cross the small bar on the way to a button.
const RESTING: Duration = Duration::from_millis(220);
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
    pub on_copy_answer: Box<dyn Fn()>,
    /// Gives an answer on the screen the keyboard.
    pub on_read_answer: Box<dyn Fn()>,
    pub on_open_settings: Box<dyn Fn()>,
    pub on_open_first_run: Box<dyn Fn()>,
    pub on_update: Rc<dyn Fn(UpdateChoice)>,
    pub on_quit: Box<dyn Fn()>,
    pub on_dismiss_note: Box<dyn Fn(u64)>,
    pub on_dismiss_gnome_notice: Box<dyn Fn()>,
    pub on_dismiss_problem: Box<dyn Fn()>,
    /// This computer is to listen.
    pub on_listen_here: Box<dyn Fn()>,
    pub on_draft_changed: Box<dyn Fn(String)>,
    pub on_geometry_changed: Box<dyn Fn()>,
}

/// What the round button at the right does now. The microphone has a button of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Main {
    Send,
    Stop,
    Resume,
}

impl Main {
    fn of(mode: BarMode, has_text: bool) -> Option<Self> {
        match mode {
            // Enter sends a correction. A button for it would take the place of the one that stops.
            BarMode::Working | BarMode::Asking => Some(Self::Stop),
            _ if has_text => Some(Self::Send),
            BarMode::Idle | BarMode::Listening => None,
            BarMode::Paused => Some(Self::Resume),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Stop => "media-playback-stop-symbolic",
            Self::Send => "go-up-symbolic",
            Self::Resume => "media-playback-start-symbolic",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Send => strings::A11Y_SEND,
            Self::Stop => strings::A11Y_STOP,
            Self::Resume => strings::A11Y_RESUME,
        }
    }
}

const ALL: [Main; 3] = [Main::Send, Main::Stop, Main::Resume];
const MIC_ON: &str = "microphone-sensitivity-high-symbolic";
const MIC_OFF: &str = "microphone-sensitivity-muted-symbolic";

pub struct PanelWindow {
    window: gtk4::ApplicationWindow,
    keyboard: Rc<Keyboard>,
    layer_shell: bool,
    /// Hidden means closed for everybody else, even while the pill still fades.
    open: Rc<Cell<bool>>,
    /// The pill with its corner. The class `closed` moves both.
    top: gtk4::Overlay,
    pill: gtk4::Box,
    text_view: gtk4::TextView,
    hint: gtk4::Label,
    scroll: gtk4::ScrolledWindow,
    /// The text field with the hint over it.
    input: gtk4::Overlay,
    /// The pill and what is below it. The class `lifted` moves it down.
    body: gtk4::Box,
    motion: Rc<Motion>,
    /// The pointer rests on the words of the small bar, or did, and is still at the bar.
    opened: Rc<Cell<bool>>,
    hint_text: Cell<&'static str>,
    status: RefCell<String>,
    /// Whether the user is heard, and heard out. There while the microphone is on.
    meter: Rc<Meter>,
    /// The button beside the microphone stops. This is how a correction is sent.
    returns: gtk4::Label,
    /// Mutes and unmutes, whatever else is going on. Never filled like the main button: nobody has to
    /// press it to talk.
    mic: gtk4::Button,
    listening: Rc<Cell<bool>>,
    main: gtk4::Button,
    icons: gtk4::Stack,
    action: Rc<Cell<Option<Main>>>,
    corner: gtk4::Button,
    caption: gtk4::Revealer,
    caption_box: gtk4::Box,
    caption_text: gtk4::Label,
    caption_detail: gtk4::Label,
    caption_button: gtk4::Button,
    caption_subject: RefCell<String>,
    gnome_notice: gtk4::Box,
    gnome_notes: gtk4::Box,
    noted: RefCell<Vec<(u64, String)>>,
    about_answer: [gio::SimpleAction; 2],
    /// The entry about a version that waits, or nothing.
    ready: gio::Menu,
    look_for_updates: gio::SimpleAction,
    last_task: gio::Menu,
    last_task_shown: RefCell<Option<Vec<String>>>,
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
        let action = Rc::new(Cell::new(None));
        let listening = Rc::new(Cell::new(false));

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
        // With the text field away, the words alone say how wide it is.
        input.set_measure_overlay(&hint, true);
        pill.append(&input);

        let meter = Meter::new();
        pill.append(meter.widget());
        let returns = gtk4::Label::new(Some("↩"));
        returns.add_css_class("bar-returns");
        returns.set_valign(gtk4::Align::Center);
        returns.set_tooltip_text(Some(strings::RETURN_SENDS));
        returns.update_property(&[gtk4::accessible::Property::Label(strings::RETURN_SENDS)]);
        returns.set_visible(false);
        pill.append(&returns);

        let mic = gtk4::Button::from_icon_name(MIC_OFF);
        mic.add_css_class("bar-button");
        mic.set_valign(gtk4::Align::Center);
        mic.connect_clicked({
            let (cb, listening) = (callbacks.clone(), listening.clone());
            move |_| (cb.on_toggle_mic)(!listening.get())
        });
        pill.append(&mic);

        let icons = gtk4::Stack::builder()
            .transition_type(gtk4::StackTransitionType::Crossfade)
            .transition_duration(140)
            .build();
        for each in ALL {
            icons.add_named(&gtk4::Image::from_icon_name(each.icon()), Some(each.label()));
        }
        let main = gtk4::Button::builder().child(&icons).valign(gtk4::Align::Center).build();
        main.add_css_class("bar-button");
        main.add_css_class("filled");
        main.set_visible(false);
        main.connect_clicked({
            let (cb, action, text_view) = (callbacks.clone(), action.clone(), text_view.clone());
            move |_| match action.get() {
                Some(Main::Send) => submit(&text_view, &cb),
                Some(Main::Stop) => (cb.on_stop)(),
                Some(Main::Resume) => (cb.on_resume)(),
                None => {}
            }
        });
        pill.append(&main);

        // For whoever reaches for the bar.
        let close = gtk4::Button::from_icon_name("window-close-symbolic");
        close.add_css_class("bar-corner");
        close.set_halign(gtk4::Align::Start);
        close.set_valign(gtk4::Align::Start);
        close.set_tooltip_text(Some(strings::A11Y_MINIMISE));
        close.update_property(&[gtk4::accessible::Property::Label(strings::A11Y_MINIMISE)]);
        close.connect_clicked({
            let cb = callbacks.clone();
            move |_| (cb.on_minimise)()
        });
        // The options are in the tray. Not every desktop has one, so a right click offers them too.
        let entries = gio::Menu::new();
        let entry = |name: &str, label: &str, run: fn(&PanelCallbacks)| {
            let action = gio::SimpleAction::new(name, None);
            let cb = callbacks.clone();
            action.connect_activate(move |_, _| run(&cb));
            window.add_action(&action);
            entries.append(Some(label), Some(&format!("win.{name}")));
            action
        };
        // Above everything else, once there is one.
        let ready = gio::Menu::new();
        let restart = gio::SimpleAction::new("restart-to-update", None);
        restart.connect_activate({
            let cb = callbacks.clone();
            move |_, _| (cb.on_update)(UpdateChoice::Restart)
        });
        window.add_action(&restart);
        let show_answer = entry("show-answer", strings::MENU_LAST_ANSWER, |cb| (cb.on_show_answer)());
        let copy_answer = entry("copy-answer", strings::MENU_COPY_ANSWER, |cb| (cb.on_copy_answer)());
        [&show_answer, &copy_answer].iter().for_each(|entry| entry.set_enabled(false));
        // GNOME has no tray to look it up in.
        let last_task = gio::Menu::new();
        entries.append_section(None, &last_task);
        entry("open-settings", strings::MENU_SETTINGS, |cb| (cb.on_open_settings)());
        entry("open-first-run", strings::MENU_FIRST_RUN, |cb| (cb.on_open_first_run)());
        let look_for_updates = gio::SimpleAction::new("look-for-updates", None);
        look_for_updates.connect_activate({
            let cb = callbacks.clone();
            move |_, _| (cb.on_update)(UpdateChoice::Look)
        });
        window.add_action(&look_for_updates);
        let look = gio::MenuItem::new(Some(strings::MENU_CHECK_UPDATES), Some("win.look-for-updates"));
        look.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        entries.append_item(&look);
        entry("quit-app", strings::MENU_QUIT, |cb| (cb.on_quit)());
        let menu = gio::Menu::new();
        menu.append_section(None, &ready);
        menu.append_section(None, &entries);
        text_view.set_extra_menu(Some(&menu));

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

        let caption_text = label("bar-caption-text");
        caption_text.set_lines(8);
        let caption_detail = label("bar-caption-detail");
        let words = gtk4::Box::new(gtk4::Orientation::Vertical, 2);
        words.set_hexpand(true);
        words.append(&caption_text);
        words.append(&caption_detail);
        let caption_button = gtk4::Button::new();
        caption_button.add_css_class("bar-caption-button");
        caption_button.set_valign(gtk4::Align::Center);
        caption_button.connect_clicked({
            let cb = callbacks.clone();
            move |_| (cb.on_listen_here)()
        });
        let caption_close = gtk4::Button::from_icon_name("window-close-symbolic");
        caption_close.add_css_class("bar-caption-close");
        caption_close.set_valign(gtk4::Align::Start);
        caption_close.set_tooltip_text(Some(strings::BTN_DISMISS));
        caption_close.update_property(&[gtk4::accessible::Property::Label(strings::BTN_DISMISS)]);
        caption_close.connect_clicked({
            let cb = callbacks.clone();
            move |_| (cb.on_dismiss_problem)()
        });
        let caption_box = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
        caption_box.add_css_class("bar-caption");
        caption_box.set_halign(gtk4::Align::Center);
        caption_box.append(&words);
        caption_box.append(&caption_button);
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

        let body = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        body.add_css_class("bar-body");
        body.append(&top);
        body.append(&caption);
        body.append(&gnome_notice);
        body.append(&gnome_notes);
        // The window always has the room for the animation, so that it never changes its size for it.
        body.set_margin_bottom(LIFT);
        let motion = Motion::new(WorkingAnimation::default());
        motion.widget().set_margin_top(DROP);
        let column = gtk4::Overlay::new();
        column.set_width_request(WIDTH + 2 * MARGIN + 20);
        column.set_height_request(SIDE);
        column.set_child(Some(&body));
        column.add_overlay(motion.widget());
        window.set_child(Some(&column));

        let pointer = gtk4::EventControllerMotion::new();
        if layer_shell {
            let (window, policy) = (window.clone(), last_policy.clone());
            pointer.connect_motion(move |_, _, _| {
                if window.keyboard_mode() == KeyboardMode::None && policy.get() == PanelKeyboardPolicy::OnDemand {
                    window.set_keyboard_mode(KeyboardMode::OnDemand);
                }
            });
        }
        column.add_controller(pointer);

        let panel = Rc::new(Self {
            window,
            keyboard,
            layer_shell,
            open: Rc::default(),
            top,
            pill,
            text_view,
            hint,
            scroll,
            input,
            body,
            motion,
            opened: Rc::default(),
            hint_text: Cell::new(strings::HINT_IDLE),
            status: RefCell::new(strings::STATUS_WORKING.into()),
            meter,
            returns,
            mic,
            listening,
            main,
            icons,
            action,
            corner: close,
            caption,
            caption_box,
            caption_text,
            caption_detail,
            caption_button,
            caption_subject: RefCell::default(),
            gnome_notice,
            gnome_notes,
            noted: RefCell::default(),
            about_answer: [show_answer, copy_answer],
            ready,
            look_for_updates,
            last_task,
            last_task_shown: RefCell::default(),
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
                (this.callbacks.on_draft_changed)(text);
                this.arrange();
            }
        });

        // Enter sends, Shift+Enter begins a new line.
        let keys = gtk4::EventControllerKey::new();
        keys.set_propagation_phase(gtk4::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let (text_view, cb) = (self.text_view.clone(), self.callbacks.clone());
            move |keys, key, _, modifiers| {
                // It may accept what an input method proposes, for instance for Japanese.
                if keys.current_event().is_some_and(|event| text_view.im_context_filter_keypress(&event)) {
                    return glib::Propagation::Stop;
                }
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
            let (cb, escapes) = (self.callbacks.clone(), self.escape_can_minimise.clone());
            let listening = self.listening.clone();
            move |_, key, _, modifiers| {
                if key == gdk::Key::Escape && escapes.get() {
                    (cb.on_escape)();
                    return glib::Propagation::Stop;
                }
                if key == gdk::Key::F6 {
                    (cb.on_read_answer)();
                    return glib::Propagation::Stop;
                }
                let is_d = matches!(key, gdk::Key::d | gdk::Key::D);
                if is_d && modifiers.contains(gdk::ModifierType::CONTROL_MASK) {
                    (cb.on_toggle_mic)(!listening.get());
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        });
        self.window.add_controller(keys);

        // Whoever rests on the words of the small pill finds the whole bar. Not whoever is on the way to
        // its buttons, which would move away from under the pointer.
        let words = gtk4::EventControllerMotion::new();
        words.connect_enter({
            let this = Rc::downgrade(self);
            move |words, _, _| {
                let (this, words) = (this.clone(), words.clone());
                glib::timeout_add_local_once(RESTING, move || {
                    let Some(this) = this.upgrade().filter(|_| words.contains_pointer()) else { return };
                    this.opened.set(true);
                    this.arrange();
                });
            }
        });
        self.input.add_controller(words);
        let pointer = gtk4::EventControllerMotion::new();
        pointer.connect_leave({
            let this = Rc::downgrade(self);
            move |_| {
                let Some(this) = this.upgrade() else { return };
                this.opened.set(false);
                this.arrange();
            }
        });
        self.top.add_controller(pointer);

        // The agent opens files by their path.
        let files = gtk4::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        files.connect_drop({
            let buffer = self.text_view.buffer();
            move |_, dropped, _, _| {
                let Ok(files) = dropped.get::<gdk::FileList>() else { return false };
                let paths: Vec<_> = files.files().iter().filter_map(|file| file.path()).collect();
                let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
                buffer.set_text(&strings::with_files(&text, &paths));
                !paths.is_empty()
            }
        });
        self.pill.add_controller(files);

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

    /// The same for whoever lies over the bar, counted from its middle.
    pub fn outline(&self) -> Vec<Part> {
        // Elsewhere nobody knows where it is.
        if !self.open.get() || !self.layer_shell {
            return Vec::new();
        }
        let middle = f64::from(self.window.width()) / 2.0;
        let corners = |widget: &gtk4::Widget, height: f64| {
            if *widget == *self.corner.upcast_ref::<gtk4::Widget>() {
                return self.top.state_flags().contains(gtk4::StateFlags::PRELIGHT).then_some(height as f32 / 2.0);
            }
            Some(if *widget == *self.pill.upcast_ref::<gtk4::Widget>() { height as f32 / 2.0 } else { 13.0 })
        };
        let part = |(widget, r): (gtk4::Widget, Rect)| Part {
            place: Rect::new(r.x - middle, r.y, r.w, r.h),
            corners: corners(&widget, r.h.min(42.0)),
        };
        self.widgets().into_iter().map(part).collect()
    }

    /// What there is to click, in the coordinates of the window.
    fn parts(&self) -> Vec<Rect> {
        self.widgets().into_iter().map(|(_, place)| place).collect()
    }

    fn widgets(&self) -> Vec<(gtk4::Widget, Rect)> {
        let widgets: [&gtk4::Widget; 5] = [
            self.pill.upcast_ref(),
            self.corner.upcast_ref(),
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
        widgets.into_iter().filter(shown).filter_map(|widget| Some((widget.clone(), rect(place(widget)?)))).collect()
    }

    pub fn window(&self) -> &gtk4::ApplicationWindow {
        &self.window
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
        self.motion.show(false);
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
        let is_new = self.last_policy.replace(policy) != policy;
        if self.layer_shell && is_new && policy == PanelKeyboardPolicy::None {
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
        set_class(&self.pill, "high-risk", state.confirmation.as_ref().is_some_and(|asked| asked.is_high_risk()));
        self.hint_text.set(bar.hint);
        self.status.replace(bar.status);
        self.motion.set_animation(state.config.general.working_animation);
        self.motion.show(bar.mode == BarMode::Working && self.open.get());
        // It stays down for the whole task, or it would jump with every question.
        set_class(&self.body, "lifted", state.is_task_active());
        self.listening.set(state.capturing_mic);
        self.meter.show(state.capturing_mic, state.hearing, strings::hearing(state.hearing));
        self.mic.set_icon_name(if state.capturing_mic { MIC_ON } else { MIC_OFF });
        set_class(&self.mic, "muted", !state.capturing_mic);
        let what_it_does = if state.capturing_mic { strings::A11Y_MIC_STOP } else { strings::A11Y_MIC_START };
        self.mic.set_tooltip_text(Some(what_it_does));
        self.mic.update_property(&[gtk4::accessible::Property::Label(what_it_does)]);
        let last_task = state.last_task();
        if *self.last_task_shown.borrow() != last_task {
            self.last_task.remove_all();
            if let Some([end, steps @ ..]) = last_task.as_deref() {
                let (menu, below) = (gio::Menu::new(), gio::Menu::new());
                // Without an action they can only be read.
                let add = |to: &gio::Menu, line: &String| to.append(Some(&line.replace('_', "__")), Some("win.none"));
                add(&menu, end);
                steps.iter().for_each(|step| add(&below, step));
                menu.append_section(None, &below);
                self.last_task.append_submenu(Some(strings::MENU_LAST_TASK), &menu);
            }
            self.last_task_shown.replace(last_task);
        }
        self.look_for_updates.set_enabled(state.can_look_for_updates());
        if state.ready_version().is_none() {
            self.ready.remove_all();
        } else if self.ready.n_items() == 0 {
            self.ready.append(Some(strings::MENU_RESTART), Some("win.restart-to-update"));
        }
        self.about_answer[0].set_enabled(state.can_show_last_answer());
        self.about_answer[1].set_enabled(state.last_answer.is_some());

        if let Some(caption) = &bar.caption {
            // It comes up outside of what a screen reader is reading. Not each per cent of a download is news.
            let is_new = self.caption_subject.replace(caption.subject.clone()) != caption.subject;
            if is_new || !self.caption.reveals_child() {
                let words = [Some(caption.text.as_str()), caption.detail.as_deref()];
                let words = words.into_iter().flatten().collect::<Vec<_>>().join(" ");
                self.window.announce(&words, gtk4::AccessibleAnnouncementPriority::High);
            }
            self.caption_text.set_text(&caption.text);
            self.caption_detail.set_text(caption.detail.as_deref().unwrap_or_default());
            self.caption_detail.set_visible(caption.detail.is_some());
            self.caption_button.set_label(caption.button.unwrap_or_default());
            self.caption_button.set_visible(caption.button.is_some());
            set_class(&self.caption_box, "problem", caption.kind == CaptionKind::Problem);
        }
        self.caption.set_reveal_child(bar.caption.is_some() && self.open.get());

        self.gnome_notice.set_visible(state.gnome_overlay_notice_pending);
        let notes: Vec<_> = state.panel_fallback_notes().into_iter().map(|(id, text)| (id, text.to_owned())).collect();
        // A button that is replaced while somebody presses it does nothing.
        if *self.noted.borrow() != notes {
            while let Some(child) = self.gnome_notes.first_child() {
                self.gnome_notes.remove(&child);
            }
            for (id, text) in &notes {
                let (id, cb) = (*id, self.callbacks.clone());
                self.gnome_notes.append(&note(text, strings::BTN_CLOSE_NOTE, move || (cb.on_dismiss_note)(id)));
            }
            self.gnome_notes.set_visible(!notes.is_empty());
            self.noted.replace(notes);
        }

        let buffer = self.text_view.buffer();
        if buffer.text(&buffer.start_iter(), &buffer.end_iter(), false) != state.draft_text {
            buffer.set_text(&state.draft_text);
        }
        self.arrange();
    }

    /// Many times a second, so nothing else is drawn again for it.
    pub fn hear(&self, level: f32) {
        self.meter.hear(level);
    }

    /// While the agent works and nobody comes to it, the bar is only a small sign with two buttons: one for
    /// the microphone and one that stops.
    fn arrange(&self) {
        let buffer = self.text_view.buffer();
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        // A space that got into it by accident cannot be seen, so nothing may look different for it.
        let has_text = !text.trim().is_empty();
        self.hint.set_visible(!has_text);
        let is_small = self.mode.get() == BarMode::Working
            && self.last_policy.get() == PanelKeyboardPolicy::None
            && !self.opened.get()
            && !has_text;
        set_class(&self.pill, "small", is_small);
        self.scroll.set_visible(!is_small);
        let status = self.status.borrow();
        let hint = if is_small { &*status } else { self.hint_text.get() };
        if self.hint.text() != hint {
            self.hint.set_text(hint);
            // The same movement under two names: a name that stays starts nothing.
            let odd = !self.hint.has_css_class("new-a");
            set_class(&self.hint, "new-a", odd);
            set_class(&self.hint, "new-b", !odd);
        }

        self.returns.set_visible(has_text && self.mode.get() == BarMode::Working);
        let action = Main::of(self.mode.get(), has_text);
        self.action.set(action);
        let was_there = self.main.is_visible();
        self.main.set_visible(action.is_some());
        let Some(action) = action else { return };
        // A button that comes has its sign at once, instead of fading over from the one it had last.
        let change = if was_there { self.icons.transition_type() } else { gtk4::StackTransitionType::None };
        self.icons.set_visible_child_full(action.label(), change);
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
    close.set_tooltip_text(Some(close_label));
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
    fn beside_the_microphone_there_is_one_button_and_it_stops_while_the_agent_works() {
        for (mode, empty, with_text) in [
            (BarMode::Idle, None, Some(Main::Send)),
            (BarMode::Listening, None, Some(Main::Send)),
            // Enter sends a correction.
            (BarMode::Working, Some(Main::Stop), Some(Main::Stop)),
            (BarMode::Asking, Some(Main::Stop), Some(Main::Stop)),
            (BarMode::Paused, Some(Main::Resume), Some(Main::Send)),
        ] {
            assert_eq!(Main::of(mode, false), empty, "{mode:?}");
            assert_eq!(Main::of(mode, true), with_text, "{mode:?} with text");
        }
    }
}
