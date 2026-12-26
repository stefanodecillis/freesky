//! The five objects. `t` runs from 0 to one full turn, and everything in here depends on whole
//! multiples of it, so that the last picture leads into the first.

use std::f32::consts::{PI, TAU};

use crate::canvas::{Canvas, Glass, Point, Rgb, lerp, linear, polar, radial};

const GOLD: Rgb = (255, 155, 37);
const AMBER: Rgb = (255, 191, 79);
const PALE_GOLD: Rgb = (255, 229, 172);
const BLUE: Rgb = (30, 150, 255);
const CYAN: Rgb = (73, 235, 255);
const PALE_BLUE: Rgb = (196, 247, 255);
const WHITE: Rgb = (230, 247, 255);

/// Always the same for the same number, between 0 and 1.
fn chance(n: usize) -> f32 {
    let x = (n as f64 * 127.1 + 311.7).sin() * 43_758.547;
    (x - x.floor()) as f32
}

fn wave(x: f32) -> f32 {
    0.5 + 0.5 * x.sin()
}

/// Around the middle, from `radius` in every direction.
fn around(steps: usize, radius: impl Fn(f32) -> f32) -> Vec<Point> {
    (0..steps).map(|n| n as f32 / steps as f32 * TAU).map(|angle| polar(angle, radius(angle))).collect()
}

/// The depth in a body of which only the outline is known.
fn within(radius: impl Fn(f32) -> f32) -> impl Fn(f32, f32) -> f32 {
    move |x, y| radius(y.atan2(x)) - x.hypot(y)
}

/// How a sphere is turned towards us.
#[derive(Clone, Copy)]
struct Turned {
    y: f32,
    x: f32,
    z: f32,
}

type Spot = (f32, f32, f32);

impl Turned {
    fn spot(self, latitude: f32, longitude: f32, radius: f32) -> Spot {
        let (x, y, z) = (
            radius * latitude.cos() * longitude.cos(),
            radius * latitude.sin(),
            radius * latitude.cos() * longitude.sin(),
        );
        let (x, z) = (x * self.y.cos() + z * self.y.sin(), z * self.y.cos() - x * self.y.sin());
        let (y, z) = (y * self.x.cos() - z * self.x.sin(), y * self.x.sin() + z * self.x.cos());
        let (x, y) = (x * self.z.cos() - y * self.z.sin(), x * self.z.sin() + y * self.z.cos());
        let nearer = 1.0 + z * 0.0017;
        (x * nearer, y * nearer, z)
    }
}

fn flat((x, y, _): Spot) -> Point {
    (x, y)
}

/// A line around a sphere, fainter at the back.
fn orbit(canvas: &mut Canvas, spots: &[Spot], radius: f32, rgb: Rgb, alpha: f32, width: f32) {
    for piece in (0..spots.len() - 1).step_by(4).map(|from| &spots[from..spots.len().min(from + 5)]) {
        let depth = (piece[0].2 + piece[piece.len() - 1].2) / (2.0 * radius);
        let points: Vec<Point> = piece.iter().map(|&spot| flat(spot)).collect();
        canvas.stroke(&points, rgb, alpha * (0.22 + 0.78 * (depth * 0.5 + 0.5).clamp(0.0, 1.0)), width, false);
    }
}

/// Evenly over a sphere: latitude, longitude, and two numbers of its own.
fn scattered(count: usize) -> impl Iterator<Item = (f32, f32, f32, f32)> {
    (0..count).map(move |n| {
        let height = 1.0 - 2.0 * (n as f32 + 0.5) / count as f32;
        (height.asin(), n as f32 * 2.399_963, chance(n * 4 + 10), chance(n * 7 + 21))
    })
}

