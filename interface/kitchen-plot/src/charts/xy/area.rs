//! A band between `lower` and `upper` (a confidence band, a range over trials), with the
//! middle line when given.

use crate::model::layer::{Area, Axis, Lines};
use crate::model::{Chart, Ink, Layer};

pub fn area(
    ink: Ink,
    x: Vec<f32>,
    lower: Vec<f32>,
    upper: Vec<f32>,
    middle: Option<Vec<f32>>,
    x_label: &str,
    y_label: &str,
) -> Option<Chart> {
    let mut layers = Vec::new();
    if let Some(m) = middle {
        layers.push(Layer::Lines(Lines::one(ink, x.iter().copied().zip(m).collect())));
    }
    layers.insert(0, Layer::Area(Area { ink, alpha: 0.3, along: Axis::X, at: x, lower, upper }));
    Chart::of(layers, x_label, y_label)
}
