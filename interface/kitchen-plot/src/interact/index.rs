//! The points of a chart in buckets, built once per chart: the nearest point and a lasso's
//! points are found among a few buckets, not every point (a sorting has millions of spikes).

use super::hit::Hit;
use super::polygon::{bounds, inside};
use crate::model::{Chart, Layer};

/// Buckets per side.
const SIDE: usize = 128;

pub struct PointIndex {
    x: (f32, f32),
    y: (f32, f32),
    /// Each bucket's points: (layer, index).
    buckets: Vec<Vec<(u32, u32)>>,
    /// Every point's coordinates, by (layer, index) through `layer_start`.
    coords: Vec<(f32, f32)>,
    layer_start: Vec<usize>,
}

impl PointIndex {
    /// The points of `chart`'s point layers (other layers are not picked).
    pub fn of(chart: &Chart) -> Self {
        let (x, y) = (chart.x, chart.y);
        let mut index =
            PointIndex { x, y, buckets: vec![Vec::new(); SIDE * SIDE], coords: Vec::new(), layer_start: Vec::new() };
        for (l, layer) in chart.layers.iter().enumerate() {
            index.layer_start.push(index.coords.len());
            let Layer::Points(p) = layer else { continue };
            for (i, &pt) in p.points.iter().enumerate() {
                index.coords.push(pt);
                if let Some(b) = index.bucket(pt) {
                    index.buckets[b].push((l as u32, i as u32));
                }
            }
        }
        index
    }

    pub fn len(&self) -> usize {
        self.coords.len()
    }

    pub fn is_empty(&self) -> bool {
        self.coords.is_empty()
    }

    fn cell_of(&self, v: f32, (a, b): (f32, f32)) -> Option<usize> {
        let f = (v - a) / (b - a);
        (f.is_finite() && (0.0..=1.0).contains(&f)).then(|| ((f * SIDE as f32) as usize).min(SIDE - 1))
    }

    fn bucket(&self, (px, py): (f32, f32)) -> Option<usize> {
        Some(self.cell_of(py, self.y)? * SIDE + self.cell_of(px, self.x)?)
    }

    /// The bucket span covering `[a, b]` on an axis (clamped to the index).
    fn span(&self, (a, b): (f32, f32), r: (f32, f32)) -> (usize, usize) {
        let f = |v: f32| (((v - r.0) / (r.1 - r.0)) * SIDE as f32).floor().clamp(0.0, (SIDE - 1) as f32) as usize;
        (f(a.min(b)), f(a.max(b)))
    }

    /// The point `hit` stands for.
    pub fn point(&self, hit: Hit) -> Option<(f32, f32)> {
        self.coords.get(self.layer_start.get(hit.layer)? + hit.index).copied()
    }

    /// Points within `rx`, `ry` of `p` (data units), each with its distance in those radii.
    pub fn near(&self, p: (f32, f32), rx: f32, ry: f32) -> impl Iterator<Item = (Hit, f32)> + '_ {
        let (cx, cy) = (self.span((p.0 - rx, p.0 + rx), self.x), self.span((p.1 - ry, p.1 + ry), self.y));
        (cy.0..=cy.1).flat_map(move |by| (cx.0..=cx.1).map(move |bx| by * SIDE + bx)).flat_map(move |b| {
            self.buckets[b].iter().filter_map(move |&(l, i)| {
                let hit = Hit { layer: l as usize, index: i as usize };
                let q = self.point(hit)?;
                let d = ((q.0 - p.0) / rx).hypot((q.1 - p.1) / ry);
                (d <= 1.0).then_some((hit, d))
            })
        })
    }

    /// Every point inside `polygon` (data units), in layer and index order.
    pub fn in_polygon(&self, polygon: &[(f32, f32)]) -> Vec<Hit> {
        if polygon.len() < 3 {
            return Vec::new();
        }
        let (bx, by) = bounds(polygon);
        let (cx, cy) = (self.span(bx, self.x), self.span(by, self.y));
        let mut hits = Vec::new();
        for row in cy.0..=cy.1 {
            for col in cx.0..=cx.1 {
                for &(l, i) in &self.buckets[row * SIDE + col] {
                    let hit = Hit { layer: l as usize, index: i as usize };
                    if self.point(hit).is_some_and(|q| inside(q, polygon)) {
                        hits.push(hit);
                    }
                }
            }
        }
        hits.sort_unstable();
        hits
    }
}
