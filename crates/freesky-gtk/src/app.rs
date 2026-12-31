//! Single-instance GApplication lifecycle, event dispatch, and UI coordination.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::{Duration, Instant},
};

use freesky_api::{Command, Event, SessionState};
use freesky_update::{
    Status, Updater,
    rest::{Use, may_restart},
};
use futures_util::StreamExt;
use gtk4::{gio, glib, prelude::*};

use crate::{
    autostart,
    backend::{self, Backend, Press, create_backend},
    cli::{CliAction, parse_args},
    state::ViewState,
    strings, style,
    ui::{
        canvas::{Around, CanvasView},
        confirmation::ConfirmationCard,
        indicator::CaptureIndicator,
        keep_the_last_window_known, layer_shell_supported,
        onboarding::{OnboardingCallbacks, OnboardingWindow},
        overlay::OverlayManager,
        panel::{PanelCallbacks, PanelWindow},
        settings::{SettingsCallbacks, SettingsWindow},
        tray::{Tray, TrayChoice},
        updates::{UpdateChoice, ask_to_restart},
    },
    updates,
};

/// With which words FreeSky begins again once it has ended.
type Restart = Rc<Cell<Option<&'static [&'static str]>>>;

struct AppRuntime {
    backend: Rc<Box<dyn Backend>>,
    state: Rc<RefCell<ViewState>>,
    panel: Rc<PanelWindow>,
    indicator: Rc<CaptureIndicator>,
    confirmation: Rc<ConfirmationCard>,
    canvas: Rc<CanvasView>,
    overlays: Rc<OverlayManager>,
    settings: Rc<SettingsWindow>,
    onboarding: Rc<OnboardingWindow>,
    tray: Tray,
    started_at: Instant,
    /// Asked to open before the settings had arrived, which decide what to open.
    opening: Cell<bool>,
    /// What the autostart entry was last made to say.
    autostart: Cell<Option<bool>>,
    /// Keeps the computer awake, and whether the panel was open when it was asked for.
    awake: Cell<Option<(u32, bool)>>,
    /// Not in the demo.
    updater: Option<Updater>,
    /// When somebody last used FreeSky.
    used_at: Cell<Instant>,
    restarts: Restart,
    /// It stands on the screen whether the task may be ended for a restart.
    asks_to_restart: Cell<bool>,
    _hold: gio::ApplicationHoldGuard,
}

/// A stop closes the session, so asking for something has to open it again. Does
/// nothing to a session that is open.
fn instruct(backend: &dyn Backend, text: String) {
    backend.send(Command::Activate);
    backend.send(Command::Instruct { text });
}

fn quit(app: &libadwaita::Application, slot: &RefCell<Option<Rc<AppRuntime>>>) {
    // Drop the hold guard before quitting so GApplication exits cleanly.
    if let Some(rt) = slot.borrow_mut().take() {
        rt.backend.send(Command::Deactivate);
        rt.backend.close();
    }
    app.quit();
}

impl AppRuntime {
    fn show_panel(&self, focus: bool) {
        self.touch();
        self.panel.show(focus);
        self.state.borrow_mut().panel_visible = true;
        self.render_all();
        self.report_own_windows();
    }

