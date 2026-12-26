//! What moves above the bar while FreeSky works.
//!
//! Every animation is a loop of [`FRAMES`] pictures, drawn here once and then only shown. So it
//! looks the same on every system, and costs next to nothing while the agent has the computer to
//! itself. The pictures come on one sheet, because that is what windows can show fastest.

mod canvas;
mod objects;

use std::f32::consts::TAU;

use canvas::Canvas;
pub use freesky_api::config::WorkingAnimation;

pub const FRAMES_PER_SECOND: u32 = 30;
pub const FRAMES: u32 = 240;
/// The sheet is read like a page: along the rows, from the top.
pub const COLUMNS: u32 = 16;
pub const ROWS: u32 = FRAMES / COLUMNS;

const BYTES: usize = 4;

/// The bytes of a sheet whose pictures are `size` pixels wide and high.
pub fn sheet_length(size: u32) -> usize {
    (COLUMNS * size) as usize * (ROWS * size) as usize * BYTES
}

/// One picture, as RGBA with the colours multiplied by the opacity.
pub fn picture(animation: WorkingAnimation, frame: u32, size: u32) -> Vec<u8> {
    let mut canvas = Canvas::new(size);
    let turn = (frame % FRAMES) as f32 / FRAMES as f32 * TAU;
    match animation {
        WorkingAnimation::Cloud => objects::cloud(&mut canvas, turn),
        WorkingAnimation::Globe => objects::globe(&mut canvas, turn),
        WorkingAnimation::Crystal => objects::crystal(&mut canvas, turn),
        WorkingAnimation::Eye => objects::eye(&mut canvas, turn),
        WorkingAnimation::Orb => objects::orb(&mut canvas, turn),
    }
    canvas.into_pixels()
}

/// All pictures of an animation. Takes a good part of a second on several threads, so not for the
/// thread that draws the windows. `pixels` must have the [`sheet_length`]; nothing is drawn otherwise.
pub fn draw_sheet(animation: WorkingAnimation, size: u32, pixels: &mut [u8]) -> bool {
    if size == 0 || pixels.len() != sheet_length(size) {
        return false;
    }
    let line = size as usize * BYTES;
    let row_length = line * COLUMNS as usize * size as usize;
    // Never all of the processor: the agent may be about to begin.
    let threads = std::thread::available_parallelism().map_or(1, |all| all.get().div_ceil(2)).min(ROWS as usize);
    let rows = std::sync::Mutex::new(pixels.chunks_exact_mut(row_length).enumerate());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let Some((row, part)) = rows.lock().unwrap().next() else { break };
                    for column in 0..COLUMNS as usize {
                        let frame = (row * COLUMNS as usize + column) as u32;
                        for (y, from) in picture(animation, frame, size).chunks_exact(line).enumerate() {
                            let at = y * line * COLUMNS as usize + column * line;
                            part[at..at + line].copy_from_slice(from);
                        }
                    }
                }
            });
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: u32 = 48;

    fn difference(a: &[u8], b: &[u8]) -> f64 {
        a.iter().zip(b).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / a.len() as f64
    }

    #[test]
    fn it_always_moves_and_the_end_leads_into_the_beginning() {
        for animation in WorkingAnimation::ALL {
            let step = |frame| difference(&picture(animation, frame, SIZE), &picture(animation, frame + 1, SIZE));
            let steps: Vec<f64> = (0..FRAMES - 1).step_by(17).map(step).collect();
            let largest = steps.iter().copied().fold(0.0, f64::max);
            assert!(steps.iter().all(|step| *step > 0.05), "{animation:?} stands still: {steps:?}");
            let seam = step(FRAMES - 1);
            assert!(seam <= largest * 1.3, "{animation:?} jumps by {seam} at its end, else by {largest} at most");
        }
    }

    #[test]
    fn nothing_is_cut_off_at_the_edge() {
        for animation in WorkingAnimation::ALL {
            for frame in (0..FRAMES).step_by(10) {
                let pixels = picture(animation, frame, SIZE);
                let opacity = |x: u32, y: u32| pixels[((y * SIZE + x) as usize) * BYTES + 3];
                let last = SIZE - 1;
                let edge = (0..SIZE).flat_map(|n| [opacity(n, 0), opacity(n, last), opacity(0, n), opacity(last, n)]);
                assert!(edge.max() < Some(26), "{animation:?} touches the edge in picture {frame}");
                assert!(opacity(SIZE / 2, SIZE / 2) > 200, "{animation:?} has nothing in its middle");
            }
        }
    }

    #[test]
    fn the_sheet_holds_every_picture_in_order() {
        let size = 12;
        let mut sheet = vec![0; sheet_length(size)];
        assert!(draw_sheet(WorkingAnimation::Cloud, size, &mut sheet));
        for frame in [0, 1, COLUMNS, FRAMES - 1] {
            let (column, row) = (frame % COLUMNS, frame / COLUMNS);
            let line = (COLUMNS * size) as usize * BYTES;
            let cell: Vec<u8> = (0..size as usize)
                .flat_map(|y| {
                    let from = (row * size) as usize * line + y * line + (column * size) as usize * BYTES;
                    sheet[from..from + size as usize * BYTES].to_vec()
                })
                .collect();
            assert_eq!(cell, picture(WorkingAnimation::Cloud, frame, size), "picture {frame}");
        }
        assert!(!draw_sheet(WorkingAnimation::Cloud, size, &mut sheet[1..]), "a buffer of another size");
    }
}
