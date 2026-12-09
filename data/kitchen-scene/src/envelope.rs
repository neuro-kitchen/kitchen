//! A series seen at a resolution: `[min, max]` per pixel column and channel. What the store
//! answers and what a trace lane draws, so both sides share it.

use std::ops::Range;

use kitchen_time::TimeRange;

/// A min/max envelope of `channels` over `columns` columns.
#[derive(Clone, Debug, PartialEq)]
pub struct Envelope {
    pub channels: Vec<usize>,
    pub columns: usize,
    /// The samples it covers, and their reference times.
    pub samples: Range<u64>,
    pub time: TimeRange,
    /// `channels.len() × columns`, row by row; NaN where nothing is known yet.
    pub values: Vec<[f32; 2]>,
    /// Whether every column is known (otherwise a pyramid is still building: ask again).
    pub complete: bool,
}

impl Envelope {
    /// Row `r` (the `r`-th channel asked for).
    pub fn row(&self, r: usize) -> &[[f32; 2]] {
        &self.values[r * self.columns..(r + 1) * self.columns]
    }
}