    /// From the page about AI, in the settings or the first setup.
    fn send(self: &Rc<Self>, command: Command) {
        self.state.borrow_mut().sent(&command);
        self.backend.send(command);
        // Not at once: the button that was pressed may go with it.
        let this = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(this) = this.upgrade() {
                this.render_all();
            }
        });
    }

    fn open_settings(self: &Rc<Self>) {
        self.touch();
        self.settings.present();
        self.ask_for_lists();
    }

    fn look_for_updates(self: &Rc<Self>) {
        if let Some(updater) = &self.updater {
            updater.look();
        }
    }

    fn in_use(&self) -> Use {
        let window = self.settings.is_visible() || self.onboarding.is_visible() || self.asks_to_restart.get();
        let clipboard = self.panel.window().clipboard();
        self.state.borrow().in_use(window, clipboard.is_local() && clipboard.content().is_some())
    }

    /// Somebody is at it at this moment, however short that is.
    fn touch(&self) {
        self.used_at.set(Instant::now());
    }

    /// A new version comes only while nobody would notice.
    fn may_restart_by_itself(&self) -> bool {
        let now = self.in_use();
        if !now.is_none() {
            self.touch();
        }
        let state = self.state.borrow();
        let is_wanted =
            state.configured && state.config.updates.automatic && matches!(state.updates, Status::Ready { .. });
        is_wanted && may_restart(&now, self.used_at.get().elapsed(), updates::quiet())
    }

    fn open_onboarding(self: &Rc<Self>) {
        self.touch();
        self.onboarding.present();
        self.ask_for_lists();
    }

    fn ask_for_lists(self: &Rc<Self>) {
        let unknown = self.state.borrow().unknown_lists();
        unknown.into_iter().for_each(|provider| self.send(Command::ListModels { provider }));
    }

    fn open_first_window(self: &Rc<Self>) {
        if !self.state.borrow().configured {
            self.opening.set(true);
            return;
        }
        if self.state.borrow().needs_onboarding() {
            self.open_onboarding();
            self.report_own_windows();
        } else {
            // The user is working in another window and keeps the keyboard.
            self.show_panel(false);
            self.backend.send(Command::Activate);
        }
    }

    fn toggle(&self) {
        if self.panel.is_visible() {
            self.hide_panel();
        } else {
            self.show_panel(true);
            self.backend.send(Command::Activate);
        }
    }

    /// `false` if the panel is closed.
    fn toggle_microphone(&self) -> bool {
        let command = self.state.borrow().microphone_toggled();
        command.map(|command| self.backend.send(command)).is_some()
    }

    fn follow_autostart(&self) {
        let wanted = self.state.borrow().config.general.launch_at_login;
        if self.state.borrow().demo_mode || self.autostart.replace(Some(wanted)) == Some(wanted) {
            return;
        }
        let done = updates::lasting_program()
            .and_then(|program| autostart::set(&glib::user_config_dir().join("autostart"), &program, wanted));
        if let Err(error) = done {
            eprintln!("freesky: start at login could not be changed: {error}");
        }
    }

    fn hide_panel(&self) {
        self.touch();
        self.panel.hide();
        let commands = self.state.borrow_mut().panel_hidden();
        commands.into_iter().for_each(|command| self.backend.send(command));
        self.render_all();
        self.report_own_windows();
    }

    fn copy_answer(&self) {
        self.touch();
        if let Some(answer) = &self.state.borrow().last_answer {
            self.panel.window().clipboard().set_text(&crate::answer::to_copy(answer));
        }
    }

    /// Nobody is there who could want to be heard, and nothing can be done on a locked screen.
    fn screen_was_locked(&self) {
        if self.state.borrow().is_task_active() {
            self.backend.send(Command::Stop);
        }
        if self.panel.is_visible() {
            self.hide_panel();
        }
    }

    fn now_ms(&self) -> u64 {
        self.started_at.elapsed().as_millis() as u64
    }

    fn render_all(&self) {
        // Clone state before mutating GTK widgets: showing/hiding windows emits
        // synchronous map/unmap signals that inspect or update runtime state.
        let snapshot = self.state.borrow().clone();
        self.panel.render(&snapshot);
        self.indicator.render(&snapshot);
        let place = snapshot.inside.picture.as_ref().filter(|_| snapshot.inside.app.is_some());
        self.confirmation.render(snapshot.confirmation.as_ref(), snapshot.capturing_mic, place);
        let working = snapshot.session == SessionState::Executing;
        let around = Around { monitor: self.panel.monitor(), drawn: !snapshot.visible_overlays().is_empty() };
        self.canvas.render(snapshot.visible_canvas(), around, working);
        self.tray.render(&snapshot);
        self.overlays.render(&snapshot);
        self.settings.render(&snapshot);
        self.onboarding.render(&snapshot);
        self.keep_awake(snapshot.stays_awake);
    }

    /// Some desktops tie the wish to a window, and forget it when that is closed.
    fn keep_awake(&self, wanted: bool) {
        let open = self.panel.is_visible();
        let Some(app) = self.panel.window().application() else { return };
        if self.awake.get().map(|(_, open)| open) == wanted.then_some(open) {
            return;
        }
        if let Some((held, _)) = self.awake.take() {
            app.uninhibit(held);
        }
        if wanted {
            let window = open.then(|| self.panel.window());
            let held = app.inhibit(window, gtk4::ApplicationInhibitFlags::IDLE, Some(strings::LONG_TASK_RUNS));
            self.awake.set(Some((held, open)));
        }
    }

    fn report_own_windows(&self) {
        let mut rects = Vec::new();
        let bar = self.panel.desktop_rect();
        self.canvas.leave_out(self.panel.outline());
        rects.extend(bar);
        if let Some(r) = self.indicator.desktop_rect() {
            rects.push(r);
        }
        if let Some(r) = self.confirmation.desktop_rect() {
            rects.push(r);
        }
        if let Some(r) = self.canvas.desktop_rect() {
            rects.push(r);
        }
        // Settings and setup are ordinary windows, and Wayland does not say where those are.
        // The core knows them by the application they belong to.
        if let Ok(mut state) = self.state.try_borrow_mut()
            && let Some(rects) = state.update_own_windows(rects)
        {
            self.backend.send(Command::SetOwnWindows { rects });
        }
    }
}

