//! Where the displays are, and how a logical position reaches each interface.

use freesky_api::{DisplayId, DisplayInfo, Point, Rect};

/// One output as the compositor describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    /// Its Wayland global, stable for as long as it stays connected.
    pub id: DisplayId,
    pub name: String,
    /// Logical, from xdg-output.
    pub bounds: Rect,
    /// Pixels, as the panel scans them, before any rotation.
    pub mode: (u32, u32),
    /// `wl_output.transform`: 0 to 3 are quarter turns, 4 to 7 the same, flipped.
    pub transform: u32,
    /// Pictures a second, or 0 if the compositor does not say.
    pub refresh: f64,
}

impl Output {
    pub fn scale(&self) -> f64 {
        let width = if self.transform % 2 == 1 { self.mode.1 } else { self.mode.0 };
        if self.bounds.w <= 0.0 || width == 0 {
            return 1.0;
        }
        let exact = f64::from(width) / self.bounds.w;
        // Logical sizes are rounded to whole units, so 1280 pixels at 1.5 are 853 wide.
        // Most scales are multiples of 1/120, but GNOME also uses ones that are not.
        let nice = (exact * 120.0).round() / 120.0;
        if (f64::from(width) / nice - self.bounds.w).abs() < 1.0 { nice } else { exact }
    }
}

/// The rate to ask a compositor for so that it delivers as many pictures as possible, but
/// not more than `max_fps`. They come with the refreshes of the display, so a limit of 30
/// at 60 Hz has to be a little above 30, or every third refresh would be the first to count.
pub fn capture_rate(refresh: f64, max_fps: u32) -> u32 {
    let max_fps = f64::from(max_fps.max(1));
    if refresh < 1.0 {
        return max_fps as u32;
    }
    let every = (refresh / max_fps - 0.02).ceil().max(1.0);
    ((refresh / every) * 1.05).ceil() as u32
}

pub fn displays(outputs: &[Output], primary: Option<&str>) -> Vec<DisplayInfo> {
    let mut sorted: Vec<_> = outputs.iter().filter(|output| output.bounds.w > 0.0).collect();
    sorted.sort_by(|a, b| (a.bounds.x, a.bounds.y).partial_cmp(&(b.bounds.x, b.bounds.y)).expect("finite"));
    // Without an answer from the desktop, the display at the origin is the best guess.
    let main = sorted
        .iter()
        .find(|output| Some(output.name.as_str()) == primary)
        .or_else(|| sorted.iter().find(|output| output.bounds.contains(Point::new(0.0, 0.0))))
        .or(sorted.first())
        .map(|output| output.id);
    sorted
        .iter()
        .map(|output| DisplayInfo {
            id: output.id,
            name: output.name.clone(),
            bounds: output.bounds,
            scale: output.scale(),
            primary: Some(output.id) == main,
        })
        .collect()
}

/// The nearest position that is on a display. Compositors do the same with a pointer
/// sent into a gap, and takeover detection has to know where it will end up.
pub fn clamp(at: Point, areas: impl IntoIterator<Item = Rect>) -> Option<Point> {
    let inside =
        |area: Rect| Point::new(at.x.clamp(area.x, area.x + area.w - 1.0), at.y.clamp(area.y, area.y + area.h - 1.0));
    let mut best: Option<Point> = None;
    for area in areas.into_iter().filter(|area| area.w >= 1.0 && area.h >= 1.0) {
        if area.contains(at) {
            return Some(at);
        }
        let candidate = inside(area);
        if best.is_none_or(|best| candidate.distance(at) < best.distance(at)) {
            best = Some(candidate);
        }
    }
    best
}

/// The box around every display.
pub fn extent(areas: impl IntoIterator<Item = Rect>) -> Option<Rect> {
    areas.into_iter().reduce(union)
}

pub fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, (a.x + a.w).max(b.x + b.w) - x, (a.y + a.h).max(b.y + b.h) - y)
}

