//! A chart's layers, one kind per file. Every kind knows the extent of its data.

pub mod area;
pub mod bars;
pub mod heatmap;
pub mod lines;
pub mod marker;
pub mod points;
pub mod polygons;
pub mod rules;

use serde::{Deserialize, Serialize};

pub use area::Area;
pub use bars::Bars;
pub use heatmap::Heatmap;
pub use lines::Lines;
pub use marker::Marker;
pub use points::Points;
pub use polygons::Polygons;
pub use rules::Rules;

/// An axis of a chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    #[default]
    X,
    Y,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "layer", rename_all = "snake_case")]
pub enum Layer {
    Lines(Lines),
    Points(Points),
    Bars(Bars),
    Marker(Marker),
    Heatmap(Heatmap),
    Area(Area),
    Polygons(Polygons),
    Rules(Rules),
}

impl Layer {
    /// The x and y extent of its finite values (`None`: none, or a kind that spans any range).
    pub fn extent(&self) -> Option<((f32, f32), (f32, f32))> {
        match self {
            Layer::Lines(l) => l.extent(),
            Layer::Points(p) => p.extent(),
            Layer::Bars(b) => b.extent(),
            Layer::Marker(_) => None,
            Layer::Heatmap(h) => h.extent(),
            Layer::Area(a) => a.extent(),
            Layer::Polygons(p) => p.extent(),
            Layer::Rules(r) => r.extent(),
        }
    }
}

/// The extent of `points`' finite values.
pub fn extent_of(points: impl IntoIterator<Item = (f32, f32)>) -> Option<((f32, f32), (f32, f32))> {
    let mut x = (f32::INFINITY, f32::NEG_INFINITY);
    let mut y = (f32::INFINITY, f32::NEG_INFINITY);
    for (a, b) in points {
        if a.is_finite() && b.is_finite() {
            x = (x.0.min(a), x.1.max(a));
            y = (y.0.min(b), y.1.max(b));
        }
    }
    (x.0 <= x.1).then_some((x, y))
}
