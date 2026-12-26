use crate::geometry::{FrameTransform, Rect};
use std::{sync::Arc, time::Instant};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WindowInfo {
    pub handle: isize,
    pub pid: u32,
    pub title: String,
    /// Lower-case executable name without `.exe`.
    pub process: String,
    pub rect: Rect,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UiElement {
    pub id: u32,
    pub name: String,
    pub role: String,
    pub rect: Rect,
    pub is_password: bool,
}

/// What is really under a point, or focused, right now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LiveElement {
    pub name: String,
    pub role: String,
    pub rect: Rect,
    pub is_password: bool,
    pub window: WindowInfo,
}

/// Brightness only, at full desktop resolution. Kept in memory for the current step and never stored.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GrayFrame {
    pub rect: Rect,
    pub data: Vec<u8>,
}

impl GrayFrame {
    /// Mean brightness difference (0-255) over the area both frames cover.
    pub fn difference(&self, other: &GrayFrame) -> Option<f32> {
        let area = self.rect.intersect(&other.rect)?;
        let row = |f: &GrayFrame, y: i32| {
            let start = ((y - f.rect.y) * f.rect.w + (area.x - f.rect.x)) as usize;
            start..start + area.w as usize
        };
        let mut sum = 0u64;
        for y in area.y..area.y + area.h {
            let (a, b) = (self.data.get(row(self, y))?, other.data.get(row(other, y))?);
            sum += a.iter().zip(b).map(|(a, b)| a.abs_diff(*b) as u64).sum::<u64>();
        }
        Some(sum as f32 / (area.w as f32 * area.h as f32))
    }

    /// The share of small tiles that visibly changed. Catches one new line of text, which a mean
    /// over the whole screen would hide.
    pub fn changed_tiles(&self, other: &GrayFrame) -> usize {
        const TILE: i32 = 16;
        if self.rect != other.rect || self.data.len() != other.data.len() {
            return usize::MAX;
        }
        let (w, h) = (self.rect.w, self.rect.h);
        let mut changed = 0;
        for ty in (0..h).step_by(TILE as usize) {
            for tx in (0..w).step_by(TILE as usize) {
                let (tw, th) = (TILE.min(w - tx), TILE.min(h - ty));
                let mut sum = 0u32;
                for y in ty..ty + th {
                    let s = (y * w + tx) as usize;
                    let e = s + tw as usize;
                    sum += self.data[s..e].iter().zip(&other.data[s..e]).map(|(a, b)| a.abs_diff(*b) as u32).sum::<u32>();
                }
                if sum / (tw * th) as u32 >= 6 {
                    changed += 1;
                }
            }
        }
        changed
    }
}

#[derive(Debug, Clone)]
pub struct Observation {
    pub frame_id: u64,
    pub captured_at: Instant,
    pub jpeg: Arc<Vec<u8>>,
    pub gray: Arc<GrayFrame>,
    pub transform: FrameTransform,
    pub window: WindowInfo,
    pub elements: Vec<UiElement>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(rect: Rect, v: u8) -> GrayFrame {
        GrayFrame { rect, data: vec![v; (rect.w * rect.h) as usize] }
    }

    #[test]
    fn compares_a_patch_with_the_same_area_of_a_larger_frame() {
        let mut big = frame(Rect::new(0, 0, 10, 10), 0);
        big.data[5 * 10 + 5] = 200;
        let patch = frame(Rect::new(5, 5, 1, 1), 200);
        assert_eq!(big.difference(&patch), Some(0.0));
        assert_eq!(big.difference(&frame(Rect::new(50, 50, 2, 2), 0)), None);
    }

    #[test]
    fn notices_a_small_local_change() {
        let a = frame(Rect::new(0, 0, 640, 480), 255);
        let mut b = a.clone();
        assert_eq!(a.changed_tiles(&b), 0);
        for y in 0..12 {
            for x in 0..8 {
                b.data[y * 640 + x] = 0;
            }
        }
        assert_eq!(a.changed_tiles(&b), 1);
    }
}
