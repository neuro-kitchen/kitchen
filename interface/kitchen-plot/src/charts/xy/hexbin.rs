//! Hexagon bins coloured by count: a scatter too dense to read as points.

use crate::model::layer::{Polygons, extent_of};
use crate::model::{Chart, Ink, Layer};
use crate::transform::hexbin::{HexGrid, counts};

/// `points` in `across` hexagons across their x range.
pub fn hexbin(points: &[(f32, f32)], across: usize, x_label: &str, y_label: &str) -> Option<Chart> {
    let (x, y) = extent_of(points.iter().copied())?;
    let grid = HexGrid::new((x.0 as f64, x.1 as f64), (y.0 as f64, y.1 as f64), across);
    let bins = counts(points, &grid);
    let mut layer = Polygons::new(Ink::Grid, bins.iter().map(|&(k, _)| grid.hexagon(k)).collect());
    layer.alpha = 1.0;
    layer.values = bins.iter().map(|&(_, n)| n as f32).collect();
    layer.range = Some((0.0, bins.iter().map(|b| b.1).max().unwrap_or(1) as f32));
    Chart::of(vec![Layer::Polygons(layer)], x_label, y_label)
}
