//! Each group's mean with its spread (SD, SEM, or a 95 % interval of the mean) as a bar.

use crate::charts::{Group, names};
use crate::model::layer::{Points, Rules};
use crate::model::{Chart, Layer};
use kitchen_math::stats::describe::mean_sd;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spread {
    Sd,
    Sem,
    /// ±1.96 SEM.
    Ci95,
}

pub fn error_bars(groups: &[Group], spread: Spread, y_label: &str) -> Option<Chart> {
    let mut layers = Vec::new();
    for (i, g) in groups.iter().enumerate() {
        let finite: Vec<f64> = g.values.iter().copied().filter(|v| v.is_finite()).collect();
        let (mean, sd) = mean_sd(&finite);
        if !mean.is_finite() {
            continue;
        }
        let sem = sd / (finite.len() as f64).sqrt();
        let e = match spread {
            Spread::Sd => sd,
            Spread::Sem => sem,
            Spread::Ci95 => 1.96 * sem,
        };
        let e = if e.is_finite() { e } else { 0.0 };
        let (x, lo, hi) = (i as f32, (mean - e) as f32, (mean + e) as f32);
        layers.push(Layer::Rules(Rules::new(g.ink, vec![
            [(x, lo), (x, hi)],
            [(x - 0.1, lo), (x + 0.1, lo)],
            [(x - 0.1, hi), (x + 0.1, hi)],
        ])));
        let mut dot = Points::new(g.ink, vec![(x, mean as f32)]);
        (dot.alpha, dot.radius) = (1.0, 3.0);
        layers.push(Layer::Points(dot));
    }
    Some(Chart::of(layers, "", y_label)?.with_categories(names(groups)))
}
