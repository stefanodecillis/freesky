//! Which Wayland session is meant: the user's, in which FreeSky was started, or one that it has started
//! itself, see [`crate::own`]. The environment of the process always describes the user's.

use std::{os::unix::net::UnixStream, path::PathBuf, process::Command, sync::Arc};

use atspi::AccessibilityConnection;
use wayland_client::Connection;

use crate::error::{Context, Result, failed};

/// Tells a program that it runs on the agent's own desktop. FreeSky itself refuses to start there.
pub const MARK: &str = "FREESKY_OWN_DESKTOP";

#[derive(Clone)]
pub enum Session {
    Users,
    Own(Arc<Own>),
}

/// How to reach a session of our own.
pub struct Own {
    pub wayland: PathBuf,
    pub sway: PathBuf,
    /// The address of its session bus.
    pub bus: String,
    /// Holds all its sockets, and nothing of the user's.
    pub directory: PathBuf,
}

/// What belongs to the user's desktop. A program that finds it opens there, or talks to what runs there.
const USERS: &[&str] = &[
    "AT_SPI_BUS_ADDRESS",
    "DESKTOP_STARTUP_ID",
    "DISPLAY",
    "GDK_BACKEND",
    "GNOME_DESKTOP_SESSION_ID",
    "HYPRLAND_INSTANCE_SIGNATURE",
    "I3SOCK",
    "KDE_FULL_SESSION",
    "KDE_SESSION_VERSION",
    "SESSION_MANAGER",
    "WAYLAND_SOCKET",
    "XAUTHORITY",
    "XDG_ACTIVATION_TOKEN",
];

impl Session {
    pub fn is_own(&self) -> bool {
        matches!(self, Self::Own(_))
    }

    pub fn wayland(&self) -> Result<Connection> {
        match self {
            Self::Users => Connection::connect_to_env().context("could not reach the compositor"),
            Self::Own(own) => {
                let stream = UnixStream::connect(&own.wayland).context("could not reach the compositor")?;
                Connection::from_socket(stream).context("could not reach the compositor")
            }
        }
    }

    pub async fn bus(&self) -> zbus::Result<zbus::Connection> {
        match self {
            Self::Users => zbus::Connection::session().await,
            Self::Own(own) => zbus::connection::Builder::address(own.bus.as_str()).build().await,
        }
    }

    pub fn sway(&self) -> Option<PathBuf> {
        match self {
            Self::Users => std::env::var_os("SWAYSOCK").map(PathBuf::from),
            Self::Own(own) => Some(own.sway.clone()),
        }
    }

    pub async fn accessibility(&self) -> Option<AccessibilityConnection> {
        if !self.is_own() {
            return AccessibilityConnection::new().await.ok();
        }
        let bus = self.bus().await.ok()?;
        let name = Some("org.a11y.Bus");
        let answer = bus.call_method(name, "/org/a11y/bus", name, "GetAddress", &()).await.ok()?;
        let address: String = answer.body().deserialize().ok()?;
        AccessibilityConnection::from_address(address.parse().ok()?).await.ok()
    }

    /// Programs describe themselves only if this was on before they started.
    pub async fn enable_accessibility(&self) -> Result<()> {
        let missing = |_| failed("accessibility could not be turned on. Is at-spi2-core installed?");
        if !self.is_own() {
            return atspi::connection::set_session_accessibility(true).await.map_err(missing);
        }
        let bus = self.bus().await.context("could not reach the session bus")?;
        let status = zbus::Proxy::new(&bus, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Status").await;
        let status = status.context("could not reach the session bus")?;
        status.set_property("IsEnabled", true).await.map_err(|error| failed(format!("accessibility: {error}")))
    }

    /// Makes a program open in this session.
    pub fn lead(&self, command: &mut Command) {
        let Self::Own(own) = self else { return };
        for name in USERS {
            command.env_remove(name);
        }
        command
            .env("WAYLAND_DISPLAY", &own.wayland)
            .env("SWAYSOCK", &own.sway)
            .env("DBUS_SESSION_BUS_ADDRESS", &own.bus)
            .env("XDG_CURRENT_DESKTOP", "sway")
            .env("XDG_SESSION_DESKTOP", "sway")
            .env("XDG_SESSION_TYPE", "wayland")
            .env("ELECTRON_OZONE_PLATFORM_HINT", "wayland")
            .env("MOZ_ENABLE_WAYLAND", "1")
            .env("QT_QPA_PLATFORM", "wayland")
            // Two programs that write the same settings would be in each other's way.
            .env("GSETTINGS_BACKEND", "memory")
            .env("GTK_USE_PORTAL", "0")
            // The user hears nothing of it, and it hears nothing of them.
            .env("PULSE_SERVER", format!("unix:{}", own.directory.join("no-sound").display()))
            .env("PIPEWIRE_RUNTIME_DIR", &own.directory)
            .env(MARK, own.directory.file_name().unwrap_or_default());
    }
}
