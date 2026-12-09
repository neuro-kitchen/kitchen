//! A histogram: bin `i` spans `start + i·width … start + (i+1)·width`, from 0 to `counts[i]`.

use serde::{Deserialize, Serialize};

use crate::model::Ink;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bars {
    pub ink: Ink,
    pub start: f32,
    pub width: f32,
    pub counts: Vec<f32>,
}

impl Bars {
    /// The x span of bin `k`.
    pub fn bin(&self, k: usize) -> (f32, f32) {
        (self.start + k as f32 * self.width, self.start + (k + 1) as f32 * self.width)
    }

    /// The tallest bar overlapping `x` (0 when none).
    pub fn top_within(&self, x: (f32, f32)) -> f32 {
        let mut top = 0.0f32;
        for (k, &n) in self.counts.iter().enumerate() {
            let (a, b) = self.bin(k);
            if b > x.0 && a < x.1 && n.is_finite() {
                top = top.max(n);
            }
        }
        top
    }

    pub fn extent(&self) -> Option<((f32, f32), (f32, f32))> {
        let n = self.counts.len();
        if n == 0 {
            return None;
        }
        let (a, b) = (self.bin(0).0, self.bin(n - 1).1);
        let top = self.counts.iter().copied().filter(|v| v.is_finite()).fold(0.0f32, f32::max);
        Some(((a.min(b), a.max(b)), (0.0, top)))
    }
}
