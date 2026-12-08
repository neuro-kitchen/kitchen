//! Counts in equal bins; every group on the same bins. The y range fits the visible bars.

use kitchen_math::stats::describe::bin_counts as counts_in;

use crate::charts::Group;
use crate::model::layer::Bars;
use crate::model::{Chart, Layer};
use crate::transform::sorted_finite;

/// `groups` in `bins` bins over `range` (`None`: every group's values).
pub fn histogram(groups: &[Group], bins: usize, range: Option<(f64, f64)>, x_label: &str) -> Option<Chart> {
    let (lo, width, counts) = bin_counts(groups, bins, range)?;
    let layers = groups
        .iter()
        .zip(counts)
        .map(|(g, counts)| Layer::Bars(Bars { ink: g.ink, start: lo as f32, width: width as f32, counts }))
        .collect();
    Some(Chart::of(layers, x_label, "count")?.from_zero().fit_y())
}

/// Each group's counts in `bins` equal bins over `range` (`None`: every value's): the start, the
/// bin width and the counts by group.
pub(crate) fn bin_counts(groups: &[Group], bins: usize, range: Option<(f64, f64)>) -> Option<(f64, f64, Vec<Vec<f32>>)> {
    let bins = bins.max(1);
    let all: Vec<f64> = groups.iter().flat_map(|g| g.values.iter().copied()).collect();
    let sorted = sorted_finite(&all);
    let (lo, hi) = range.or_else(|| Some((*sorted.first()?, *sorted.last()?)))?;
    let width = if hi > lo { (hi - lo) / bins as f64 } else { 1.0 };
    let counts = groups
        .iter()
        .map(|g| counts_in(&g.values, lo, hi, bins).into_iter().map(|c| c as f32).collect())
        .collect();
    Some((lo, width, counts))
}