/// A blue cloud of six puffs. They swell and wander, and the pointer of FreeSky floats in it.
pub fn cloud(canvas: &mut Canvas, t: f32) {
    const SOFT: f32 = 2.2;
    canvas.place(1.0, (2.0 * t.sin(), 1.7 * (2.0 * t).sin()));
    // It turns by one puff a loop. What a puff does depends on where it is, not on which it is, so
    // each ends as the next one began.
    let puffs: Vec<(Point, f32)> = (0..6)
        .map(|n| {
            let at = (n as f32 + t / TAU) * TAU / 6.0;
            let out = 24.0 + 2.6 * (at - 2.0 * t).sin() + 1.4 * (2.0 * at + t).sin();
            let size = 19.4 + 1.8 * (2.0 * at + 2.0 * t).sin() + 1.2 * (at + 3.0 * t).sin();
            (polar(at + 0.09 * (at + 2.0 * t).sin(), out), size)
        })
        .collect();
    let light = -0.9 + 0.55 * t.sin();
    let glass = Glass {
        rim: (178, 228, 250),
        reach: 12.5,
        light: (28, 200, 232),
        deep: (18, 72, 222),
        from: polar(light, 40.0),
        opacity: 0.97,
    };
    canvas.body(&glass, |x, y| {
        // The deepest of them, but rounded off where they meet, or it would look like six balls.
        let depths = puffs.iter().map(|((px, py), size)| size - (x - px).hypot(y - py));
        let sum: f32 = depths.chain([27.0 - x.hypot(y)]).map(|depth| (depth / SOFT).exp()).sum();
        sum.ln() * SOFT
    });
    canvas.glow(polar(light + 0.5 * (2.0 * t).cos(), 15.0), 20.0, (60, 224, 240), 0.42);
    canvas.glow(polar(light + PI, 15.0 + 2.0 * (2.0 * t).sin()), 19.0, (16, 56, 214), 0.40);

    // The mark, see `assets/icons/mark.svg`, around its middle.
    let (sin, cos) = (0.10 * t.sin() + 0.06 * (3.0 * t).sin()).sin_cos();
    let grown = 0.80 + 0.03 * (2.0 * t).cos();
    let mark: Vec<Point> = [(0.0, 0.0), (23.7, 7.9), (11.9, 11.9), (7.9, 23.7)]
        .map(|(x, y)| ((x - 9.4) * grown, (y - 9.4) * grown))
        .map(|(x, y)| (x * cos - y * sin, x * sin + y * cos))
        .into();
    let ink = linear(mark[0], mark[2], &[(0.0, (6, 92, 158), 0.86), (1.0, (8, 44, 140), 0.86)]);
    canvas.fill(&mark, ink.clone());
    // Round corners.
    canvas.stroke_with(&mark, ink, 3.4, true);
}

/// A golden globe of data around a core.
pub fn globe(canvas: &mut Canvas, t: f32) {
    canvas.place(1.2, (0.0, 0.0));
    let radius = 37.5 + 1.1 * (2.0 * t).sin();
    let turned = Turned { y: t, x: 0.28 + 0.035 * t.sin(), z: -0.17 };
    let glass = Glass {
        rim: (255, 176, 66),
        reach: 8.0,
        light: (188, 84, 10),
        deep: (74, 26, 4),
        from: (-14.0, -30.0),
        opacity: 0.93,
    };
    canvas.body(&glass, |x, y| radius + 0.8 - x.hypot(y));

    for (radius, turn, rgb, alpha) in [(radius * 0.72, -t, AMBER, 0.40), (radius, t, GOLD, 0.74)] {
        let turned = Turned { y: turn, ..turned };
        for n in 1..6 {
            let latitude = -PI / 2.0 + n as f32 * PI / 6.0;
            let spots: Vec<Spot> = (0..=64).map(|i| turned.spot(latitude, i as f32 / 64.0 * TAU, radius)).collect();
            orbit(canvas, &spots, radius, rgb, alpha, 0.85);
        }
        for n in 0..9 {
            let longitude = n as f32 / 9.0 * TAU;
            let spots: Vec<Spot> =
                (0..=48).map(|i| turned.spot(-PI / 2.0 + i as f32 / 48.0 * PI, longitude, radius)).collect();
            orbit(canvas, &spots, radius, rgb, alpha * 0.8, 0.75);
        }
    }
    // Belts of data run around it, every other one the other way.
    for (k, latitude) in [-0.36, 0.04, 0.38].into_iter().enumerate() {
        let way = if k % 2 == 1 { 1.0 } else { -1.0 };
        for n in 0..30 {
            let from = n as f32 / 30.0 * TAU + t * way;
            let length = 0.07 + 0.05 * chance(n + 13 * k);
            let spots = [from, from + length].map(|longitude| turned.spot(latitude, longitude, radius + 0.7));
            if spots[0].2 < -10.0 {
                continue;
            }
            let alpha = 0.40 + 0.55 * wave(n as f32 / 30.0 * TAU * 4.0 - 2.0 * t + k as f32);
            canvas.stroke(&spots.map(flat), PALE_GOLD, alpha, 1.3 + 0.5 * chance(n + 90 * k), false);
        }
    }
    for (n, (latitude, longitude, first, second)) in scattered(210).enumerate() {
        let is_inner = first > 0.62;
        let turned = Turned { y: if is_inner { -t } else { t }, ..turned };
        let spot = turned.spot(latitude, longitude, if is_inner { radius * 0.75 } else { radius });
        let depth = (spot.2 / radius * 0.5 + 0.5).clamp(0.0, 1.0);
        let alpha = (0.10 + depth * 0.80) * (0.4 + 0.6 * wave(longitude * 2.0 + latitude * 3.0 + 3.0 * t));
        canvas.dot(flat(spot), 0.45 + 0.65 * second * depth, if n % 4 == 0 { PALE_GOLD } else { AMBER }, alpha);
    }

    let core = 8.6 + 1.2 * (2.0 * t).sin();
    canvas.glow((0.0, 0.0), 19.0, AMBER, 0.62);
    canvas.ring(core, PALE_GOLD, 0.92, 1.5);
    canvas.ring(core + 4.6, GOLD, 0.70, 0.9);
    for n in (0..15).filter(|n| n % 3 != 0) {
        let angle = n as f32 / 15.0 * TAU + t;
        canvas.stroke(&[polar(angle, core + 3.4), polar(angle, core + 6.4)], AMBER, 0.85, 0.95, false);
    }
    canvas.glow((0.0, 0.0), 8.0, PALE_GOLD, 0.95);
    canvas.dot((0.0, 0.0), 2.4, (255, 246, 222), 1.0);
}

