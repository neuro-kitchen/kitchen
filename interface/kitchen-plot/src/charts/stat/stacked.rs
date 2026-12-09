//! A histogram with its groups stacked: each bin's bar is the groups' counts on top of each
//! other, the whole height the bin's total.

use super::histogram::bin_counts;
use crate::charts::Group;
use crate::model::layer::Bars;
use crate::model::{Chart, Layer};

/// `groups` in `bins` bins over `range` (`None`: every value's), stacked in their order.
pub fn histogram_stacked(groups: &[Group], bins: usize, range: Option<(f64, f64)>, x_label: &str) -> Option<Chart> {
    let (lo, width, counts) = bin_counts(groups, bins, range)?;
    // Running totals, drawn tallest first so each group shows its own share on top of the ones
    // before it
    let mut total = vec![0.0f32; bins.max(1)];
    let mut layers: Vec<Layer> = groups
        .iter()
        .zip(counts)
        .map(|(g, c)| {
            for (t, v) in total.iter_mut().zip(&c) {
                *t += v;
            }
            Layer::Bars(Bars { ink: g.ink, start: lo as f32, width: width as f32, counts: total.clone() })
        })
        .collect();
    layers.reverse();
    Some(Chart::of(layers, x_label, "count")?.from_zero().fit_y())
}
