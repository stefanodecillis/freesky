//! A square to draw on, with the origin in its middle and 112 units to a side, whatever its size.

use std::f32::consts::TAU;

use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path, PathBuilder, Pixmap,
    PremultipliedColorU8, RadialGradient, Shader, SpreadMode, Stroke, Transform,
};

pub const UNITS: f32 = 112.0;

pub type Point = (f32, f32);
pub type Rgb = (u8, u8, u8);

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn polar(angle: f32, radius: f32) -> Point {
    (angle.cos() * radius, angle.sin() * radius)
}

fn color((r, g, b): Rgb, alpha: f32) -> Color {
    let part = |value: u8| f32::from(value) / 255.0;
    Color::from_rgba(part(r), part(g), part(b), alpha.clamp(0.0, 1.0)).unwrap_or(Color::TRANSPARENT)
}

fn stops(stops: &[(f32, Rgb, f32)]) -> Vec<GradientStop> {
    stops.iter().map(|&(at, rgb, alpha)| GradientStop::new(at, color(rgb, alpha))).collect()
}

/// `(from, to)`: the circles between which the colours change.
pub fn radial(from: (Point, f32), to: (Point, f32), colors: &[(f32, Rgb, f32)]) -> Shader<'static> {
    RadialGradient::new(from.0.into(), from.1, to.0.into(), to.1, stops(colors), SpreadMode::Pad, Transform::identity())
        .unwrap_or(Shader::SolidColor(Color::TRANSPARENT))
}

pub fn linear(from: Point, to: Point, colors: &[(f32, Rgb, f32)]) -> Shader<'static> {
    LinearGradient::new(from.into(), to.into(), stops(colors), SpreadMode::Pad, Transform::identity())
        .unwrap_or(Shader::SolidColor(Color::TRANSPARENT))
}

fn line(points: &[Point], closed: bool) -> Option<Path> {
    let (&first, rest) = points.split_first()?;
    let mut path = PathBuilder::new();
    path.move_to(first.0, first.1);
    rest.iter().for_each(|&(x, y)| path.line_to(x, y));
    if closed {
        path.close();
    }
    path.finish()
}

/// What an object is made of. All of them are bodies of coloured glass with a bright rim, so that
/// they belong together and can be seen on a white page as well as on a dark desktop.
pub struct Glass {
    pub rim: Rgb,
    /// How far the light of the rim reaches inwards.
    pub reach: f32,
    pub light: Rgb,
    pub deep: Rgb,
    /// Where the light comes from.
    pub from: Point,
    pub opacity: f32,
}

pub struct Canvas {
    pixmap: Pixmap,
    scale: f32,
    transform: Transform,
}

impl Canvas {
    /// `size` in pixels, at least 1.
    pub fn new(size: u32) -> Self {
        let pixmap = Pixmap::new(size.max(1), size.max(1)).expect("a size of at least one pixel");
        let scale = size as f32 / UNITS;
        let middle = size as f32 / 2.0;
        Self { pixmap, scale, transform: Transform::from_row(scale, 0.0, 0.0, scale, middle, middle) }
    }

    pub fn into_pixels(self) -> Vec<u8> {
        self.pixmap.take()
    }

    /// Draws the rest larger or smaller, and moved.
    pub fn place(&mut self, larger: f32, (x, y): Point) {
        self.transform = self.transform.pre_translate(x, y).pre_scale(larger, larger);
        self.scale *= larger;
    }

    /// Asks for the colour of every pixel by itself, multiplied by the opacity, which comes last. What was there is gone.
    /// Places go from -1 to 1, with y upwards, and the other number is how many pixels there are to a side.
    pub fn paint(&mut self, color: impl Fn([f32; 2], f32) -> [f32; 4]) {
        let size = self.pixmap.width();
        let wide = size as f32;
        for (n, pixel) in self.pixmap.pixels_mut().iter_mut().enumerate() {
            let (x, y) = ((n as u32 % size) as f32 + 0.5, (n as u32 / size) as f32 + 0.5);
            let [red, green, blue, all] =
                color([x * 2.0 / wide - 1.0, 1.0 - y * 2.0 / wide], wide).map(|part| (part * 255.0).round() as u8);
            let color = PremultipliedColorU8::from_rgba(red.min(all), green.min(all), blue.min(all), all);
            *pixel = color.expect("no colour is above the opacity");
        }
    }

