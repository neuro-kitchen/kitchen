//! A grid of values coloured by the palette's heat map (a matrix, a place map, a 2-D density).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Heatmap {
    /// The span the grid covers on each axis.
    pub x: (f32, f32),
    pub y: (f32, f32),
    pub cols: usize,
    pub rows: usize,
    /// `rows × cols`, row by row, row 0 at the bottom (y's low end); NaN draws nothing.
    pub values: Vec<f32>,
    /// The values mapped to the ends of the colour map (`None`: the finite values' range).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<(f32, f32)>,
}

impl Heatmap {
    /// The range colours span.
    pub fn value_range(&self) -> (f32, f32) {
        if let Some(r) = self.range {
            return r;
        }
        let (lo, hi) = self
            .values
            .iter()
            .filter(|v| v.is_finite())
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
        if lo <= hi { (lo, hi) } else { (0.0, 1.0) }
    }

    pub fn extent(&self) -> Option<((f32, f32), (f32, f32))> {
        (self.cols > 0 && self.rows > 0).then_some((self.x, self.y))
    }
}
