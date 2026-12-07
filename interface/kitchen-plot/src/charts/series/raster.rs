//! Event times as ticks, one row per instance (units, trials), coloured by it.

use crate::model::layer::Rules;
use crate::model::{Chart, Ink, Layer};

/// How much of a row a tick fills.
const TICK: f32 = 0.8;

/// `rows` (top to bottom) of event times within `window` (`None`: all).
pub fn raster(rows: &[(String, Ink, Vec<f64>)], window: Option<(f64, f64)>, x_label: &str) -> Option<Chart> {
    let n = rows.len();
    let layers: Vec<Layer> = rows
        .iter()
        .enumerate()
        .map(|(i, (_, ink, times))| {
            // Row 0 on top
            let y = (n - 1 - i) as f32;
            let segments = times
                .iter()
                .filter(|&&t| window.is_none_or(|(a, b)| t >= a && t <= b))
                .map(|&t| [(t as f32, y - TICK / 2.0), (t as f32, y + TICK / 2.0)])
                .collect();
            let mut r = Rules::new(*ink, segments);
            r.width = 1.0;
            Layer::Rules(r)
        })
        .collect();
    let mut c = Chart::of(layers, x_label, "")?;
    c.y = (-0.6, n as f32 - 0.4);
    if let Some((a, b)) = window {
        c.x = (a as f32, b as f32);
    }
    Some(c)
}
