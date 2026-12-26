//! Draws the animations on light and dark, as large as they are in the bar (twice, for the eye) or
//! larger, to look at after a change: `cargo run -p freesky-motion --example look -- 128 look.png`

use freesky_motion::{FRAMES, WorkingAnimation, picture};
use tiny_skia::{Color, IntSize, Pixmap, PixmapPaint, Transform};

const STEPS: u32 = 8;

fn main() {
    let mut arguments = std::env::args().skip(1);
    let size: u32 = arguments.next().and_then(|size| size.parse().ok()).unwrap_or(128);
    let to = arguments.next().unwrap_or_else(|| "look.png".into());
    let grounds = [Color::WHITE, Color::from_rgba8(118, 124, 134, 255), Color::from_rgba8(28, 28, 32, 255)];
    let mut sheet = Pixmap::new(size * STEPS, size * (WorkingAnimation::ALL.len() * grounds.len()) as u32).unwrap();
    for (row, (animation, ground)) in
        WorkingAnimation::ALL.into_iter().flat_map(|one| grounds.map(|ground| (one, ground))).enumerate()
    {
        for step in 0..STEPS {
            let pixels = picture(animation, step * FRAMES / STEPS, size);
            let mut cell = Pixmap::new(size, size).unwrap();
            cell.fill(ground);
            let picture = Pixmap::from_vec(pixels, IntSize::from_wh(size, size).unwrap()).unwrap();
            let paint = PixmapPaint::default();
            cell.draw_pixmap(0, 0, picture.as_ref(), &paint, Transform::identity(), None);
            let (x, y) = ((step * size) as i32, (row as u32 * size) as i32);
            sheet.draw_pixmap(x, y, cell.as_ref(), &paint, Transform::identity(), None);
        }
    }
    sheet.save_png(&to).unwrap();
}
