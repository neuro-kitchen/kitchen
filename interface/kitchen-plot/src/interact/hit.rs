//! The mark under the pointer.

use super::index::PointIndex;

/// Point `index` of layer `layer` of a chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hit {
    pub layer: usize,
    pub index: usize,
}

/// The point nearest `p` within `rx`, `ry` (data units: a few pixels' worth), if any.
pub fn nearest(index: &PointIndex, p: (f32, f32), rx: f32, ry: f32) -> Option<Hit> {
    index.near(p, rx, ry).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(h, _)| h)
}