/// A folded, crystalline mind of blue threads.
pub fn crystal(canvas: &mut Canvas, t: f32) {
    canvas.place(1.06, (0.0, 0.0));
    let base = 37.4 + 1.3 * (2.0 * t).sin();
    let turned = Turned { y: t, x: 0.2 + 0.08 * t.sin(), z: 0.11 };
    let outline = |angle: f32, larger: f32, phase: f32| {
        let folds = 0.090 * (5.0 * angle - 2.0 * t + phase).sin()
            + 0.065 * (3.0 * angle + t + phase).sin()
            + 0.034 * (8.0 * angle + 3.0 * t + phase).sin();
        base * larger * (1.0 + folds)
    };
    let glass = Glass {
        rim: (126, 232, 255),
        reach: 9.0,
        light: (20, 146, 206),
        deep: (6, 44, 116),
        from: polar(-2.3 + 0.5 * t.sin(), 34.0),
        opacity: 0.94,
    };
    canvas.body(&glass, within(|angle| outline(angle, 1.03, 0.0)));

    // Soft light in each fold gives it depth before the threads come.
    for n in 0..7 {
        let at = n as f32 / 7.0 * TAU + 0.15 * (t + n as f32).sin();
        let place = polar(at, base * (0.42 + 0.12 * (n as f32 * 2.2 + t).sin()));
        canvas.glow(place, 13.0 + 5.0 * chance(n + 4), CYAN, 0.16 + 0.16 * wave(t + n as f32));
    }
    let surface = |latitude: f32, longitude: f32| {
        base * (0.97
            + 0.075 * (5.0 * longitude + 3.0 * latitude + 2.0 * t).sin()
            + 0.045 * (7.0 * latitude - 2.0 * longitude - t).sin())
    };
    for n in 1..8 {
        let latitude = -PI / 2.0 + n as f32 * PI / 8.0;
        let spots: Vec<Spot> = (0..=64)
            .map(|i| i as f32 / 64.0 * TAU)
            .map(|longitude| turned.spot(latitude, longitude, surface(latitude, longitude)))
            .collect();
        orbit(canvas, &spots, base, CYAN, 0.50, 0.75);
    }
    for n in 0..11 {
        let spots: Vec<Spot> = (0..=48)
            .map(|i| -PI / 2.0 + i as f32 / 48.0 * PI)
            .map(|latitude| {
                let longitude = n as f32 / 11.0 * TAU + 0.09 * (latitude * 5.0 + t + n as f32 * 0.4).sin();
                turned.spot(latitude, longitude, surface(latitude, longitude))
            })
            .collect();
        orbit(canvas, &spots, base, (70, 190, 255), 0.62, 0.8);
    }
    for k in 0..4 {
        let phase = k as f32 * 1.18;
        let fold = around(84, |angle| {
            outline(angle, 0.36 + k as f32 * 0.16, phase) + 2.0 * (7.0 * angle + 2.0 * t + phase).sin()
        });
        canvas.stroke(&fold, if k % 2 == 0 { BLUE } else { CYAN }, 0.30 + 0.04 * k as f32, 1.2, true);
    }
    for (n, (latitude, longitude, first, second)) in scattered(210).enumerate() {
        let is_inner = first > 0.66;
        let turned = Turned { y: if is_inner { -t } else { t }, ..turned };
        let spot = turned.spot(latitude, longitude, surface(latitude, longitude) * if is_inner { 0.7 } else { 0.98 });
        let depth = (spot.2 / base * 0.5 + 0.5).clamp(0.0, 1.0);
        let alpha = (0.16 + 0.80 * depth) * (0.5 + 0.5 * (4.0 * longitude + 7.0 * latitude + 3.0 * t).sin());
        canvas.dot(flat(spot), 0.42 + 0.85 * second * depth, if n % 3 == 0 { WHITE } else { PALE_BLUE }, alpha);
    }
    for n in 0..5 {
        let from = n as f32 / 5.0 * TAU + t;
        let edge: Vec<Point> =
            (0..14).map(|i| from + i as f32 * 0.034).map(|angle| polar(angle, outline(angle, 1.01, 0.0))).collect();
        canvas.stroke(&edge, WHITE, 0.62 + 0.25 * (2.0 * t + n as f32).sin(), 1.5, false);
    }
    canvas.glow((5.0 * t.sin() - 2.0, 4.0 * t.cos() - 3.0), 15.0, PALE_BLUE, 0.55);
}

