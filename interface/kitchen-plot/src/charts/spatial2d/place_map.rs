//! Where an animal spent its time (occupancy, s per bin), or a cell's firing rate there
//! (events per second of occupancy); bins never visited draw nothing.

use crate::model::layer::{Heatmap, extent_of};
use crate::model::{Chart, Layer};

/// `positions` sampled every `dt` s in `bins × bins` over their extent; with `events` (the
/// positions at each event), the rate map instead.
pub fn place_map(
    positions: &[(f32, f32)],
    dt: f64,
    bins: usize,
    events: Option<&[(f32, f32)]>,
    unit: &str,
) -> Option<Chart> {
    let (x, y) = extent_of(positions.iter().copied())?;
    let bins = bins.max(2);
    let (w, h) = ((x.1 - x.0).max(1e-6), (y.1 - y.0).max(1e-6));
    let bin_of = |&(px, py): &(f32, f32)| {
        let (i, j) = (((px - x.0) / w * bins as f32) as usize, ((py - y.0) / h * bins as f32) as usize);
        (px.is_finite() && py.is_finite()).then(|| j.min(bins - 1) * bins + i.min(bins - 1))
    };
    let mut occupancy = vec![0.0f32; bins * bins];
    for b in positions.iter().filter_map(bin_of) {
        occupancy[b] += dt as f32;
    }
    let values: Vec<f32> = match events {
        None => occupancy.iter().map(|&o| if o > 0.0 { o } else { f32::NAN }).collect(),
        Some(ev) => {
            let mut n = vec![0.0f32; bins * bins];
            for b in ev.iter().filter_map(bin_of) {
                n[b] += 1.0;
            }
            n.iter().zip(&occupancy).map(|(&k, &o)| if o > 0.0 { k / o } else { f32::NAN }).collect()
        }
    };
    let layer = Heatmap { x, y, cols: bins, rows: bins, values, range: None };
    let mut c = Chart::of(vec![Layer::Heatmap(layer)], format!("x ({unit})"), format!("y ({unit})"))?;
    (c.x, c.y) = (x, y);
    c.title = if events.is_some() { "rate (Hz)".into() } else { "occupancy (s)".into() };
    Some(c)
}