    /// `inside` says how deep a place lies in the body, in units; it is negative outside.
    pub fn body(&mut self, glass: &Glass, inside: impl Fn(f32, f32) -> f32) {
        let size = self.pixmap.width();
        let Some(back) = self.transform.invert() else { return };
        let length = glass.from.0.hypot(glass.from.1).max(0.001);
        for (n, pixel) in self.pixmap.pixels_mut().iter_mut().enumerate() {
            let mut at = tiny_skia::Point::from_xy((n as u32 % size) as f32 + 0.5, (n as u32 / size) as f32 + 0.5);
            back.map_point(&mut at);
            let depth = inside(at.x, at.y);
            // A soft shadow, or the pale rim would be lost on a white page.
            let shade = 0.20 * (1.0 + depth.min(0.0) / 7.0).max(0.0).powi(2);
            let cover = (depth * self.scale + 0.5).clamp(0.0, 1.0);
            if cover <= 0.0 && shade <= 0.0 {
                continue;
            }
            let lit = (at.x * glass.from.0 + at.y * glass.from.1) / (length * length);
            let lit = smooth(-1.0, 1.0, lit);
            let rim = 1.0 - smooth(0.0, glass.reach, depth);
            let mix = |deep: u8, light: u8, edge: u8| {
                let inner = lerp(f32::from(deep), f32::from(light), lit);
                lerp(inner, f32::from(edge), rim * 0.86) / 255.0
            };
            // Over what is there already.
            let alpha = glass.opacity * cover;
            let left = (1.0 - alpha) * (1.0 - shade);
            let part = |value: f32, under: u8| (value * alpha * 255.0 + f32::from(under) * left).round() as u8;
            let red = part(mix(glass.deep.0, glass.light.0, glass.rim.0), pixel.red());
            let green = part(mix(glass.deep.1, glass.light.1, glass.rim.1), pixel.green());
            let blue = part(mix(glass.deep.2, glass.light.2, glass.rim.2), pixel.blue());
            let all = ((alpha + (1.0 - alpha) * shade) * 255.0 + f32::from(pixel.alpha()) * left).round() as u8;
            let color = PremultipliedColorU8::from_rgba(red.min(all), green.min(all), blue.min(all), all);
            *pixel = color.expect("no colour is above the opacity");
        }
    }

    pub fn fill(&mut self, points: &[Point], shader: Shader<'_>) {
        let Some(path) = line(points, true) else { return };
        let paint = Paint { shader, anti_alias: true, ..Paint::default() };
        self.pixmap.fill_path(&path, &paint, FillRule::Winding, self.transform, None);
    }

    pub fn stroke_with(&mut self, points: &[Point], shader: Shader<'_>, width: f32, closed: bool) {
        let Some(path) = line(points, closed) else { return };
        let paint = Paint { shader, anti_alias: true, ..Paint::default() };
        let stroke = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Stroke::default() };
        self.pixmap.stroke_path(&path, &paint, &stroke, self.transform, None);
    }

    pub fn stroke(&mut self, points: &[Point], rgb: Rgb, alpha: f32, width: f32, closed: bool) {
        self.stroke_with(points, Shader::SolidColor(color(rgb, alpha)), width, closed);
    }

    pub fn ring(&mut self, radius: f32, rgb: Rgb, alpha: f32, width: f32) {
        let points: Vec<Point> = (0..64).map(|n| polar(n as f32 / 64.0 * TAU, radius)).collect();
        self.stroke(&points, rgb, alpha, width, true);
    }

    pub fn dot(&mut self, (x, y): Point, radius: f32, rgb: Rgb, alpha: f32) {
        let Some(circle) = PathBuilder::from_circle(x, y, radius) else { return };
        let shader = Shader::SolidColor(color(rgb, alpha));
        let paint = Paint { shader, anti_alias: true, ..Paint::default() };
        self.pixmap.fill_path(&circle, &paint, FillRule::Winding, self.transform, None);
    }

    pub fn glow(&mut self, at: Point, radius: f32, rgb: Rgb, alpha: f32) {
        let Some(circle) = PathBuilder::from_circle(at.0, at.1, radius) else { return };
        let fades = [(0.0, rgb, alpha), (0.24, rgb, alpha * 0.68), (0.62, rgb, alpha * 0.18), (1.0, rgb, 0.0)];
        let paint = Paint { shader: radial((at, 0.0), (at, radius), &fades), anti_alias: true, ..Paint::default() };
        self.pixmap.fill_path(&circle, &paint, FillRule::Winding, self.transform, None);
    }
}
