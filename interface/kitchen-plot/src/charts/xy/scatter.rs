//! Points coloured by group; unsorted groups first, so instances draw over them.

use crate::charts::XyGroup;
use crate::model::layer::Points;
use crate::model::{Chart, Ink, Layer};

/// A scatter of `groups` with squares of `radius` logical px.
pub fn scatter(mut groups: Vec<XyGroup>, radius: f32, x_label: &str, y_label: &str) -> Option<Chart> {
    groups.sort_by_key(|g| g.ink != Ink::Unsorted);
    let layers = groups
        .into_iter()
        .map(|g| Layer::Points(Points { ink: g.ink, alpha: 0.6, radius, points: g.points, rows: g.rows }))
        .collect();
    Chart::of(layers, x_label, y_label)
}
