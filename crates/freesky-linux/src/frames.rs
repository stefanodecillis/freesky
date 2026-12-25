//! Turning compositor buffers into [`Frame`]s, and handing them over.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
};

use freesky_api::{DisplayId, Frame, PixelFormat, Rect};
use tokio::sync::{Notify, mpsc};

/// A pixel layout a compositor may hand us.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Bgra8,
    Rgba8,
    /// 10 bits a channel, blue lowest: outputs in 10-bit mode.
    Bgr10,
    /// 10 bits a channel, red lowest.
    Rgb10,
    /// Three bytes a pixel, blue first.
    Bgr8,
    /// Three bytes a pixel, red first.
    Rgb8,
}

impl Source {
    pub fn bytes(self) -> usize {
        if matches!(self, Self::Bgr8 | Self::Rgb8) { 3 } else { 4 }
    }

    pub fn output(self) -> PixelFormat {
        match self {
            Self::Bgra8 | Self::Bgr10 | Self::Bgr8 => PixelFormat::Bgra8,
            Self::Rgba8 | Self::Rgb10 | Self::Rgb8 => PixelFormat::Rgba8,
        }
    }

    fn read(self, pixel: &[u8]) -> [u8; 4] {
        match self {
            Self::Bgra8 | Self::Rgba8 => [pixel[0], pixel[1], pixel[2], 255],
            Self::Bgr8 | Self::Rgb8 => [pixel[0], pixel[1], pixel[2], 255],
            Self::Bgr10 | Self::Rgb10 => {
                let word = u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]]);
                [(word >> 2) as u8, (word >> 12) as u8, (word >> 22) as u8, 255]
            }
        }
    }
}

/// A picture still in the compositor's memory.
pub struct Picture<'a> {
    pub data: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub source: Source,
    /// As in `wl_output.transform`.
    pub transform: u32,
    /// The first row in memory is the bottom of the picture.
    pub y_invert: bool,
}

pub struct Upright {
    pub data: Arc<[u8]>,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
}

/// Reuses the memory of frames nobody holds any more: a fresh allocation this large
/// costs as much in page faults as the copy itself.
#[derive(Default)]
pub struct Pool(HashMap<DisplayId, Vec<Arc<[u8]>>>);

impl Pool {
    fn take(&mut self, display: DisplayId, len: usize) -> Arc<[u8]> {
        let free = self.0.entry(display).or_default();
        free.retain(|buffer| buffer.len() == len);
        match free.iter().position(|buffer| Arc::strong_count(buffer) == 1) {
            Some(index) => free.swap_remove(index),
            None => std::iter::repeat_n(0, len).collect(),
        }
    }

    fn keep(&mut self, display: DisplayId, buffer: &Arc<[u8]>) {
        let kept = self.0.entry(display).or_default();
        if kept.len() < 4 {
            kept.push(buffer.clone());
        }
    }

    /// Copies a picture out, the right way up, with `blank` painted black. The areas
    /// are in pixels of the upright picture.
    pub fn copy(&mut self, display: DisplayId, picture: &Picture, blank: &[PixelRect]) -> Option<Upright> {
        let (w, h, bytes) = (picture.width as usize, picture.height as usize, picture.source.bytes());
        let from_stride = picture.stride as usize;
        if w == 0 || h == 0 || from_stride < w * bytes || picture.data.len() < from_stride * (h - 1) + w * bytes {
            return None;
        }
        let (out_w, out_h) = if picture.transform % 2 == 1 { (h, w) } else { (w, h) };
        let plain = matches!(picture.source, Source::Bgra8 | Source::Rgba8) && picture.transform == 0;
        let stride = if plain { from_stride } else { out_w * 4 };
        let mut buffer = self.take(display, stride * out_h);
        let out = Arc::get_mut(&mut buffer).expect("only we hold it");

        let row = |y: usize| {
            let y = if picture.y_invert { h - 1 - y } else { y };
            &picture.data[y * from_stride..][..w * bytes]
        };
        if plain {
            for y in 0..h {
                out[y * stride..][..w * 4].copy_from_slice(row(y));
            }
        } else {
            for y in 0..h {
                for (x, pixel) in row(y).chunks_exact(bytes).enumerate() {
                    let (to_x, to_y) = upright(x, y, w, h, picture.transform);
                    out[to_y * stride + to_x * 4..][..4].copy_from_slice(&picture.source.read(pixel));
                }
            }
        }
        for area in blank {
            area.fill(out, stride, out_w, out_h);
        }
        self.keep(display, &buffer);
        Some(Upright { data: buffer, width: out_w as u32, height: out_h as u32, stride: stride as u32 })
    }
}

