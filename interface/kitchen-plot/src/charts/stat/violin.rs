//! Violins: each group's density mirrored around x = 0, 1, 2…, its quartiles and median inside.

use crate::charts::{Group, names};
use crate::model::layer::{Area, Axis, Rules};
use crate::model::{Chart, Ink, Layer};
use crate::transform::{bandwidth, kde, quantiles::box_stats, sorted_finite};

/// The widest violin's half width (x units).
const HALF: f64 = 0.4;
const POINTS: usize = 128;

pub fn violin(groups: &[Group], y_label: &str) -> Option<Chart> {
    let mut layers = Vec::new();
    for (i, g) in groups.iter().enumerate() {
        let sorted = sorted_finite(&g.values);
        let Some(s) = box_stats(&sorted) else { continue };
        let bw = bandwidth::silverman(&sorted);
        let (lo, hi) = kde::support(&sorted, bw);
        let curve = kde::gaussian(&sorted, bw, lo, hi, POINTS);
        let peak = curve.iter().map(|p| p.1).fold(0.0f64, f64::max).max(f64::MIN_POSITIVE);
        let x = i as f64;
        let half: Vec<f64> = curve.iter().map(|p| p.1 / peak * HALF).collect();
        layers.push(Layer::Area(Area {
            ink: g.ink,
            alpha: 0.55,
            along: Axis::Y,
            at: curve.iter().map(|p| p.0 as f32).collect(),
            lower: half.iter().map(|h| (x - h) as f32).collect(),
            upper: half.iter().map(|h| (x + h) as f32).collect(),
        }));
        let xf = x as f32;
        let mut quartiles = Rules::new(Ink::Text, vec![[(xf, s.q1 as f32), (xf, s.q3 as f32)]]);
        quartiles.width = 3.0;
        let mut median = Rules::new(Ink::Text, vec![[(xf - 0.12, s.median as f32), (xf + 0.12, s.median as f32)]]);
        median.width = 2.0;
        layers.push(Layer::Rules(quartiles));
        layers.push(Layer::Rules(median));
    }
    Some(Chart::of(layers, "", y_label)?.with_categories(names(groups)))
}
