use std::{sync::Arc, time::Instant};

use crate::geometry::{DisplayId, Point};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    /// Byte order B, G, R, A. Alpha is ignored: a screen is opaque.
    Bgra8,
    /// Byte order R, G, B, A. Alpha is ignored.
    Rgba8,
}

/// One captured picture of one display. Cheap to clone.
#[derive(Clone)]
pub struct Frame {
    pub display: DisplayId,
    /// Increases by at least one per frame of the same display.
    pub seq: u64,
    pub captured_at: Instant,
    /// Physical pixels.
    pub width: u32,
    pub height: u32,
    /// Bytes per row, which may exceed `width * 4`.
    pub stride: u32,
    pub format: PixelFormat,
    pub data: Arc<[u8]>,
    /// Pointer position in logical coordinates, when the capture source reports it.
    pub cursor: Option<Point>,
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print pixels: they are the user's screen.
        write!(f, "Frame(display {}, #{}, {}x{})", self.display, self.seq, self.width, self.height)
    }
}

/// An image ready to send to a model.
#[derive(Clone, PartialEq, Eq)]
pub struct EncodedImage {
    pub mime: &'static str,
    pub width: u32,
    pub height: u32,
    pub data: Arc<[u8]>,
}

impl std::fmt::Debug for EncodedImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "EncodedImage({}, {}x{}, {} bytes)", self.mime, self.width, self.height, self.data.len())
    }
}
