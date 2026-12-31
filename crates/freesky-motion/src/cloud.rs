//! The cloud: a blossom of frosted glass with the sky of the icon in it, aqua above, violet below and one pink glow,
//! and the folded pointer of FreeSky inside. Its puffs swell and wander, and light stands in its edge.
//!
//! It is worked out for each pixel by itself, in a square from -1 to 1 with y upwards. The cloud on freesky.dev is the
//! same drawing, except that the pointer is smaller here and nearer to the middle, so a change to one belongs into the
//! other. As with the other objects, `t` runs from 0 to one full turn.

use crate::canvas::{Canvas, lerp, smooth};

type Point = [f32; 2];
type Rgb = [f32; 3];

/// Where the puffs sit in degrees, how far out, how large, and when each of them swells. They are larger where the
/// light comes from.
const PUFFS: [(f32, f32, f32, f32); 6] = [
    (88.0, 0.44, 0.405, 0.0),
    (29.0, 0.475, 0.35, 0.9),
    (-24.0, 0.47, 0.365, 1.9),
    (-76.0, 0.465, 0.345, 2.9),
    (-131.0, 0.46, 0.38, 3.9),
    (152.0, 0.455, 0.415, 5.1),
];
const BALLS: usize = PUFFS.len() + 1;
/// Some room is left for the shadow, which has to end before the picture does.
const FILLED: f32 = 0.92;
/// So far from all balls there is no shadow any more.
const NOTHING: f32 = -0.3;
const WHITE: Rgb = [1.0; 3];

fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

