//! The user's desktop, and beside it one that only the agent uses: a second Sway without a screen, with a
//! session bus of its own.
//!
//! Nothing is shared but the user's files. Its applications know nothing of the user's session, and have
//! neither sound nor passwords. What was started ends with us, whatever happens to us.

use std::{
    fs,
    os::unix::{fs::DirBuilderExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc as std_mpsc,
    },
    time::{Duration, Instant},
};

use async_trait::async_trait;
use freesky_api::{
    DisplayInfo, Frame, Point,
    platform::{
        Capabilities, CaptureOptions, Desktop, Element, HumanActivity, InputEvent, Permission, PermissionStatus,
        Platform, WindowInfo,
    },
};
use rustix::process::{Pid, Signal, kill_process, kill_process_group};
use tokio::sync::{broadcast, mpsc};

use crate::{
    apps,
    error::{Context, Result, failed, unsupported},
    platform::{LinuxPlatform, named},
    session::{MARK, Own, Session},
    windows::{Windows, sway::Sway},
};

/// Large enough for any application, small enough to be read without being shrunk.
const SIZE: &str = "1280x800";
/// Tabs, so that each application has all of the space and the agent sees which others there are. No key
/// belongs to Sway, and what opens gets the keyboard.
const CONFIG: &str = "\
xwayland disable
workspace_layout tabbed
default_border none
default_floating_border none
focus_on_window_activation focus
focus_follows_mouse no
mouse_warping none
";
const START_LIMIT: Duration = Duration::from_secs(8);
/// The core waits for 15 seconds.
const WINDOW_LIMIT: Duration = Duration::from_secs(11);
/// A program that has ended may have handed over to another, which still needs a moment.
const AFTER_END: Duration = Duration::from_secs(5);
/// Applications are asked to close first.
const CLOSE_LIMIT: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(20);
const DIRECTORY: &str = "freesky-desktop-";

/// Everything FreeSky needs from Linux, on whichever desktop the agent is.
pub struct LinuxDesktops {
    app_id: String,
    user: Arc<LinuxPlatform>,
    own: tokio::sync::Mutex<Option<Private>>,
    here: RwLock<Arc<LinuxPlatform>>,
    own_desktop: bool,
}

/// The agent's desktop, while it runs.
struct Private {
    platform: Arc<LinuxPlatform>,
    sway: Sway,
    /// Dropping it ends everything.
    keeper: Keeper,
}

impl LinuxDesktops {
    /// See [`LinuxPlatform::connect`].
    pub async fn connect(app_id: &str) -> Result<Self> {
        let user = Arc::new(LinuxPlatform::connect(app_id).await?);
        // Nobody waits for that. Usually there is nothing.
        tokio::task::spawn_blocking(|| runtime().iter().for_each(|runtime| sweep(runtime)));
        let own_desktop = apps::on_path("sway") && apps::on_path("dbus-daemon");
        let here = RwLock::new(user.clone());
        Ok(Self { app_id: app_id.into(), user, own: tokio::sync::Mutex::default(), here, own_desktop })
    }

    /// Makes a program open on the desktop where the agent is now.
    pub fn lead(&self, command: &mut Command) {
        self.here().session().lead(command);
    }

    fn here(&self) -> Arc<LinuxPlatform> {
        self.here.read().unwrap().clone()
    }

    fn go(&self, to: &Arc<LinuxPlatform>) {
        *self.here.write().unwrap() = to.clone();
    }

    fn is_away(&self) -> bool {
        !Arc::ptr_eq(&*self.here.read().unwrap(), &self.user)
    }

    async fn create(&self) -> Result<Private> {
        let (keeper, own) = tokio::task::spawn_blocking(Keeper::start).await.context("could not start")??;
        let session = Session::Own(Arc::new(own));
        let connect = async {
            // Before anything runs there that would have to know.
            session.enable_accessibility().await?;
            let sway = session.sway().and_then(Sway::at).ok_or_else(|| failed("Sway does not answer"))?;
            Ok((Arc::new(LinuxPlatform::connect_to(session.clone(), &self.app_id).await?), sway))
        };
        match connect.await {
            Ok((platform, sway)) => Ok(Private { platform, sway, keeper }),
            Err(error) => {
                put_away(keeper).await;
                Err(error)
            }
        }
    }

