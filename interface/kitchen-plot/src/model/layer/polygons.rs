//! Filled polygons: hexagon bins, boxes, bars of categories; coloured by ink or by value.

use serde::{Deserialize, Serialize};

use super::extent_of;
use crate::model::Ink;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Polygons {
    pub ink: Ink,
    pub alpha: f32,
    pub polygons: Vec<Vec<(f32, f32)>>,
    /// One value per polygon, coloured on the heat map over `range` (empty: all in `ink`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<(f32, f32)>,
    /// An outline in `ink` around each.
    #[serde(default)]
    pub outline: bool,
}

impl Polygons {
    pub fn new(ink: Ink, polygons: Vec<Vec<(f32, f32)>>) -> Self {
        Self { ink, alpha: 0.85, polygons, values: Vec::new(), range: None, outline: false }
    }

    /// An axis-aligned rectangle as a polygon.
    pub fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<(f32, f32)> {
        vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
    }

    /// The range values span.
    pub fn value_range(&self) -> (f32, f32) {
        self.range.unwrap_or_else(|| {
            let (lo, hi) = self
                .values
                .iter()
                .filter(|v| v.is_finite())
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
            if lo <= hi { (lo, hi) } else { (0.0, 1.0) }
        })
    }

    pub fn extent(&self) -> Option<((f32, f32), (f32, f32))> {
        extent_of(self.polygons.iter().flatten().copied())
    }
}
