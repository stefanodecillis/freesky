//! Single-instance GApplication lifecycle, event dispatch, and UI coordination.

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use freesky_api::{Command, SessionState};
use futures_util::StreamExt;
use gtk4::{gio, glib, prelude::*};

use crate::{
    backend::{Backend, create_backend},
    cli::{CliAction, parse_args},
    state::ViewState,
    strings, style,
    ui::{
        confirmation::ConfirmationCard,
        indicator::CaptureIndicator,
        layer_shell_supported,
        onboarding::{OnboardingCallbacks, OnboardingWindow},
        overlay::OverlayManager,
        panel::{PanelCallbacks, PanelWindow},
        settings::{SettingsCallbacks, SettingsWindow},
    },
};

struct AppRuntime {
    backend: Rc<Box<dyn Backend>>,
    state: Rc<RefCell<ViewState>>,
    panel: Rc<PanelWindow>,
    indicator: Rc<CaptureIndicator>,
    confirmation: Rc<ConfirmationCard>,
    overlays: Rc<OverlayManager>,
    settings: Rc<SettingsWindow>,
    onboarding: Rc<OnboardingWindow>,
    started_at: Instant,
    _hold: gio::ApplicationHoldGuard,
}

impl AppRuntime {
    fn now_ms(&self) -> u64 {
        self.started_at.elapsed().as_millis() as u64
    }

    fn render_all(&self) {
        // Clone state before mutating GTK widgets: showing/hiding windows emits
        // synchronous map/unmap signals that inspect or update runtime state.
        let snapshot = self.state.borrow().clone();
        self.panel.render(&snapshot);
        self.indicator.render(&snapshot);
        self.confirmation.render(snapshot.confirmation.as_ref());
        self.overlays.render(&snapshot);
        self.settings.render(&snapshot);
        self.onboarding.render(&snapshot);
    }

    fn report_own_windows(&self) {
        let mut rects = Vec::new();
        if let Some(r) = self.panel.desktop_rect() {
            rects.push(r);
        }
        if let Some(r) = self.indicator.desktop_rect() {
            rects.push(r);
        }
        if let Some(r) = self.confirmation.desktop_rect() {
            rects.push(r);
        }
        if let Some(r) = self.settings.desktop_rect() {
            rects.push(r);
        }
        if let Some(r) = self.onboarding.desktop_rect() {
            rects.push(r);
        }
        if let Ok(mut state) = self.state.try_borrow_mut()
            && let Some(rects) = state.update_own_windows(rects)
        {
            self.backend.send(Command::SetOwnWindows { rects });
        }
    }
}

pub fn run() -> glib::ExitCode {
    let app = libadwaita::Application::builder()
        .application_id(strings::APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();

    let runtime_slot: Rc<RefCell<Option<Rc<AppRuntime>>>> = Rc::new(RefCell::new(None));

    // Handle --help and --version locally before contacting any running instance.
    app.connect_handle_local_options(|_, _| {
        let raw_args: Vec<String> = std::env::args().collect();
        match parse_args(&raw_args) {
            Ok(cmd) if cmd.action == CliAction::Help => {
                print!("{}", strings::CLI_HELP);
                std::ops::ControlFlow::Break(glib::ExitCode::SUCCESS)
            }
            Ok(cmd) if cmd.action == CliAction::Version => {
                println!("{} {}", strings::APP_NAME, env!("CARGO_PKG_VERSION"));
                std::ops::ControlFlow::Break(glib::ExitCode::SUCCESS)
            }
            Err(err) => {
                eprintln!("{err}");
                std::ops::ControlFlow::Break(glib::ExitCode::FAILURE)
            }
            Ok(_) => std::ops::ControlFlow::Continue(()),
        }
    });

    {
        let runtime_slot = runtime_slot.clone();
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

            // `freesky stop` when no primary instance is running exits immediately.
            if !is_initialized && parsed.action == CliAction::Stop {
                println!("{}", strings::CLI_NOT_RUNNING);
                return glib::ExitCode::SUCCESS;
            }

            if !is_initialized {
                let rt = init_runtime(app, parsed.demo, runtime_slot.clone());
                *runtime_slot.borrow_mut() = Some(rt);
            }

            let rt = runtime_slot.borrow().as_ref().expect("runtime initialized").clone();
            dispatch_cli(&rt, parsed.action, parsed.background, !is_initialized);
            glib::ExitCode::SUCCESS
        });
    }

    app.run()
}