/// A dark pupil in a storm of light.
pub fn eye(canvas: &mut Canvas, t: f32) {
    canvas.place(1.04, (0.0, 0.0));
    let inner = 17.6 + 1.7 * (2.0 * t).sin() + 0.5 * (3.0 * t).sin();
    let edge = |angle: f32| inner + 1.3 * (5.0 * angle - 2.0 * t).sin() + 0.5 * (3.0 * angle + t).sin();
    let storm = |angle: f32| 45.0 + 2.2 * (3.0 * angle + 2.0 * t).sin() + 1.4 * (7.0 * angle - 3.0 * t).sin();
    // Night around it, or the light would be lost on a white page.
    let night = [(0.0, (3, 14, 40), 0.96), (0.42, (8, 44, 120), 0.92), (0.72, (18, 84, 190), 0.60), (1.0, BLUE, 0.0)];
    canvas.fill(&around(72, |_| 52.0), radial(((0.0, 0.0), 0.0), ((0.0, 0.0), 51.0), &night));

    const RAYS: usize = 120;
    for n in 0..RAYS {
        let at = n as f32 / RAYS as f32 * TAU;
        let angle = at + t;
        let from = edge(angle) + 0.4;
        let to = (from + 9.0 + 19.0 * chance(n + 7) + 2.5 * (6.0 * angle + t).sin()).min(storm(angle) + 4.0);
        let bright = 0.30 + 0.70 * wave(5.0 * angle - 2.0 * t + 3.0 * at);
        let ends = [polar(angle, from), polar(angle + 0.03 * (9.0 * at + 3.0 * t).sin(), to)];
        let fades =
            [(0.0, PALE_BLUE, 0.80 * bright), (0.25, WHITE, bright), (0.62, CYAN, 0.55 * bright), (1.0, BLUE, 0.0)];
        canvas.stroke_with(&ends, linear(ends[0], ends[1], &fades), 0.7 + 0.8 * chance(n * 7 + 3), false);
        if n % 3 == 0 {
            // Sparks fall into it.
            let way = wave(3.0 * t + n as f32 * 0.46);
            canvas.dot(polar(angle, lerp(from + 2.0, to - 2.0, way)), 0.85, PALE_BLUE, 0.45 + 0.5 * bright);
        }
    }
    let pupil = around(96, edge);
    let dark = [(0.0, (0, 3, 10), 1.0), (0.8, (1, 9, 22), 1.0), (1.0, (4, 24, 52), 1.0)];
    canvas.fill(&pupil, radial(((1.0, -2.0), 0.0), ((0.0, 0.0), inner + 2.0), &dark));
    canvas.stroke(&pupil, CYAN, 0.55, 3.2, true);
    canvas.stroke(&pupil, WHITE, 0.92, 1.2, true);
    for n in 0..44 {
        let angle = n as f32 / 44.0 * TAU + t;
        let bright = 0.35 + 0.65 * wave(5.0 * angle - 2.0 * t);
        canvas.dot(polar(angle, edge(angle) + 1.0 + 3.0 * chance(n)), 0.6 + 0.8 * chance(n + 9), WHITE, bright);
    }
}

