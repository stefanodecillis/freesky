use freesky_api::{Point, Rect};

use crate::layout::Output;

/// What a capture has to know about the rest of the desktop.
pub trait Scene: Send + 'static {
    fn output(&self, id: u32) -> Option<Output>;
    /// Whether this display is to be recorded at all.
    fn shows(&self, _id: u32) -> bool {
        true
    }
    /// Areas that must not be shown, in logical coordinates. `None` if nothing may be
    /// shown at all, or if that cannot be told right now.
    fn excluded(&self) -> Option<Vec<Rect>>;
    fn cursor(&self) -> Option<Point>;
}