fn init_runtime(
    app: &libadwaita::Application,
    demo: bool,
    runtime_slot: Rc<RefCell<Option<Rc<AppRuntime>>>>,
) -> Rc<AppRuntime> {
    style::init_styling();

    let layer_shell = layer_shell_supported();
    let backend: Rc<Box<dyn Backend>> = Rc::new(create_backend(demo, layer_shell));
    let state = Rc::new(RefCell::new(ViewState::new(layer_shell, demo)));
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

    // Floating panel (built once for < 150 ms instant toggle)
    let panel = {
        let backend = backend.clone();
        let state = state.clone();
        let slot_settings = runtime_slot.clone();
        let slot_onboard = runtime_slot.clone();
        let slot_min = runtime_slot.clone();
        let slot_quit = runtime_slot.clone();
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
                        backend.send(Command::Instruct { text });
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
                    let state = state.clone();
                    let geom = geom.clone();
                    Box::new(move || {
                        if let Some(rt) = slot_min.borrow().as_ref() {
                            rt.panel.hide();
                            state.borrow_mut().panel_visible = false;
                            rt.render_all();
                            geom();
                        }
                    })
                },
                on_open_settings: Box::new(move || {
                    if let Some(rt) = slot_settings.borrow().as_ref() {
                        rt.settings.present();
                    }
                }),
                on_open_first_run: Box::new(move || {
                    if let Some(rt) = slot_onboard.borrow().as_ref() {
                        rt.onboarding.present();
                    }
                }),
                on_quit: {
                    let backend = backend.clone();
                    Box::new(move || {
                        backend.send(Command::Deactivate);
                        // Drop the hold guard before quitting so GApplication exits cleanly.
                        slot_quit.borrow_mut().take();
                        app_quit.quit();
                    })
                },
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
                        state.borrow_mut().dismiss_problem();
                        render();
                    })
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
                    rt.panel.show(true);
                    rt.state.borrow_mut().panel_visible = true;
                    rt.render_all();
                    rt.report_own_windows();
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

    // Per-monitor click-through overlays
    let overlays = {
        let backend = backend.clone();
        OverlayManager::new(app, layer_shell, move |id| backend.send(Command::DismissOverlay { id }))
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
                on_set_key: {
                    let backend = backend.clone();
                    Box::new(move |provider, key| backend.send(Command::SetKey { provider, key }))
                },
                on_test_provider: {
                    let backend = backend.clone();
                    Box::new(move |provider, model| backend.send(Command::TestProvider { provider, model }))
                },
                on_reset_memory: {
                    let backend = backend.clone();
                    Box::new(move || backend.send(Command::ResetMemory))
                },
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
                on_save_model: {
                    let backend = backend.clone();
                    Box::new(move |cfg, key| {
                        backend.send(Command::SetConfig { config: Box::new(cfg) });
                        if let Some((provider, secret)) = key {
                            backend.send(Command::SetKey { provider, key: Some(secret) });
                        }
                    })
                },
                on_test_provider: {
                    let backend = backend.clone();
                    Box::new(move |provider, model| backend.send(Command::TestProvider { provider, model }))
                },
                on_request_permission: {
                    let backend = backend.clone();
                    Box::new(move |permission| backend.send(Command::RequestPermission { permission }))
                },
                on_finish: {
                    let backend = backend.clone();
                    let state = state.clone();
                    Box::new(move |first_task| {
                        let mut cfg = state.borrow().config.clone();
                        cfg.general.onboarded = true;
                        backend.send(Command::SetConfig { config: Box::new(cfg) });
                        if let Some(rt) = slot.borrow().as_ref() {
                            rt.panel.show(true);
                            rt.state.borrow_mut().panel_visible = true;
                            rt.render_all();
                            rt.report_own_windows();
                        }
                        if let Some(text) = first_task {
                            backend.send(Command::Instruct { text });
                        }
                    })
                },
                on_geometry_changed: Box::new(move || geom()),
            },
        )
    };

    let rt = Rc::new(AppRuntime {
        backend: backend.clone(),
        state,
        panel,
        indicator,
        confirmation,
        overlays,
        settings,
        onboarding,
        started_at,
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
            let now_ms = rt.now_ms();
            let effects = rt.state.borrow_mut().apply_event(event, now_ms);
            rt.render_all();
            if effects.confirmation_opened || effects.confirmation_closed || effects.capture_changed {
                rt.report_own_windows();
            }
        }
    });

    // Tick the human-control countdown once per second while paused.
    let rt_tick = Rc::downgrade(&rt);
    glib::timeout_add_local(Duration::from_secs(1), move || {
        let Some(rt) = rt_tick.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let changed = rt.state.borrow_mut().tick_human_control_second();
        if changed {
            rt.render_all();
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
            // Wait briefly on first launch so initial ConfigChanged arrives before checking onboarding.
            if first_launch {
                let rt_later = rt.clone();
                glib::idle_add_local_once(move || {
                    let needs_onboarding = rt_later.state.borrow().needs_onboarding();
                    if needs_onboarding {
                        rt_later.onboarding.present();
                    } else {
                        // Do not steal keyboard focus from the user's active window on launch.
                        rt_later.panel.show(false);
                        rt_later.state.borrow_mut().panel_visible = true;
                        rt_later.backend.send(Command::Activate);
                    }
                    rt_later.render_all();
                    rt_later.report_own_windows();
                });
            } else {
                rt.panel.show(true);
                rt.state.borrow_mut().panel_visible = true;
                rt.backend.send(Command::Activate);
                rt.render_all();
                rt.report_own_windows();
            }
        }
        CliAction::Toggle => {
            if rt.panel.is_visible() {
                rt.panel.hide();
                rt.state.borrow_mut().panel_visible = false;
                if rt.state.borrow().session == SessionState::Idle {
                    rt.backend.send(Command::Deactivate);
                }
            } else {
                rt.panel.show(true);
                rt.state.borrow_mut().panel_visible = true;
                rt.backend.send(Command::Activate);
            }
            rt.render_all();
            rt.report_own_windows();
        }
        CliAction::Stop => {
            rt.backend.send(Command::Stop);
        }
        CliAction::Ask(text) => {
            rt.panel.show(false);
            rt.state.borrow_mut().panel_visible = true;
            rt.backend.send(Command::Instruct { text });
            rt.render_all();
            rt.report_own_windows();
        }
        CliAction::Settings => {
            rt.render_all();
            rt.settings.present();
            rt.report_own_windows();
        }
        CliAction::Help | CliAction::Version => {}
    }
}
