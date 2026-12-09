//! A probe's recording sites in µm, the highlighted ones (a unit's channels) drawn over the
//! rest in their ink.

use crate::model::layer::Points;
use crate::model::{Chart, Ink, Layer};

/// Every site of `positions`; `highlight` (site, ink) on top.
pub fn probe_layout(positions: &[(f32, f32)], highlight: &[(usize, Ink)]) -> Option<Chart> {
    let mut sites = Points::new(Ink::Unsorted, positions.to_vec());
    (sites.alpha, sites.radius) = (0.7, 2.5);
    let mut layers = vec![Layer::Points(sites)];
    for &(i, ink) in highlight {
        if let Some(&p) = positions.get(i) {
            let mut on = Points::new(ink, vec![p]);
            (on.alpha, on.radius) = (1.0, 3.5);
            layers.push(Layer::Points(on));
        }
    }
    Chart::of(layers, "x (µm)", "y (µm)")
}
