//! Box plots: quartiles, median, Tukey's whiskers, the values past them; one per group at
//! x = 0, 1, 2…

use crate::charts::{Group, names};
use crate::model::layer::{Points, Polygons, Rules};
use crate::model::{Chart, Ink, Layer};
use crate::transform::{quantiles::box_stats, sorted_finite};

/// Half a box's width (x units: groups are 1 apart).
const HALF: f32 = 0.25;

pub fn box_plot(groups: &[Group], y_label: &str) -> Option<Chart> {
    let mut layers = Vec::new();
    for (i, g) in groups.iter().enumerate() {
        let Some(s) = box_stats(&sorted_finite(&g.values)) else { continue };
        let x = i as f32;
        let f = |v: f64| v as f32;
        let mut body = Polygons::new(g.ink, vec![Polygons::rect(x - HALF, f(s.q1), x + HALF, f(s.q3))]);
        body.alpha = 0.55;
        body.outline = true;
        layers.push(Layer::Polygons(body));
        let mut lines = Rules::new(
            g.ink,
            vec![
                [(x, f(s.q3)), (x, f(s.high))],
                [(x, f(s.q1)), (x, f(s.low))],
                [(x - HALF * 0.5, f(s.high)), (x + HALF * 0.5, f(s.high))],
                [(x - HALF * 0.5, f(s.low)), (x + HALF * 0.5, f(s.low))],
            ],
        );
        lines.width = 1.0;
        layers.push(Layer::Rules(lines));
        let mut median = Rules::new(Ink::Text, vec![[(x - HALF, f(s.median)), (x + HALF, f(s.median))]]);
        median.width = 2.0;
        layers.push(Layer::Rules(median));
        if !s.outliers.is_empty() {
            let mut out = Points::new(g.ink, s.outliers.iter().map(|&v| (x, v as f32)).collect());
            out.alpha = 0.8;
            layers.push(Layer::Points(out));
        }
    }
    Some(Chart::of(layers, "", y_label)?.with_categories(names(groups)))
}