/// Where a pixel of an output's own buffer belongs in the upright picture.
fn upright(x: usize, y: usize, w: usize, h: usize, transform: u32) -> (usize, usize) {
    // A flipped output is mirrored left to right after it has been turned.
    let (tx, ty) = match transform % 4 {
        0 => (x, y),
        1 => (h - 1 - y, x),
        2 => (w - 1 - x, h - 1 - y),
        _ => (y, w - 1 - x),
    };
    let width = if transform % 2 == 1 { h } else { w };
    if transform >= 4 { (width - 1 - tx, ty) } else { (tx, ty) }
}

/// Whole pixels, clipped when filled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub x0: i64,
    pub y0: i64,
    pub x1: i64,
    pub y1: i64,
}

impl PixelRect {
    /// Covers `area` (logical, desktop-wide) on a display, rounded outwards.
    pub fn covering(area: Rect, display: Rect, scale: f64) -> Self {
        let low = |value: f64| (value * scale).floor() as i64 - 1;
        let high = |value: f64| (value * scale).ceil() as i64 + 1;
        Self {
            x0: low(area.x - display.x),
            y0: low(area.y - display.y),
            x1: high(area.x + area.w - display.x),
            y1: high(area.y + area.h - display.y),
        }
    }

    fn fill(&self, out: &mut [u8], stride: usize, w: usize, h: usize) {
        let clip = |value: i64, max: usize| value.clamp(0, max as i64) as usize;
        let (x0, x1) = (clip(self.x0, w), clip(self.x1, w));
        for y in clip(self.y0, h)..clip(self.y1, h) {
            if x1 > x0 {
                out[y * stride + x0 * 4..y * stride + x1 * 4].fill(0);
            }
        }
    }
}

#[derive(Default)]
struct Waiting {
    frames: BTreeMap<DisplayId, Frame>,
    closed: bool,
}

#[derive(Default)]
struct Mailbox {
    waiting: Mutex<Waiting>,
    changed: Notify,
}

/// The producing end of a frame stream. Holds one waiting frame per display and
/// replaces it, so a slow reader skips frames instead of falling behind.
pub struct FrameSink(Arc<Mailbox>);

impl FrameSink {
    /// Must be called inside a Tokio runtime. Dropping the sink ends the stream.
    pub fn channel() -> (Self, mpsc::Receiver<Frame>) {
        let mailbox = Arc::new(Mailbox::default());
        let (sender, receiver) = mpsc::channel(1);
        tokio::spawn(forward(mailbox.clone(), sender));
        (Self(mailbox), receiver)
    }

    /// `false` once nobody is reading.
    pub fn push(&self, frame: Frame) -> bool {
        let mut waiting = self.0.waiting.lock().unwrap();
        if waiting.closed {
            return false;
        }
        waiting.frames.insert(frame.display, frame);
        drop(waiting);
        self.0.changed.notify_one();
        true
    }

    pub fn is_closed(&self) -> bool {
        self.0.waiting.lock().unwrap().closed
    }
}

impl Drop for FrameSink {
    fn drop(&mut self) {
        self.0.waiting.lock().unwrap().closed = true;
        self.0.changed.notify_one();
    }
}