/// Ends FreeSky and begins again, with the version that waits.
fn restart(
    app: &libadwaita::Application,
    slot: &RefCell<Option<Rc<AppRuntime>>>,
    restarts: &Restart,
    words: &'static [&'static str],
) {
    restarts.set(Some(words));
    quit(app, slot);
}

pub fn run() -> glib::ExitCode {
    let app = libadwaita::Application::builder()
        .application_id(strings::APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();

    let runtime_slot: Rc<RefCell<Option<Rc<AppRuntime>>>> = Rc::new(RefCell::new(None));
    let restarts = Restart::default();

    // Handle --help and --version locally before contacting any running instance.
    app.connect_handle_local_options(|_, _| {
        // The agent would be talking to itself, and nobody would see it.
        let raw_args: Vec<String> = std::env::args().collect();
        match parse_args(&raw_args) {
            Ok(cmd) if cmd.action == CliAction::Help => {
                print!("{}", strings::CLI_HELP);
                std::ops::ControlFlow::Break(glib::ExitCode::SUCCESS)
            }
            Ok(cmd) if cmd.action == CliAction::Version => {
                println!("{}", strings::app_version(&updates::version()));
                std::ops::ControlFlow::Break(glib::ExitCode::SUCCESS)
            }
            Ok(cmd) if cmd.action == CliAction::Update && !updates::is_running() => {
                std::ops::ControlFlow::Break(updates::update_here())
            }
            Err(err) => {
                eprintln!("{err}");
                std::ops::ControlFlow::Break(glib::ExitCode::FAILURE)
            }
            Ok(_) => std::ops::ControlFlow::Continue(()),
        }
    });

    {
        let (runtime_slot, restarts) = (runtime_slot.clone(), restarts.clone());
        app.connect_command_line(move |app, cmdline| {
            let args: Vec<String> =
                cmdline.arguments().into_iter().map(|os| os.to_string_lossy().into_owned()).collect();
            let parsed = match parse_args(&args) {
                Ok(c) => c,
                Err(err) => {
                    eprintln!("{err}");
                    return glib::ExitCode::FAILURE;
                }
            };

            let is_initialized = runtime_slot.borrow().is_some();

            // `freesky stop` and `freesky mute` exit immediately when no primary instance is running.
            if !is_initialized && matches!(parsed.action, CliAction::Stop | CliAction::Mute) {
                println!("{}", strings::CLI_NOT_RUNNING);
                return glib::ExitCode::SUCCESS;
            }

            if !is_initialized {
                let rt = init_runtime(app, parsed.demo, runtime_slot.clone(), restarts.clone());
                *runtime_slot.borrow_mut() = Some(rt);
            }

            let rt = runtime_slot.borrow().as_ref().expect("runtime initialized").clone();
            rt.touch();
            // While the agent has the keyboard, a command typed in a terminal may be its own.
            if matches!(parsed.action, CliAction::Ask(_)) && rt.state.borrow().session == SessionState::Executing {
                cmdline.printerr_literal(&format!("{}\n", strings::CLI_ASK_WHILE_WORKING));
                return glib::ExitCode::FAILURE;
            }
            if parsed.action == CliAction::Mute && !rt.toggle_microphone() {
                cmdline.print_literal(&format!("{}\n", strings::CLI_BAR_CLOSED));
            }
            if parsed.action == CliAction::Update {
                update_from_terminal(app, &runtime_slot, rt, cmdline.clone());
                return glib::ExitCode::SUCCESS;
            }
            dispatch_cli(&rt, parsed.action, parsed.background, !is_initialized);
            glib::ExitCode::SUCCESS
        });
    }

    let code = app.run();
    match restarts.take() {
        Some(words) => updates::restart(words),
        None => code,
    }
}

/// The command waits in the terminal until there is an answer.
fn update_from_terminal(
    app: &libadwaita::Application,
    slot: &Rc<RefCell<Option<Rc<AppRuntime>>>>,
    rt: Rc<AppRuntime>,
    cmdline: gio::ApplicationCommandLine,
) {
    let (app, slot) = (app.clone(), slot.clone());
    glib::MainContext::default().spawn_local(async move {
        let status = match &rt.updater {
            Some(updater) => updates::look(updater, |line| cmdline.print_literal(&format!("{line}\n"))).await,
            None => rt.state.borrow().updates.clone(),
        };
        // Whoever asks for it need not wait until nobody has used FreeSky for a while.
        let restarts = matches!(status, Status::Ready { .. }) && rt.in_use().is_none();
        let then = match restarts {
            true => strings::Then::RestartsNow,
            false => strings::Then::Waits { automatic: rt.state.borrow().config.updates.automatic },
        };
        let (line, is_good) = strings::update_in_terminal(&status, updates::is_packaged(), then);
        if is_good {
            cmdline.print_literal(&format!("{line}\n"));
        } else {
            cmdline.printerr_literal(&format!("{line}\n"));
            cmdline.set_exit_code(glib::ExitCode::FAILURE);
        }
        cmdline.done();
        drop(cmdline);
        if restarts {
            // The answer has to be on its way first.
            glib::timeout_add_local_once(Duration::from_millis(200), move || {
                // Somebody may have begun something meanwhile. Then it restarts later, as always.
                if rt.in_use().is_none() {
                    let words = rt.restarts.clone();
                    drop(rt);
                    restart(&app, &slot, &words, &["--background"]);
                }
            });
        }
    });
}

fn init_runtime(
    app: &libadwaita::Application,
    demo: bool,
    runtime_slot: Rc<RefCell<Option<Rc<AppRuntime>>>>,
    restarts: Restart,
) -> Rc<AppRuntime> {
    style::init_styling();

    let layer_shell = layer_shell_supported();
    let backend: Rc<Box<dyn Backend>> = Rc::new(create_backend(demo, layer_shell));
    // The demo can also begin with the first setup, as the test of listening on this computer does.
    let begins_with_setup = std::env::var_os("FREESKY_DEMO_FIRST").is_some();
    let state = Rc::new(RefCell::new(ViewState::new(layer_shell, demo && !begins_with_setup)));
    let started_at = Instant::now();
    let hold = app.hold();

    let report_geom = {
        let slot = runtime_slot.clone();
        Rc::new(move || {
            if let Some(rt) = slot.borrow().as_ref() {
                rt.report_own_windows();
            }
        })
    };

    let render_now = {
        let slot = runtime_slot.clone();
        Rc::new(move || {
            if let Some(rt) = slot.borrow().as_ref() {
                rt.render_all();
            }
        })
    };

    let on_update: Rc<dyn Fn(UpdateChoice)> = {
        let (app, slot, restarts) = (app.clone(), runtime_slot.clone(), restarts.clone());
        Rc::new(move |choice| match choice {
            UpdateChoice::Restart => {
                let (app, slot, restarts) = (app.clone(), slot.clone(), restarts.clone());
                let Some(rt) = slot.borrow().clone() else { return };
                // Not from within the button that was pressed, because that goes too.
                let is_demo = rt.state.borrow().demo_mode;
                let now = move || {
                    if is_demo {
                        // What would start is the real one.
                        return;
                    }
                    let (app, slot, restarts) = (app.clone(), slot.clone(), restarts.clone());
                    glib::idle_add_local_once(move || restart(&app, &slot, &restarts, &["--background"]));
                };
                if !rt.state.borrow().is_task_active() {
                    return now();
                }
                if rt.asks_to_restart.replace(true) {
                    return;
                }
                let over = rt.settings.is_visible().then(|| rt.settings.window().clone().upcast());
                let asked = Rc::downgrade(&rt);
                ask_to_restart(over.as_ref(), move |wanted| {
                    asked.upgrade().inspect(|rt| rt.asks_to_restart.set(false));
                    if wanted {
                        now();
                    }
                });
            }
            UpdateChoice::Look => {
                let rt = slot.borrow().clone();
                if let Some(rt) = rt {
                    rt.look_for_updates();
                    // The answer stands there.
                    rt.settings.present_general();
                    rt.render_all();
                }
            }
        })
    };

    // Floating panel (built once for < 150 ms instant toggle)
    let panel = {
        let backend = backend.clone();
        let state = state.clone();
        let slot_settings = runtime_slot.clone();
        let slot_onboard = runtime_slot.clone();
        let slot_min = runtime_slot.clone();
        let slot_escape = runtime_slot.clone();
        let slot_submit = runtime_slot.clone();
        let slot_quit = runtime_slot.clone();
        let slot_copy = runtime_slot.clone();
        let slot_read = runtime_slot.clone();
        let app_quit = app.clone();
        let render = render_now.clone();
        let geom = report_geom.clone();

        PanelWindow::new(
            app,
            layer_shell,
            PanelCallbacks {
                on_submit: {
                    let backend = backend.clone();
                    let state = state.clone();
                    Box::new(move |text| {
                        state.borrow_mut().draft_text.clear();
                        if let Some(rt) = slot_submit.borrow().as_ref() {
                            rt.panel.let_go_of_keyboard();
                        }
                        instruct(&**backend, text);
                    })
                },
                on_stop: {
                    let backend = backend.clone();
                    Box::new(move || backend.send(Command::Stop))
                },
                on_resume: {
                    let backend = backend.clone();
                    Box::new(move || backend.send(Command::Resume))
                },
                on_toggle_mic: {
                    let backend = backend.clone();
                    Box::new(move |on| backend.send(Command::SetMicrophone { on }))
                },
                on_minimise: {
                    Box::new(move || {
                        if let Some(rt) = slot_min.borrow().as_ref() {
                            rt.hide_panel();
                        }
                    })
                },
                on_escape: {
                    let state = state.clone();
                    let render = render.clone();
                    Box::new(move || {
                        // What is written on the desktop goes first, then the panel.
                        if state.borrow().visible_canvas().is_some() {
                            state.borrow_mut().canvas = None;
                            render();
                        } else if let Some(rt) = slot_escape.borrow().as_ref() {
                            rt.hide_panel();
                        }
                    })
                },
                on_show_answer: {
                    let state = state.clone();
                    let render = render.clone();
                    Box::new(move || {
                        state.borrow_mut().show_last_answer(started_at.elapsed().as_millis() as u64);
                        render();
                    })
                },
                on_copy_answer: Box::new(move || {
                    if let Some(rt) = slot_copy.borrow().as_ref() {
                        rt.copy_answer();
                    }
                }),
                on_read_answer: Box::new(move || {
                    let slot = slot_read.borrow();
                    // Without an answer the bar keeps the keyboard, or the next keys would go elsewhere.
                    if let Some(rt) = slot.as_ref().filter(|rt| rt.state.borrow().visible_canvas().is_some()) {
                        rt.panel.let_go_of_keyboard();
                        rt.canvas.take_keyboard();
                    }
                }),
                on_open_settings: Box::new(move || {
                    if let Some(rt) = slot_settings.borrow().as_ref() {
                        rt.open_settings();
                    }
                }),
                on_open_first_run: Box::new(move || {
                    if let Some(rt) = slot_onboard.borrow().as_ref() {
                        rt.open_onboarding();
                    }
                }),
                on_update: on_update.clone(),
                on_quit: { Box::new(move || quit(&app_quit, &slot_quit)) },
                on_dismiss_note: {
                    let backend = backend.clone();
                    Box::new(move |id| backend.send(Command::DismissOverlay { id }))
                },
                on_dismiss_gnome_notice: {
                    let state = state.clone();
                    let render = render.clone();
                    Box::new(move || {
                        state.borrow_mut().dismiss_gnome_overlay_notice();
                        render();
                    })
                },
                on_dismiss_problem: {
                    let state = state.clone();
                    let render = render.clone();
                    Box::new(move || {
                        state.borrow_mut().dismiss_caption();
                        render();
                    })
                },
                on_listen_here: {
                    let backend = backend.clone();
                    Box::new(move || backend.send(Command::ListenOnDevice))
                },
                on_draft_changed: {
                    let state = state.clone();
                    Box::new(move |text| state.borrow_mut().set_draft(text))
                },
                on_geometry_changed: Box::new(move || geom()),
            },
        )
    };

    // Always-visible capture indicator
    let indicator = {
        let slot_open = runtime_slot.clone();
        let backend_stop = backend.clone();
        let geom = report_geom.clone();
        CaptureIndicator::new(
            app,
            layer_shell,
            move || {
                if let Some(rt) = slot_open.borrow().as_ref() {
                    rt.show_panel(true);
                }
            },
            move || backend_stop.send(Command::Stop),
            move || geom(),
        )
    };

    // High-visibility confirmation card
    let confirmation = {
        let backend = backend.clone();
        let geom = report_geom.clone();
        ConfirmationCard::new(
            app,
            layer_shell,
            move |id, approve| backend.send(Command::Answer { id, approve }),
            move || geom(),
        )
    };

    let canvas = {
        let state = state.clone();
        let hovered = state.clone();
        let render = render_now.clone();
        CanvasView::new(
            app,
            layer_shell,
            move || {
                state.borrow_mut().canvas = None;
                render();
            },
            {
                let state = hovered;
                move |on| state.borrow_mut().read_canvas(on, started_at.elapsed().as_millis() as u64)
            },
            {
                let geom = report_geom.clone();
                move || geom()
            },
        )
    };

    // Per-monitor click-through overlays
    let overlays = {
        let backend = backend.clone();
        OverlayManager::new(app, layer_shell, move |id| backend.send(Command::DismissOverlay { id }))
    };

    let send: Rc<dyn Fn(Command)> = {
        let slot = runtime_slot.clone();
        Rc::new(move |command| {
            if let Some(rt) = slot.borrow().as_ref() {
                rt.send(command);
            }
        })
    };

    // Standalone Settings window
    let settings = {
        let backend = backend.clone();
        let geom = report_geom.clone();
        SettingsWindow::new(
            app,
            SettingsCallbacks {
                on_config_changed: {
                    let backend = backend.clone();
                    Box::new(move |cfg| backend.send(Command::SetConfig { config: Box::new(cfg) }))
                },
                on_command: send.clone(),
                on_update: on_update.clone(),
                on_geometry_changed: Box::new(move || geom()),
            },
        )
    };

    // Three-step first-run onboarding
    let onboarding = {
        let backend = backend.clone();
        let state = state.clone();
        let slot = runtime_slot.clone();
        let geom = report_geom.clone();
        OnboardingWindow::new(
            app,
            OnboardingCallbacks {
                on_command: send,
                on_request_permission: {
                    let backend = backend.clone();
                    Box::new(move |permission| backend.send(Command::RequestPermission { permission }))
                },
                on_usage_level: {
                    let (backend, state) = (backend.clone(), state.clone());
                    Box::new(move |level| {
                        let mut config = state.borrow().config.clone();
                        config.telemetry.usage = level;
                        backend.send(Command::SetConfig { config: Box::new(config) });
                    })
                },
                on_finish: {
                    let backend = backend.clone();
                    let state = state.clone();
                    Box::new(move || {
                        let mut cfg = state.borrow().config.clone();
                        cfg.general.onboarded = true;
                        backend.send(Command::SetConfig { config: Box::new(cfg) });
                        if let Some(rt) = slot.borrow().as_ref() {
                            rt.show_panel(true);
                        }
                    })
                },
                on_leave: {
                    let (backend, state) = (backend.clone(), state.clone());
                    // It does not come back at every start.
                    Box::new(move || {
                        let mut config = state.borrow().config.clone();
                        if !config.general.onboarded {
                            config.general.onboarded = true;
                            backend.send(Command::SetConfig { config: Box::new(config) });
                        }
                    })
                },
                on_geometry_changed: Box::new(move || geom()),
            },
        )
    };

    keep_the_last_window_known();
    let (tray, mut choices) = Tray::start();
    let updater = match (!demo).then(updates::updater) {
        None => None,
        Some(Ok(updater)) => Some(updater),
        Some(Err(error)) => {
            eprintln!("freesky: {}", strings::updates_unavailable(&error.to_string()));
            None
        }
    };
    state.borrow_mut().updates = match &updater {
        Some(updater) => updater.status().borrow().clone(),
        None if demo => backend::demo_updates(),
        None => Status::NotOurs,
    };
    let rt = Rc::new(AppRuntime {
        backend: backend.clone(),
        state,
        panel,
        indicator,
        confirmation,
        canvas,
        overlays,
        settings,
        onboarding,
        tray,
        started_at,
        opening: Cell::new(false),
        autostart: Cell::new(None),
        awake: Cell::new(None),
        updater,
        used_at: Cell::new(started_at),
        restarts,
        asks_to_restart: Cell::new(false),
        _hold: hold,
    });

    // Consume backend event stream directly on the GTK main loop.
    let mut events = backend.events();
    let rt_weak = Rc::downgrade(&rt);
    glib::MainContext::default().spawn_local(async move {
        while let Some(event) = events.next().await {
            let Some(rt) = rt_weak.upgrade() else {
                break;
            };
            if let Event::MicrophoneLevel { level } = event {
                rt.panel.hear(level);
                continue;
            }
            let now_ms = rt.now_ms();
            let was_configured = rt.state.borrow().configured;
            let effects = rt.state.borrow_mut().apply_event(event, now_ms);
            if effects.session_over {
                rt.backend.send(Command::Deactivate);
            }
            rt.render_all();
            if let Some(words) = effects.say {
                rt.panel.window().announce(words, gtk4::AccessibleAnnouncementPriority::Medium);
            }
            if effects.config_changed {
                rt.follow_autostart();
                if let Some(updater) = &rt.updater {
                    updater.follow(rt.state.borrow().config.updates.clone());
                }
            }
            // The window was there before the settings that say whom to ask.
            if effects.config_changed && !was_configured && (rt.settings.is_visible() || rt.onboarding.is_visible()) {
                rt.ask_for_lists();
            }
            if rt.state.borrow().configured && rt.opening.take() {
                rt.open_first_window();
            }
            if effects.confirmation_opened || effects.confirmation_closed || effects.capture_changed {
                rt.report_own_windows();
            }
        }
    });

    if let Some(mut status) = rt.updater.as_ref().map(Updater::status) {
        let rt = Rc::downgrade(&rt);
        glib::MainContext::default().spawn_local(async move {
            while status.changed().await.is_ok() {
                let Some(rt) = rt.upgrade() else { break };
                rt.state.borrow_mut().updates = status.borrow_and_update().clone();
                rt.render_all();
            }
        });
    }

    let mut presses = backend.presses();
    let rt_weak = Rc::downgrade(&rt);
    glib::MainContext::default().spawn_local(async move {
        while let Some(press) = presses.next().await {
            let Some(rt) = rt_weak.upgrade() else { break };
            rt.touch();
            match press {
                Press::Toggle => rt.toggle(),
                Press::Mute => drop(rt.toggle_microphone()),
            }
        }
    });

    let rt_weak = Rc::downgrade(&rt);
    let quit = {
        let (app, slot) = (app.clone(), runtime_slot.clone());
        move || quit(&app, &slot)
    };
    glib::MainContext::default().spawn_local(async move {
        while let Some(choice) = choices.next().await {
            let Some(rt) = rt_weak.upgrade() else { break };
            rt.touch();
            match choice {
                // Somebody reads it, and may click on something in a moment.
                TrayChoice::Opened => {}
                TrayChoice::Toggle => rt.toggle(),
                TrayChoice::Stop => rt.backend.send(Command::Stop),
                TrayChoice::ShowAnswer => {
                    let now_ms = rt.now_ms();
                    rt.state.borrow_mut().show_last_answer(now_ms);
                    if !rt.panel.is_visible() {
                        rt.toggle();
                    }
                    rt.render_all();
                }
                TrayChoice::CopyAnswer => rt.copy_answer(),
                TrayChoice::Settings => rt.open_settings(),
                TrayChoice::FirstRun => rt.open_onboarding(),
                TrayChoice::Look => on_update(UpdateChoice::Look),
                TrayChoice::Restart => on_update(UpdateChoice::Restart),
                TrayChoice::Quit => {
                    drop(rt);
                    return quit();
                }
            }
        }
    });

    // Under one of these names every desktop with a lock screen of its own says that it is locked.
    if let Some(bus) = app.dbus_connection() {
        for name in ["org.gnome.ScreenSaver", "org.freedesktop.ScreenSaver"] {
            let rt = Rc::downgrade(&rt);
            #[allow(deprecated)]
            bus.signal_subscribe(
                None,
                Some(name),
                Some("ActiveChanged"),
                None,
                None,
                gio::DBusSignalFlags::NONE,
                move |_, _, _, _, _, parameters| {
                    if parameters.get::<(bool,)>() == Some((true,))
                        && let Some(rt) = rt.upgrade()
                    {
                        rt.screen_was_locked();
                    }
                },
            );
        }
    }

    // What goes by itself after a while.
    let rt_tick = Rc::downgrade(&rt);
    let (app_tick, slot_tick) = (app.clone(), runtime_slot);
    glib::timeout_add_local(Duration::from_secs(1), move || {
        let Some(rt) = rt_tick.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let now_ms = rt.now_ms();
        let changed = rt.state.borrow_mut().expire(now_ms);
        if changed {
            rt.render_all();
        }
        if rt.may_restart_by_itself() {
            let restarts = rt.restarts.clone();
            drop(rt);
            // Whoever comes back finds it as it was: in the background, and quiet.
            restart(&app_tick, &slot_tick, &restarts, &["--background"]);
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });

    rt
}

fn dispatch_cli(rt: &Rc<AppRuntime>, action: CliAction, background: bool, first_launch: bool) {
    match action {
        CliAction::Open => {
            if background {
                return;
            }
            if first_launch {
                rt.open_first_window();
            } else {
                rt.show_panel(true);
                rt.backend.send(Command::Activate);
            }
        }
        CliAction::Toggle => {
            rt.toggle();
        }
        CliAction::Stop => {
            rt.backend.send(Command::Stop);
        }
        CliAction::Ask(text) => {
            rt.show_panel(false);
            instruct(&**rt.backend, text);
        }
        CliAction::Settings => {
            rt.render_all();
            rt.open_settings();
            rt.report_own_windows();
        }
        // The caller has done it, because it answers whoever asked.
        CliAction::Mute | CliAction::Update | CliAction::Help | CliAction::Version => {}
    }
}
