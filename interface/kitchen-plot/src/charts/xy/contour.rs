//! Density contours of points: a 2-D KDE on a grid, lines at fractions of its peak.

use crate::model::layer::{Rules, extent_of};
use crate::model::{Chart, Ink, Layer, chart::pad};
use crate::transform::{bandwidth, kde, sorted_finite};

/// Grid cells per side.
const GRID: usize = 96;

/// Contours of `points` at `levels` fractions (0–1) of the density's peak, darkest outside.
pub fn contour(points: &[(f32, f32)], levels: &[f64], x_label: &str, y_label: &str) -> Option<Chart> {
    let (x, y) = extent_of(points.iter().copied())?;
    let xs = sorted_finite(&points.iter().map(|p| p.0 as f64).collect::<Vec<_>>());
    let ys = sorted_finite(&points.iter().map(|p| p.1 as f64).collect::<Vec<_>>());
    let bw = (bandwidth::scott(&xs), bandwidth::scott(&ys));
    let (x, y) = (pad(x, 0.15), pad(y, 0.15));
    let (x, y) = ((x.0 as f64, x.1 as f64), (y.0 as f64, y.1 as f64));
    let grid = kde::gaussian_2d(points, bw, x, y, GRID, GRID);
    let peak = grid.iter().copied().fold(0.0f64, f64::max);
    if !(peak > 0.0) {
        return None;
    }
    let layers = levels
        .iter()
        .enumerate()
        .map(|(k, &f)| {
            let segs = crate::transform::contour::segments(&grid, GRID, GRID, x, y, f * peak);
            Layer::Rules(Rules::new(Ink::Series(k), segs))
        })
        .collect();
    Chart::of(layers, x_label, y_label)
}