    /// Starts an application on the agent's desktop and waits until it can be seen there.
    async fn open_there(&self, name: &str) -> Result<()> {
        let platform = self.here();
        let installed = platform.look_for_apps().await?;
        let app = named(&installed, name)?;
        if platform.bring_forward(app, &installed).await {
            return Ok(());
        }
        if app.is_boxed() {
            return Err(unsupported(format!(
                "{} is a Flatpak or a Snap, and those open only on the user's desktop. Use it there, or another \
                 application here",
                app.name
            )));
        }
        let known: Vec<String> = windows_of(&platform).into_iter().map(|window| window.id).collect();
        let mut ended = apps::launch(app, &app.apart(&profiles())?, platform.session(), None)?;
        let began = Instant::now();
        let mut until = began + WINDOW_LIMIT;
        loop {
            if windows_of(&platform).iter().any(|window| !known.contains(&window.id)) {
                return Ok(());
            }
            if ended.try_recv().is_ok() {
                until = until.min(Instant::now() + AFTER_END);
            }
            if Instant::now() >= until {
                return Err(failed(format!(
                    "{} opened no window on your own desktop. It is probably open on the user's desktop already, and what \
                     you wanted has opened there. Use it there, or another application here",
                    app.name
                )));
            }
            tokio::time::sleep(POLL).await;
        }
    }
}

/// Dropping one of these waits until its programs have ended.
async fn put_away<T: Send + 'static>(what: T) {
    let _ = tokio::task::spawn_blocking(move || drop(what)).await;
}

fn windows_of(platform: &LinuxPlatform) -> Vec<crate::windows::Window> {
    platform.list_windows().unwrap_or_default()
}

/// The agent's browsers keep their own bookmarks and sign-ins here, from one task to the next.
fn profiles() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local/share"));
    data.join("freesky/own-desktop")
}

#[async_trait]
impl Platform for LinuxDesktops {
    fn capabilities(&self) -> Capabilities {
        Capabilities { own_desktop: self.own_desktop, ..self.user.capabilities() }
    }

    async fn permission(&self, permission: Permission) -> PermissionStatus {
        self.user.permission(permission).await
    }

    async fn request_permission(&self, permission: Permission) -> Result<PermissionStatus> {
        self.user.request_permission(permission).await
    }

    async fn displays(&self) -> Result<Vec<DisplayInfo>> {
        self.here().displays().await
    }

    async fn start_capture(&self, options: CaptureOptions) -> Result<mpsc::Receiver<Frame>> {
        self.here().start_capture(options).await
    }

    async fn stop_capture(&self) {
        self.here().stop_capture().await;
        // The portal keeps the user's screen open for as long as the session may need it.
        if self.is_away() {
            self.user.stop_capture().await;
        }
    }

    async fn pause_capture(&self) {
        self.here().pause_capture().await;
    }

    async fn input(&self, event: InputEvent) -> Result<()> {
        self.here().input(event).await
    }

    async fn release_all(&self) {
        self.here().release_all().await;
    }

    fn human_activity(&self) -> broadcast::Receiver<HumanActivity> {
        self.user.human_activity()
    }

    async fn active_window(&self) -> Option<WindowInfo> {
        self.here().active_window().await
    }

    async fn window_at(&self, at: Point) -> Option<WindowInfo> {
        self.here().window_at(at).await
    }

    async fn element_at(&self, at: Point) -> Option<Element> {
        self.here().element_at(at).await
    }

    async fn focused_element(&self) -> Option<Element> {
        self.here().focused_element().await
    }

    async fn elements(&self, limit: usize) -> Vec<Element> {
        self.here().elements(limit).await
    }

    async fn open_app(&self, name: &str) -> Result<()> {
        if self.is_away() { self.open_there(name).await } else { self.user.open_app(name).await }
    }

