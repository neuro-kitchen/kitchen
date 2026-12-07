//! A path through space, drawn for the rows a time binding shows (a trail up to the cursor),
//! its last point marked. The range is the whole path's, so the view does not jump.

use std::ops::Range;

use crate::model::layer::{Lines, Points, extent_of};
use crate::model::{Chart, Ink, Layer, chart::pad};

/// `path` (positions in time order) with `shown` of it drawn.
pub fn trajectory(path: &[(f32, f32)], shown: Range<usize>, ink: Ink, unit: &str) -> Option<Chart> {
    let (x, y) = extent_of(path.iter().copied())?;
    let shown = shown.start.min(path.len())..shown.end.min(path.len());
    let trail: Vec<(f32, f32)> = path[shown].to_vec();
    let mut layers = Vec::new();
    if let Some(&last) = trail.last() {
        let mut now = Points::new(Ink::Text, vec![last]);
        (now.alpha, now.radius) = (1.0, 3.0);
        layers.push(Layer::Lines(Lines { ink, alpha: 0.8, width: 1.2, lines: vec![trail] }));
        layers.push(Layer::Points(now));
    }
    Some(Chart::with_extent(layers, pad(x, 0.04), pad(y, 0.04), format!("x ({unit})"), format!("y ({unit})")))
}
