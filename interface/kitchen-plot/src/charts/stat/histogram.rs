//! Counts in equal bins; every group on the same bins. The y range fits the visible bars.

use crate::charts::Group;
use crate::model::layer::Bars;
use crate::model::{Chart, Layer};
use crate::transform::sorted_finite;

/// `groups` in `bins` bins over `range` (`None`: every group's values).
pub fn histogram(groups: &[Group], bins: usize, range: Option<(f64, f64)>, x_label: &str) -> Option<Chart> {
    let bins = bins.max(1);
    let all: Vec<f64> = groups.iter().flat_map(|g| g.values.iter().copied()).collect();
    let sorted = sorted_finite(&all);
    let (lo, hi) = range.or_else(|| Some((*sorted.first()?, *sorted.last()?)))?;
    let width = if hi > lo { (hi - lo) / bins as f64 } else { 1.0 };
    let layers = groups
        .iter()
        .map(|g| {
            let mut counts = vec![0.0f32; bins];
            for &v in g.values.iter().filter(|v| v.is_finite() && **v >= lo && **v <= hi) {
                counts[(((v - lo) / width) as usize).min(bins - 1)] += 1.0;
            }
            Layer::Bars(Bars { ink: g.ink, start: lo as f32, width: width as f32, counts })
        })
        .collect();
    Some(Chart::of(layers, x_label, "count")?.from_zero().fit_y())
}
