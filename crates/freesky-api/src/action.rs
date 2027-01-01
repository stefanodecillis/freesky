//! What the agent may do to the desktop.

use serde::{Deserialize, Serialize};

use crate::geometry::{Point, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    #[default]
    Left,
    Middle,
    Right,
}

/// A validated request in logical desktop coordinates. Models never produce this
/// directly: the core parses their tool calls and converts coordinates first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Move {
        to: Point,
    },
    Click {
        at: Point,
        #[serde(default)]
        button: MouseButton,
        /// 1 to 3.
        count: u8,
        /// Key names held during the click, see [`crate::platform::KEY_NAMES`].
        #[serde(default)]
        modifiers: Vec<String>,
    },
    Drag {
        from: Point,
        to: Point,
    },
    /// Positive `dy` moves the content up (reads further down). Units are wheel notches.
    Scroll {
        at: Point,
        dx: f64,
        dy: f64,
    },
    Type {
        text: String,
    },
    /// Pressed together, in order, then released in reverse.
    Keypress {
        keys: Vec<String>,
    },
    /// At most this long: it ends as soon as the screen has changed and stands still again.
    Wait {
        ms: u32,
        /// All of it, because the time itself is meant.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        exact: bool,
    },
    /// Launch or focus an application by name, without looking for its icon.
    OpenApp {
        name: String,
    },
    Highlight {
        bounds: Rect,
        label: Option<String>,
    },
    Arrow {
        from: Point,
        to: Point,
        label: Option<String>,
    },
    Annotate {
        at: Point,
        text: String,
    },
    ClearOverlays,
}

impl Action {
    /// Whether this reaches the desktop, as opposed to only drawing over it.
    pub fn is_input(&self) -> bool {
        !matches!(
            self,
            Self::Wait { .. }
                | Self::Highlight { .. }
                | Self::Arrow { .. }
                | Self::Annotate { .. }
                | Self::ClearOverlays
        )
    }
}

/// What an action would do in the world. Ordered: a later variant is more severe,
/// so combining two opinions is `max`, and a model can only ever raise a risk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    /// Looking, pointing, drawing overlays.
    Observe,
    Navigate,
    Edit,
    /// Sends something to someone else.
    Communicate,
    /// Accepts terms or tracking, signs, or declares something in the user's name.
    Agree,
    /// Destroys data that cannot be brought back.
    Delete,
    Purchase,
    /// Types into a password field or handles a secret.
    Credential,
    /// Changes security settings.
    Security,
    /// Runs something as an administrator.
    Privileged,
}
