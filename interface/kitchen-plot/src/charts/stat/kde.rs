//! Density curves (Silverman's bandwidth), filled faintly, one per group.

use crate::charts::Group;
use crate::model::layer::{Area, Axis, Lines};
use crate::model::{Chart, Layer};
use crate::transform::{bandwidth, kde as density, sorted_finite};

/// Points each curve is drawn with.
const POINTS: usize = 256;

pub fn kde(groups: &[Group], x_label: &str) -> Option<Chart> {
    let mut layers = Vec::new();
    for g in groups {
        let sorted = sorted_finite(&g.values);
        if sorted.is_empty() {
            continue;
        }
        let bw = bandwidth::silverman(&sorted);
        let (lo, hi) = density::support(&sorted, bw);
        let curve = density::gaussian(&sorted, bw, lo, hi, POINTS);
        let at: Vec<f32> = curve.iter().map(|p| p.0 as f32).collect();
        let d: Vec<f32> = curve.iter().map(|p| p.1 as f32).collect();
        layers.push(Layer::Area(Area {
            ink: g.ink,
            alpha: 0.2,
            along: Axis::X,
            at: at.clone(),
            lower: vec![0.0; d.len()],
            upper: d.clone(),
        }));
        layers.push(Layer::Lines(Lines::one(g.ink, at.into_iter().zip(d).collect())));
    }
    Some(Chart::of(layers, x_label, "density")?.from_zero())
}
