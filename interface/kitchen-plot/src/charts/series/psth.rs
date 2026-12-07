//! A peri-stimulus time histogram: events around each trigger, as a rate.

use crate::model::layer::{Bars, Marker};
use crate::model::{Chart, Ink, Layer};

/// The rate (Hz) of ascending `events` in bins of `bin` s over `window` (s, around each of
/// `triggers`), averaged over the triggers; a marker at the trigger.
pub fn psth(events: &[f64], triggers: &[f64], window: (f64, f64), bin: f64, ink: Ink) -> Option<Chart> {
    if triggers.is_empty() || !(bin > 0.0) || !(window.1 > window.0) {
        return None;
    }
    let bins = ((window.1 - window.0) / bin).ceil() as usize;
    let mut counts = vec![0.0f32; bins];
    for &t in triggers {
        let (a, b) = (events.partition_point(|&e| e < t + window.0), events.partition_point(|&e| e < t + window.1));
        for &e in &events[a..b] {
            counts[(((e - t - window.0) / bin) as usize).min(bins - 1)] += 1.0;
        }
    }
    let scale = 1.0 / (triggers.len() as f64 * bin) as f32;
    counts.iter_mut().for_each(|c| *c *= scale);
    let layers = vec![
        Layer::Bars(Bars { ink, start: window.0 as f32, width: bin as f32, counts }),
        Layer::Marker(Marker { x: 0.0 }),
    ];
    Some(Chart::of(layers, "time from trigger (s)", "rate (Hz)")?.from_zero().fit_y())
}