/// A calm orb, and a field around it that feels its way.
pub fn orb(canvas: &mut Canvas, t: f32) {
    canvas.place(1.12, (0.0, 0.0));
    let radius = 22.6 + 1.2 * (2.0 * t).sin();
    let outline = |angle: f32| radius * (1.0 + 0.042 * (3.0 * angle + 2.0 * t).sin() + 0.028 * (5.0 * angle - t).sin());

    let field = |k: usize| {
        let (k, phase) = (k as f32, t * if k.is_multiple_of(2) { 1.0 } else { -1.0 } + k as f32 * 0.8);
        move |angle: f32| 35.0 + k * 3.0 + 1.9 * (3.0 * angle - phase).sin() + 1.4 * (2.0 * angle + t + k).sin()
    };
    canvas.fill(
        &around(98, field(2)),
        radial(((0.0, 0.0), radius), ((0.0, 0.0), 44.0), &[(0.0, (12, 74, 150), 0.42), (1.0, (40, 140, 230), 0.14)]),
    );
    for k in 0..3 {
        canvas.stroke(&around(98, field(k)), if k == 1 { CYAN } else { BLUE }, 0.34 + k as f32 * 0.08, 0.95, true);
    }
    for k in 0..2 {
        let near = around(92, |angle| {
            27.0 + k as f32 * 1.9 + 1.5 * (3.0 * angle + 2.0 * t + k as f32).sin() + 0.6 * (6.0 * angle - t).sin()
        });
        canvas.stroke(&near, if k == 0 { CYAN } else { AMBER }, 0.42, 0.9, true);
    }
    // Lights run along the field, two of them warm.
    for k in 0..6 {
        let is_warm = k == 1 || k == 4;
        let from = k as f32 * TAU / 6.0 + t + if k % 2 == 1 { 0.28 } else { 0.0 };
        let length = 0.58 + 0.35 * chance(k + 3);
        let path: Vec<Point> = (0..=36)
            .map(|i| from + i as f32 / 36.0 * length)
            .map(|angle| {
                let wobble = 1.7 * (3.0 * angle - t).sin() + 1.1 * (2.0 * angle + t + k as f32).sin();
                polar(angle, 38.4 + (k % 2) as f32 * 2.4 + wobble)
            })
            .collect();
        let rgb = if is_warm { (255, 176, 60) } else { (40, 214, 255) };
        let fades = [(0.0, rgb, 0.0), (0.35, rgb, 0.95), (0.62, rgb, 0.95), (1.0, rgb, 0.0)];
        canvas.stroke_with(&path, linear(path[0], path[path.len() - 1], &fades), 3.4, false);
        canvas.glow(path[path.len() / 2], 6.5, rgb, 0.28);
    }

    let glass = Glass {
        rim: (168, 228, 255),
        reach: 7.0,
        light: (62, 176, 246),
        deep: (16, 58, 134),
        from: (-13.0, -17.0),
        opacity: 0.98,
    };
    canvas.body(&glass, within(outline));
    canvas.glow((6.0 + 4.0 * t.cos(), 9.0 + 2.0 * t.sin()), 12.5, (255, 186, 70), 0.74);
    canvas.glow((-6.0 + 3.0 * t.sin(), -8.0 + 2.0 * t.cos()), 12.0, PALE_BLUE, 0.55);
}
