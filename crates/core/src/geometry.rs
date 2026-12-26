use serde::{Deserialize, Serialize};

/// A physical-pixel position in the virtual desktop. Monitors left of or above the primary one have
/// negative coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    pub fn center(&self) -> Point {
        Point { x: self.x + self.w / 2, y: self.y + self.h / 2 }
    }
    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.x + self.w && p.y < self.y + self.h
    }
    pub fn intersect(&self, o: &Rect) -> Option<Rect> {
        let x = self.x.max(o.x);
        let y = self.y.max(o.y);
        let r = Rect::new(x, y, (self.x + self.w).min(o.x + o.w) - x, (self.y + self.h).min(o.y + o.h) - y);
        (!r.is_empty()).then_some(r)
    }
}

/// Maps between the image the model sees and the desktop it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameTransform {
    pub display: Rect,
    pub image_w: u32,
    pub image_h: u32,
}

impl FrameTransform {
    /// `None` when the point lies outside the image: a made-up coordinate must never be clamped
    /// into a real click.
    pub fn to_screen(&self, x: i32, y: i32) -> Option<Point> {
        if x < 0 || y < 0 || x as u32 >= self.image_w || y as u32 >= self.image_h {
            return None;
        }
        let scale = |v: i32, screen: i32, image: u32| {
            // Aim at the middle of the image pixel.
            (((v as f64 + 0.5) * screen as f64 / image as f64) as i32).min(screen - 1)
        };
        Some(Point {
            x: self.display.x + scale(x, self.display.w, self.image_w),
            y: self.display.y + scale(y, self.display.h, self.image_h),
        })
    }

    pub fn to_image(&self, p: Point) -> Option<(i32, i32)> {
        self.display.contains(p).then(|| {
            (
                ((p.x - self.display.x) as i64 * self.image_w as i64 / self.display.w as i64) as i32,
                ((p.y - self.display.y) as i64 * self.image_h as i64 / self.display.h as i64) as i32,
            )
        })
    }
}

/// The largest size with the same aspect ratio that the model processes without shrinking it.
/// Sending exactly this size keeps the returned coordinates in the image we sent.
pub fn fit_for_model(w: u32, h: u32, max_edge: u32, max_tokens: u32) -> (u32, u32) {
    let fits = |w: u32, h: u32| {
        w.div_ceil(28) * 28 <= max_edge
            && h.div_ceil(28) * 28 <= max_edge
            && w.div_ceil(28) * h.div_ceil(28) <= max_tokens
    };
    if fits(w, h) {
        return (w, h);
    }
    if h > w {
        let (h, w) = fit_for_model(h, w, max_edge, max_tokens);
        return (w, h);
    }
    let aspect = w as f64 / h as f64;
    let height = |w: u32| ((w as f64 / aspect).round_ties_even() as u32).max(1);
    let (mut lo, mut hi) = (1, w);
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if fits(mid, height(mid)) { lo = mid } else { hi = mid }
    }
    (lo, height(lo))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_hd_fits_high_resolution_models_and_shrinks_for_standard_ones() {
        assert_eq!(fit_for_model(1920, 1080, 2576, 4784), (1920, 1080));
        assert_eq!(fit_for_model(1920, 1080, 1568, 1568), (1456, 819));
        assert_eq!(fit_for_model(1075, 1520, 1568, 1568), (924, 1307));
    }

    #[test]
    fn maps_through_scaling_and_a_monitor_left_of_the_primary() {
        let t = FrameTransform { display: Rect::new(-3840, 0, 3840, 2160), image_w: 1920, image_h: 1080 };
        assert_eq!(t.to_screen(0, 0), Some(Point { x: -3839, y: 1 }));
        assert_eq!(t.to_screen(1919, 1079), Some(Point { x: -1, y: 2159 }));
        assert_eq!(t.to_image(Point { x: -1920, y: 1080 }), Some((960, 540)));
    }

    #[test]
    fn refuses_points_outside_the_image() {
        let t = FrameTransform { display: Rect::new(0, 0, 100, 100), image_w: 100, image_h: 100 };
        assert_eq!(t.to_screen(100, 5), None);
        assert_eq!(t.to_screen(-1, 5), None);
    }
}
