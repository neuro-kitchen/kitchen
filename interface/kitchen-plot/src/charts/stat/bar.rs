//! Bars of named values (counts per label, a value per unit), from zero.

use crate::model::layer::Polygons;
use crate::model::{Chart, Ink, Layer};

/// Half a bar's width (x units: bars are 1 apart).
const HALF: f32 = 0.35;

pub fn bar(bars: &[(String, f64, Ink)], y_label: &str) -> Option<Chart> {
    let layers: Vec<Layer> = bars
        .iter()
        .enumerate()
        .filter(|(_, (_, v, _))| v.is_finite())
        .map(|(i, (_, v, ink))| {
            let x = i as f32;
            Layer::Polygons(Polygons::new(*ink, vec![Polygons::rect(x - HALF, 0.0, x + HALF, *v as f32)]))
        })
        .collect();
    let names = bars.iter().map(|b| b.0.clone()).collect();
    let mut c = Chart::of(layers, "", y_label)?.with_categories(names);
    c.y.0 = c.y.0.min(0.0);
    Some(c)
}