async fn forward(mailbox: Arc<Mailbox>, sender: mpsc::Sender<Frame>) {
    loop {
        // Only pick a frame once there is room for it, so that it is the newest.
        let Ok(permit) = sender.reserve().await else { break };
        let frame = loop {
            {
                let mut waiting = mailbox.waiting.lock().unwrap();
                let oldest = waiting.frames.values().min_by_key(|frame| frame.captured_at).map(|frame| frame.display);
                if let Some(display) = oldest {
                    break waiting.frames.remove(&display);
                }
                if waiting.closed {
                    break None;
                }
            }
            tokio::select! {
                () = mailbox.changed.notified() => {}
                () = sender.closed() => break None,
            }
        };
        let Some(frame) = frame else { break };
        permit.send(frame);
    }
    let mut waiting = mailbox.waiting.lock().unwrap();
    waiting.closed = true;
    waiting.frames.clear();
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn picture(data: &[u8], width: u32, height: u32, transform: u32) -> Picture<'_> {
        Picture { data, width, height, stride: width * 4, source: Source::Bgra8, transform, y_invert: false }
    }

    /// The first byte of every pixel, row by row.
    fn firsts(picture: &Upright) -> Vec<Vec<u8>> {
        let rows = picture.data.chunks(picture.stride as usize);
        rows.map(|row| row.chunks(4).take(picture.width as usize).map(|pixel| pixel[0]).collect()).collect()
    }

    fn numbered(count: u8) -> Vec<u8> {
        (1..=count).flat_map(|n| [n, 0, 0, 255]).collect()
    }

    #[test]
    fn rotated_outputs_come_out_upright() {
        // 1 2 3
        // 4 5 6
        let data = numbered(6);
        let turned = |transform| firsts(&Pool::default().copy(1, &picture(&data, 3, 2, transform), &[]).unwrap());
        assert_eq!(turned(0), [[1, 2, 3], [4, 5, 6]]);
        assert_eq!(turned(1), [[4, 1], [5, 2], [6, 3]]);
        assert_eq!(turned(2), [[6, 5, 4], [3, 2, 1]]);
        assert_eq!(turned(3), [[3, 6], [2, 5], [1, 4]]);
        assert_eq!(turned(4), [[3, 2, 1], [6, 5, 4]]);
    }

    #[test]
    fn bottom_up_buffers_are_turned_over() {
        let data = numbered(4);
        let copy = Pool::default().copy(1, &Picture { y_invert: true, ..picture(&data, 2, 2, 0) }, &[]).unwrap();
        assert_eq!(firsts(&copy), [[3, 4], [1, 2]]);
    }

    #[test]
    fn deep_colour_is_reduced_to_eight_bits() {
        let word = ((1023u32 << 20) | (512 << 10) | 4).to_le_bytes();
        let source = Picture { source: Source::Bgr10, ..picture(&word, 1, 1, 0) };
        assert_eq!(&Pool::default().copy(1, &source, &[]).unwrap().data[..], [1, 128, 255, 255]);
    }

    #[test]
    fn truncated_buffers_are_refused() {
        assert!(Pool::default().copy(1, &picture(&[0; 12], 2, 2, 0), &[]).is_none());
    }

    #[test]
    fn excluded_areas_are_black_and_nothing_else_is() {
        let data = [9u8; 10 * 10 * 4];
        let area = PixelRect::covering(Rect::new(102.0, 2.0, 2.0, 2.0), Rect::new(100.0, 0.0, 5.0, 5.0), 2.0);
        assert_eq!(area, PixelRect { x0: 3, y0: 3, x1: 9, y1: 9 });
        let rows = firsts(&Pool::default().copy(1, &picture(&data, 10, 10, 0), &[area]).unwrap());
        for (y, row) in rows.iter().enumerate() {
            for (x, value) in row.iter().enumerate() {
                assert_eq!(*value == 0, (3..9).contains(&x) && (3..9).contains(&y), "{x},{y}");
            }
        }
        // Off the edge, or on another display.
        PixelRect { x0: -5, y0: -5, x1: 50, y1: 50 }.fill(&mut [1; 16], 8, 2, 2);
        PixelRect { x0: 7, y0: 7, x1: 3, y1: 9 }.fill(&mut [1; 16], 8, 2, 2);
    }

    #[test]
    fn a_frame_still_in_use_is_never_overwritten() {
        let mut pool = Pool::default();
        let first = pool.copy(1, &picture(&[1; 16], 2, 2, 0), &[]).unwrap();
        let second = pool.copy(1, &picture(&[2; 16], 2, 2, 0), &[]).unwrap();
        assert_eq!((first.data[0], second.data[0]), (1, 2));
        let address = first.data.as_ptr();
        drop(first);
        assert_eq!(pool.copy(1, &picture(&[3; 16], 2, 2, 0), &[]).unwrap().data.as_ptr(), address, "memory is reused");
    }

    fn frame(display: DisplayId, seq: u64) -> Frame {
        Frame {
            display,
            seq,
            captured_at: Instant::now(),
            width: 1,
            height: 1,
            stride: 4,
            format: PixelFormat::Bgra8,
            data: Arc::new([0; 4]),
            cursor: None,
        }
    }

    #[tokio::test]
    async fn a_slow_reader_gets_the_newest_frame_of_every_display() {
        let (sink, mut receiver) = FrameSink::channel();
        sink.push(frame(1, 1));
        tokio::time::sleep(Duration::from_millis(20)).await;
        for seq in 2..=9 {
            sink.push(frame(1, seq));
            sink.push(frame(2, seq));
        }
        let mut seen = Vec::new();
        for _ in 0..3 {
            let frame = receiver.recv().await.unwrap();
            seen.push((frame.display, frame.seq));
        }
        assert_eq!(seen, [(1, 1), (1, 9), (2, 9)]);
        drop(sink);
        assert!(receiver.recv().await.is_none(), "dropping the source ends the stream");
    }

    #[tokio::test]
    async fn the_source_learns_that_the_reader_left() {
        let (sink, receiver) = FrameSink::channel();
        assert!(sink.push(frame(1, 1)));
        drop(receiver);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(sink.is_closed() && !sink.push(frame(1, 2)));
    }
}
