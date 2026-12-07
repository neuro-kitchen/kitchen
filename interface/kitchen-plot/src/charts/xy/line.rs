//! Lines through points, one per series.

use crate::model::layer::Lines;
use crate::model::{Chart, Ink, Layer};

pub fn line(series: Vec<(Ink, Vec<(f32, f32)>)>, x_label: &str, y_label: &str) -> Option<Chart> {
    let layers = series.into_iter().map(|(ink, pts)| Layer::Lines(Lines::one(ink, pts))).collect();
    Chart::of(layers, x_label, y_label)
}
