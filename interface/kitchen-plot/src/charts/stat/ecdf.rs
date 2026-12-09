//! Cumulative distributions as steps, one per group: medians and tails compared at a glance.

use crate::charts::Group;
use crate::model::layer::Lines;
use crate::model::{Chart, Layer};
use crate::transform::{ecdf as cdf, sorted_finite};

pub fn ecdf(groups: &[Group], x_label: &str) -> Option<Chart> {
    let layers: Vec<Layer> = groups
        .iter()
        .filter_map(|g| {
            let steps = cdf::steps(&sorted_finite(&g.values));
            (!steps.is_empty()).then(|| {
                Layer::Lines(Lines::one(g.ink, steps.into_iter().map(|(x, f)| (x as f32, f as f32)).collect()))
            })
        })
        .collect();
    let mut c = Chart::of(layers, x_label, "proportion")?;
    c.y = (0.0, 1.02);
    Some(c)
}