fn minus(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn length(a: Point) -> f32 {
    dot(a, a).sqrt()
}

fn mix(from: Rgb, to: Rgb, part: f32) -> Rgb {
    std::array::from_fn(|n| lerp(from[n], to[n], part))
}

fn spot(p: Point, at: Point, wide: f32) -> f32 {
    let to = minus(p, at);
    (-dot(to, to) / (wide * wide)).exp()
}

/// How large the pointer is.
const POINTER: f32 = 0.88;
/// Where the eye sees its middle: halfway between that of its corners and that of its area.
const MIDDLE: Point = [-0.021, 0.021];

/// How far it is to the pointer: below zero in it.
fn pointer(p: Point) -> f32 {
    const A: Point = [-0.29, 0.29];
    const B: Point = [0.30, 0.075];
    const C: Point = [0.035, -0.035];
    const D: Point = [-0.075, -0.30];
    const ROUND: f32 = 0.058;
    let side = |a: Point, b: Point| {
        let (edge, to) = (minus(b, a), minus(p, a));
        let along = (dot(to, edge) / dot(edge, edge)).clamp(0.0, 1.0);
        length([to[0] - edge[0] * along, to[1] - edge[1] * along])
    };
    let turned = |a: Point, b: Point| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let far = side(A, B).min(side(B, C)).min(side(C, D)).min(side(D, A));
    // The two halves overlap a little at the fold, or a line would be left between them.
    let upper = turned(A, B) < 0.0 && turned(B, C) < 0.0 && turned(C, A) < 0.002;
    let lower = turned(A, C) < 0.002 && turned(C, D) < 0.0 && turned(D, A) < 0.0;
    (if upper || lower { -far } else { far }) - ROUND
}

struct Ball {
    at: Point,
    radius: f32,
}

/// How a place lies to the balls.
struct Around {
    /// From the middle of each ball to the place.
    ways: [Point; BALLS],
    depths: [f32; BALLS],
    most: f32,
}

impl Around {
    /// Which way leads out of the glass, and how deep in it the place lies. The more the balls melt together, the
    /// softer are the folds.
    fn melted(&self, melt: f32) -> (Point, f32) {
        let (mut out, mut sum) = ([0.0, 0.0], 0.0);
        for (way, depth) in self.ways.iter().zip(self.depths) {
            // Counted from the nearest one, or far away from all of them nothing would be left to divide by.
            let less = (depth - self.most) / melt;
            // The others are too far away to be seen in the result.
            if less > -9.0 {
                let part = less.exp();
                let far = (dot(*way, *way) + 0.004).sqrt();
                sum += part;
                out = [out[0] + part * way[0] / far, out[1] + part * way[1] / far];
            }
        }
        ([out[0] / sum, out[1] / sum], self.most + melt * sum.ln())
    }
}

/// Where everything is at a moment of the loop.
struct Pose {
    time: f32,
    drift: Point,
    /// Where the light comes from, with a length of 1.
    light: Point,
    balls: [Ball; BALLS],
    glow: Point,
    /// Of the pointer: where it is, the sine and cosine of its angle, and how large.
    mark: (Point, Point, f32),
}

impl Pose {
    fn at(t: f32) -> Self {
        let drift = [0.016 * t.sin(), 0.018 * (2.0 * t).sin()];
        let balls: [Ball; BALLS] = std::array::from_fn(|n| {
            let Some(&(degrees, far, wide, late)) = PUFFS.get(n) else { return Ball { at: drift, radius: 0.6 } };
            // Every puff swells and sinks in its place, one after the other, so that a wave goes round.
            let wave = (2.0 * t - late).sin();
            let angle = degrees.to_radians() + 0.09 * t.sin() + 0.07 * (t + late * 2.0).sin();
            let out = far + 0.026 * wave + 0.012 * (3.0 * t + late).sin();
            let radius = wide * (1.0 + 0.075 * wave + 0.03 * (t - late * 2.0).sin());
            Ball { at: [angle.cos() * out * 1.02 + drift[0], angle.sin() * out + drift[1]], radius }
        });
        // The puffs do not swell evenly, so the middle of the cloud wanders, and the pointer goes along.
        let sum = |part: fn(&Ball) -> f32| balls.iter().map(|ball| part(ball) * ball.radius.powi(3)).sum::<f32>();
        let all = sum(|_| 1.0);
        let middle = [sum(|ball| ball.at[0]) / all, sum(|ball| ball.at[1]) / all];
        let from = 2.2 + 0.4 * t.sin();
        let turn = 0.08 * t.sin() + 0.04 * (3.0 * t).sin();
        Self {
            time: t,
            drift,
            light: [from.cos(), from.sin()],
            balls,
            glow: [0.13 + 0.20 * t.sin(), -0.42 + 0.05 * (2.0 * t).cos()],
            mark: (middle, turn.sin_cos().into(), POINTER * (1.0 + 0.03 * (2.0 * t).cos())),
        }
    }

    /// Nothing for a place that is far outside.
    fn around(&self, p: Point) -> Option<Around> {
        let ways = std::array::from_fn(|n| minus(p, self.balls[n].at));
        let depths: [f32; BALLS] = std::array::from_fn(|n| self.balls[n].radius - length(ways[n]));
        let most = depths.iter().copied().fold(f32::MIN, f32::max);
        (most > NOTHING).then_some(Around { ways, depths, most })
    }

    /// One calm run from day to night, and one glow.
    fn sky(&self, p: Point) -> Rgb {
        let up = p[1] - p[0] * 0.22
            + 0.13 * (p[0] * 2.3 + self.time).sin()
            + 0.06 * (p[0] * 4.1 - 2.0 * self.time + p[1] * 3.0).sin();
        let rgb = mix([0.20, 0.10, 0.88], [0.06, 0.36, 1.0], smooth(-0.62, -0.10, up));
        let rgb = mix(rgb, [0.13, 0.74, 1.0], smooth(-0.16, 0.34, up));
        let rgb = mix(rgb, [0.40, 0.95, 1.0], smooth(0.20, 0.72, up));
        let rgb = mix(rgb, [0.62, 0.20, 1.0], 0.80 * spot(p, self.glow, 0.42));
        mix(rgb, [1.0, 0.42, 0.86], 0.66 * spot(p, [self.glow[0] + 0.05, self.glow[1] - 0.10], 0.31))
    }

    /// The colour of the glass, and how much of what lies behind it is covered. Which way leads out and how deep the
    /// place lies is asked twice: softly, and as `edge` behind the exact outline.
    fn glass(&self, p: Point, (out, soft): (Point, f32), edge: f32, pixel: f32, small: f32) -> (Rgb, f32) {
        let deep = (soft - 0.022).max(0.0);
        let facing = dot(out, self.light);
        // Glass is thick at its edge, so what lies behind is seen shifted there. The sky moves with the glass.
        let shifted = 0.16 * (1.0 - smooth(0.0, 0.34, deep));
        let behind = minus(p, self.drift);
        let mut rgb = self.sky([behind[0] + out[0] * shifted, behind[1] + out[1] * shifted]);

        // The pointer hangs in it. It darkens the glass around it, and light reaches over its edges.
        let (at, [sin, cos], larger) = self.mark;
        let q = minus(p, at).map(|value| value / larger);
        let q = [q[0] * cos + q[1] * sin + MIDDLE[0], q[1] * cos - q[0] * sin + MIDDLE[1]];
        let away = pointer(q);
        let inked = 1.0 - smooth(-pixel * 0.8, pixel * 0.8, away);
        rgb = mix(rgb, [0.02, 0.14, 0.86], 0.40 * (1.0 - smooth(-0.02, 0.20, away)));
        if inked > 0.0 {
            // The fold is there, but quiet.
            let fold = 1.0 - lerp(0.30, 0.10, small) * smooth(-0.010, 0.010, q[0] + q[1]);
            let gleam = smooth(-0.034, 0.0, away) * smooth(-0.35, 0.35, dot(q, self.light)) * (1.0 - small);
            let ink = mix([0.05, 0.01, 0.30], [0.02, 0.20, 0.50], smooth(-0.30, 0.34, q[1]));
            let ink = std::array::from_fn(|n| ink[n] * fold + [0.10, 0.26, 0.50][n] * gleam);
            rgb = mix(rgb, ink, inked);
        }

        // The light that stands in the edge, and its haze, which reaches farther in on the side it comes from.
        let near = deep / ((0.225 + 0.055 * facing) * lerp(1.0, 0.78, small));
        let band = (-(near / 0.60).powf(2.6)).exp();
        let haze = (-near * near / 1.5).exp();
        let hazy = mix([0.66, 0.95, 1.0], [0.76, 0.74, 1.0], 1.0 - smooth(-0.8, 0.4, facing));
        rgb = mix(rgb, hazy, 0.52 * haze * (1.0 - 0.7 * inked));
        // The edge is round: it turns from the light to the shade.
        let bend = 1.0 - smooth(0.0, 0.10, deep);
        let white = mix(WHITE, [0.66, 0.70, 1.0], 0.52 * bend * (1.0 - smooth(-1.0, 0.10, facing)));
        let white = mix(white, [0.74, 0.93, 1.0], 0.40 * bend * bend * smooth(-0.3, 0.6, facing));
        rgb = mix(rgb, white, band);
        // Frosted, and not white: what is behind the cloud shines through where the glass is thin.
        let solid = 1.0 - 0.13 * bend * bend;
        // A bright line shows how thick it is, and a faint one holds it together on a white page.
        let line = pixel.max(0.006);
        let gleam = 1.0 - smooth(line * 0.8, line * 2.8, edge);
        let rim = 1.0 - smooth(line * 0.2, line * 1.1, edge);
        rgb = mix(mix(rgb, WHITE, 0.8 * gleam), [0.34, 0.36, 0.92], 0.42 * rim);
        (rgb, lerp(solid, 1.0, 0.7 * gleam))
    }

    /// Of the pixel around `place`, multiplied by its opacity, which comes last.
    fn color(&self, place: Point, size: f32) -> [f32; 4] {
        let p = place.map(|value| value / FILLED);
        let pixel = 2.0 / size / FILLED;
        // Above the bar it is small, and needs a thinner edge and less light on the pointer.
        let small = 1.0 - smooth(130.0, 300.0, size);
        let Some(around) = self.around(p) else { return [0.0; 4] };
        let (_, edge) = around.melted(0.022);
        let cover = (edge / pixel + 0.5).clamp(0.0, 1.0);
        let mut color = [0.0; 4];
        // Under the glass nobody sees the shadow.
        if cover < 1.0
            && let Some(above) = self.around([p[0], p[1] + 0.05])
        {
            let (_, deep) = above.melted(0.05);
            let room = 1.0 - smooth(0.86, 1.0, place[0].abs().max(place[1].abs()));
            let shade = 0.24 * smooth(-0.14, 0.08, deep) * room;
            color = [0.10 * shade, 0.04 * shade, 0.46 * shade, shade];
        }
        if cover > 0.0 {
            let (rgb, solid) = self.glass(p, around.melted(0.060), edge, pixel, small);
            let full = cover * solid;
            let over = [rgb[0], rgb[1], rgb[2], 1.0];
            color = std::array::from_fn(|n| over[n].clamp(0.0, 1.0) * full + color[n] * (1.0 - cover));
        }
        color
    }
}

pub fn cloud(canvas: &mut Canvas, t: f32) {
    let pose = Pose::at(t);
    canvas.paint(|place, size| pose.color(place, size));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What makes it the cloud of the icon: day above, night and one pink glow below, a dark pointer in the middle.
    #[test]
    fn the_sky_of_the_icon_is_in_it() {
        for n in 0..12 {
            let pose = Pose::at(n as f32 / 12.0 * std::f32::consts::TAU);
            let at = |place: Point| pose.color(place, 128.0);
            let [red, green, blue, all] = at([0.05, 0.50]);
            assert!(all > 0.99 && green > 0.7 && blue > 0.9 && red < green, "aqua above in moment {n}");
            let [red, green, blue, all] = at([pose.glow[0], pose.glow[1]]);
            assert!(all > 0.99 && red > green * 1.3 && blue > 0.8, "pink below in moment {n}");
            let [red, green, blue, all] = at([-0.05, 0.05]);
            assert!(all > 0.99 && red.max(green).max(blue) < 0.55, "the pointer in moment {n}");
        }
    }

    /// Neither its area nor its corners are farther from the middle of the cloud than one and a half of 64 points.
    #[test]
    fn the_pointer_hangs_in_the_middle() {
        for n in 0..24 {
            let pose = Pose::at(n as f32 / 24.0 * std::f32::consts::TAU);
            let (mut body, mut ink) = (Vec::new(), Vec::new());
            for place in (0..128 * 128).map(|n| [(n % 128) as f32 / 64.0 - 1.0, (n / 128) as f32 / 64.0 - 1.0]) {
                let [red, green, blue, all] = pose.color(place, 128.0);
                if all > 0.5 {
                    body.push(place);
                }
                if all > 0.99 && red.max(green).max(blue) < 0.6 {
                    ink.push(place);
                }
            }
            for axis in 0..2 {
                let of = |places: &[Point]| places.iter().map(|place| place[axis]).sum::<f32>() / places.len() as f32;
                let ends = |least: f32, most: f32| (least + most) / 2.0;
                let corners = ink.iter().map(|place| place[axis]);
                let corners = ends(corners.clone().fold(1.0, f32::min), corners.fold(-1.0, f32::max));
                for (what, at) in [("area", of(&ink)), ("corners", corners)] {
                    let off = (at - of(&body)) * 32.0;
                    assert!(off.abs() < 1.5, "its {what} is off by {off} points on axis {axis} in moment {n}");
                }
            }
        }
    }

    /// On its way from the middle to every side there is a place in its rim that lets some of the ground through.
    #[test]
    fn the_ground_shines_through_its_rim() {
        let pose = Pose::at(0.7);
        for n in 0..12 {
            let (sin, cos) = (n as f32 / 12.0 * std::f32::consts::TAU).sin_cos();
            let rim = (0..200).map(|step| step as f32 / 200.0).map(|far| [cos * far, sin * far]).find_map(|place| {
                let all = pose.color(place, 480.0)[3];
                (all < 0.93).then_some(all)
            });
            assert!(rim.is_some_and(|all| all > 0.8), "a rim of {rim:?} in direction {n}");
        }
    }

    /// The other way round it would be wrong on every ground but black.
    #[test]
    fn no_colour_is_above_the_opacity() {
        for n in 0..12 {
            let pose = Pose::at(n as f32 / 12.0 * std::f32::consts::TAU);
            for (x, y) in (0..64).flat_map(|x| (0..64).map(move |y| (x, y))) {
                let [red, green, blue, all] = pose.color([x as f32 / 32.0 - 1.0, y as f32 / 32.0 - 1.0], 64.0);
                assert!(red.max(green).max(blue) <= all + 1e-6 && all <= 1.0, "at {x}, {y} in moment {n}");
            }
        }
    }
}