/// A position for `zwlr_virtual_pointer_v1.motion_absolute`, as (x, y, width, height)
/// of the whole layout. The protocol takes integers, so they are sent in 1/64 units.
pub fn absolute(at: Point, whole: Rect) -> (u32, u32, u32, u32) {
    const UNITS: f64 = 64.0;
    let unit = |value: f64| (value.max(0.0) * UNITS).round() as u32;
    (unit(at.x - whole.x), unit(at.y - whole.y), unit(whole.w), unit(whole.h))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(id: u32, bounds: Rect, mode: (u32, u32), transform: u32) -> Output {
        Output { id, name: format!("OUT-{id}"), bounds, mode, transform, refresh: 60.0 }
    }

    #[test]
    fn fractional_scale_survives_rounded_logical_sizes() {
        assert_eq!(output(1, Rect::new(0.0, 0.0, 853.0, 533.0), (1280, 800), 0).scale(), 1.5);
        assert_eq!(output(1, Rect::new(0.0, 0.0, 1536.0, 864.0), (1920, 1080), 0).scale(), 1.25);
        assert_eq!(output(1, Rect::new(0.0, 0.0, 856.0, 535.0), (1280, 800), 0).scale(), 1280.0 / 856.0);
        assert_eq!(output(1, Rect::new(0.0, 0.0, 800.0, 1280.0), (1280, 800), 1).scale(), 1.0);
    }

    #[test]
    fn the_capture_rate_fits_the_display() {
        for (refresh, max_fps, delivered) in [
            (60.0, 30, 30.0),
            (59.94, 30, 29.97),
            (144.0, 30, 28.8),
            (75.0, 30, 25.0),
            (60.0, 240, 60.0),
            (60.0, 10, 10.0),
        ] {
            let asked = f64::from(capture_rate(refresh, max_fps));
            // A compositor sends a picture on the first refresh after the interval.
            let every = (refresh / asked).ceil();
            assert!((refresh / every - delivered).abs() < 0.01, "{refresh} Hz, limit {max_fps}: {}", refresh / every);
        }
        assert_eq!(capture_rate(0.0, 30), 30);
    }

    #[test]
    fn absolute_positions_span_every_display() {
        let areas = [Rect::new(-1280.0, 0.0, 1280.0, 800.0), Rect::new(0.0, 100.0, 853.0, 533.0)];
        let whole = extent(areas).unwrap();
        assert_eq!(whole, Rect::new(-1280.0, 0.0, 2133.0, 800.0));
        let (x, y, w, h) = absolute(Point::new(10.5, 200.0), whole);
        // What the compositor computes back.
        assert_eq!(f64::from(x) / f64::from(w) * whole.w + whole.x, 10.5);
        assert_eq!(f64::from(y) / f64::from(h) * whole.h + whole.y, 200.0);
    }

    #[test]
    fn positions_in_a_gap_go_to_the_nearest_display() {
        let areas = [Rect::new(0.0, 0.0, 100.0, 100.0), Rect::new(100.0, 0.0, 100.0, 50.0)];
        assert_eq!(clamp(Point::new(100.0, 10.0), areas), Some(Point::new(100.0, 10.0)));
        assert_eq!(clamp(Point::new(150.0, 60.0), areas), Some(Point::new(150.0, 49.0)));
        assert_eq!(clamp(Point::new(-5.0, 500.0), areas), Some(Point::new(0.0, 99.0)));
        assert_eq!(clamp(Point::new(1.0, 1.0), []), None);
    }

    #[test]
    fn the_primary_display_is_the_named_one_or_the_origin() {
        let outputs = [
            output(7, Rect::new(1280.0, 0.0, 1280.0, 800.0), (1280, 800), 0),
            output(9, Rect::new(0.0, 0.0, 1280.0, 800.0), (1280, 800), 0),
        ];
        let primary = |name| displays(&outputs, name).into_iter().find(|display| display.primary).unwrap().id;
        assert_eq!(primary(None), 9);
        assert_eq!(primary(Some("OUT-7")), 7);
        assert_eq!(displays(&outputs, None).iter().map(|display| display.id).collect::<Vec<_>>(), [9, 7]);
    }
}