    async fn switch_desktop(&self, to: Desktop) -> Result<()> {
        if to == Desktop::User {
            self.go(&self.user);
            return Ok(());
        }
        if !self.own_desktop {
            return Err(unsupported("a desktop of its own needs Sway, which is not installed"));
        }
        let mut own = self.own.lock().await;
        // The keeper looks only now and then.
        if let Some(ended) = own.take_if(|own| own.keeper.has_ended() || own.sway.version().is_none()) {
            put_away(ended).await;
        }
        if own.is_none() {
            *own = Some(self.create().await?);
        }
        self.go(&own.as_ref().expect("just made").platform);
        Ok(())
    }

    async fn close_own_desktop(&self) {
        self.go(&self.user);
        let Some(own) = self.own.lock().await.take() else { return };
        for window in own.sway.list().unwrap_or_default() {
            own.sway.close(&window.id);
        }
        let until = Instant::now() + CLOSE_LIMIT;
        while Instant::now() < until && own.sway.list().is_some_and(|open| !open.is_empty()) {
            tokio::time::sleep(POLL).await;
        }
        put_away(own).await;
    }
}

/// Keeps Sway and the bus running until it is dropped.
struct Keeper {
    stop: std_mpsc::Sender<()>,
    ended: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Keeper {
    fn start() -> Result<(Self, Own)> {
        let runtime = runtime().ok_or_else(|| failed("no runtime folder"))?;
        // The one before may still be on its way out, and takes everything along that has its name.
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let directory = runtime.join(format!("{DIRECTORY}{}-{count}", std::process::id()));
        let own = Own {
            // Sway takes the first name that is free, and in this folder that is the first there is.
            wayland: directory.join("wayland-1"),
            sway: directory.join("sway.sock"),
            bus: format!("unix:path={}", directory.join("bus").display()),
            directory: directory.clone(),
        };
        let (stop, stopped) = std_mpsc::channel();
        let (started, result) = std_mpsc::sync_channel(1);
        let ended = Arc::new(AtomicBool::new(false));
        let thread = std::thread::Builder::new().name("freesky-desktop".into()).spawn({
            let ended = ended.clone();
            move || {
                let mut running = Vec::new();
                let begun = begin(&directory, &mut running);
                let is_running = begun.is_ok();
                let _ = started.send(begun);
                while is_running
                    && stopped.recv_timeout(Duration::from_millis(200)) == Err(std_mpsc::RecvTimeoutError::Timeout)
                    && running.iter_mut().all(|child| matches!(child.try_wait(), Ok(None)))
                {}
                ended.store(true, Ordering::SeqCst);
                finish(&directory, running);
            }
        });
        let keeper = Self { stop, ended, thread: Some(thread.context("could not start a thread")?) };
        result.recv().context("could not start")??;
        Ok((keeper, own))
    }

    fn has_ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn runtime() -> Option<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
}

fn begin(directory: &Path, running: &mut Vec<Child>) -> Result<()> {
    let _ = fs::remove_dir_all(directory);
    fs::DirBuilder::new().mode(0o700).create(directory).context("could not make a folder")?;
    let config = directory.join("sway.conf");
    fs::write(&config, format!("output * resolution {SIZE} scale 1\n{CONFIG}")).context("could not write")?;
    let bus = directory.join("bus.conf");
    fs::write(&bus, bus_config(directory)?).context("could not write")?;

    let mut daemon = Command::new("dbus-daemon");
    daemon.arg(format!("--config-file={}", bus.display())).arg("--nofork");
    // What the bus starts belongs there as well.
    let own = Own {
        wayland: directory.join("wayland-1"),
        sway: directory.join("sway.sock"),
        bus: format!("unix:path={}", directory.join("bus").display()),
        directory: directory.into(),
    };
    let session = Session::Own(Arc::new(own));
    session.lead(&mut daemon);
    running.push(tied(&daemon).context("could not start dbus-daemon")?);

    let mut sway = Command::new("sway");
    session.lead(&mut sway);
    // It checks for Nvidia's driver even if it draws without any.
    sway.arg("--unsupported-gpu").arg("--config").arg(&config);
    sway.env_remove("WAYLAND_DISPLAY")
        .env("WLR_BACKENDS", "headless")
        .env("WLR_LIBINPUT_NO_DEVICES", "1")
        .env("WLR_RENDERER", "pixman");
    running.push(tied(&sway).context("could not start Sway")?);

    let until = Instant::now() + START_LIMIT;
    loop {
        if directory.join("bus").exists()
            && directory.join("wayland-1").exists()
            && Sway::at(directory.join("sway.sock")).is_some()
        {
            return Ok(());
        }
        if running.iter_mut().any(|child| !matches!(child.try_wait(), Ok(None))) {
            return Err(failed("Sway or its session bus ended at once"));
        }
        if Instant::now() >= until {
            return Err(failed("Sway did not get ready"));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Ends the program it is given as soon as its input ends, and ends with it.
const GUARD: &str = r#"exec 3<&0; "$@" 3<&- & child=$!; { read _ <&3; kill $child; } & wait $child"#;

/// Starts a program that ends with us, however that comes about: the kernel closes the pipe. It has a signal
/// for the death of a parent too, but not for a program with file capabilities, and Arch Linux gives Sway one.
fn tied(command: &Command) -> std::io::Result<Child> {
    let mut guard = Command::new("sh");
    guard.args(["-c", GUARD, "freesky-guard"]).arg(command.get_program()).args(command.get_args());
    for (name, value) in command.get_envs() {
        match value {
            Some(value) => guard.env(name, value),
            None => guard.env_remove(name),
        };
    }
    guard.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    // SAFETY: setsid is async-signal-safe and touches no memory of ours.
    unsafe { guard.pre_exec(|| rustix::process::setsid().map(drop).map_err(Into::into)) };
    guard.spawn()
}

/// A bus on which programs find each other, and nothing that keeps the user's settings, passwords or files:
/// a second one of those would write to the same places as the first.
fn bus_config(directory: &Path) -> Result<String> {
    const ACCESSIBILITY: &str = "org.a11y.Bus.service";
    let service = apps::data_dirs().into_iter().map(|dir| dir.join("dbus-1/services").join(ACCESSIBILITY));
    let service = service
        .filter_map(|path| fs::read_to_string(path).ok())
        .next()
        .ok_or_else(|| failed("at-spi2-core is not installed"))?;
    let services = directory.join("services");
    fs::create_dir(&services).context("could not make a folder")?;
    fs::write(services.join(ACCESSIBILITY), service).context("could not write")?;
    Ok(format!(
        "<busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth>\
         <servicedir>{}</servicedir><policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
         <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
        directory.join("bus").display(),
        services.display()
    ))
}

fn finish(directory: &Path, mut running: Vec<Child>) {
    // The bus came first and goes last.
    while let Some(mut child) = running.pop() {
        let group = Pid::from_child(&child);
        drop(child.stdin.take());
        let until = Instant::now() + Duration::from_secs(1);
        while matches!(child.try_wait(), Ok(None)) {
            if Instant::now() >= until {
                let _ = kill_process_group(group, Signal::KILL);
                let _ = child.wait();
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    end_marked(directory);
    let _ = fs::remove_dir_all(directory);
}

/// Without their display most programs end by themselves. The others were started from a terminal there.
fn end_marked(directory: &Path) {
    let Some(name) = directory.file_name() else { return };
    let mark = [MARK.as_bytes(), b"=", name.as_encoded_bytes()].concat();
    let ours = || {
        let processes = fs::read_dir("/proc").into_iter().flatten().flatten();
        processes
            .filter(|process| {
                let environment = fs::read(process.path().join("environ")).unwrap_or_default();
                environment.split(|byte| *byte == 0).any(|entry| entry == mark)
            })
            .filter_map(|process| Pid::from_raw(process.file_name().to_str()?.parse().ok()?))
            .collect::<Vec<_>>()
    };
    for (signal, wait) in [(Signal::TERM, 500), (Signal::KILL, 200)] {
        let until = Instant::now() + Duration::from_millis(wait);
        for pid in ours() {
            let _ = kill_process(pid, signal);
        }
        while !ours().is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Takes away what is left of a FreeSky that was killed.
fn sweep(runtime: &Path) {
    for entry in fs::read_dir(runtime).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let pid = |name: &str| name.strip_prefix(DIRECTORY)?.split('-').next()?.parse::<u32>().ok();
        let Some(pid) = name.to_str().and_then(pid) else {
            continue;
        };
        if pid != std::process::id() && !Path::new(&format!("/proc/{pid}")).exists() {
            end_marked(&entry.path());
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}
