//! A band between two curves: a KDE's fill, a violin's body, a confidence band.

use serde::{Deserialize, Serialize};

use super::{Axis, extent_of};
use crate::model::Ink;

/// Along x: at each `at[i]` (x) the band spans `lower[i]..upper[i]` in y. Along y: at each
/// `at[i]` (y) it spans `lower[i]..upper[i]` in x (violins stand on the x axis this way).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub ink: Ink,
    pub alpha: f32,
    #[serde(default)]
    pub along: Axis,
    pub at: Vec<f32>,
    pub lower: Vec<f32>,
    pub upper: Vec<f32>,
}

impl Area {
    /// Its outline, as a polygon in data coordinates (lower side out, upper side back).
    pub fn outline(&self) -> Vec<(f32, f32)> {
        let n = self.at.len().min(self.lower.len()).min(self.upper.len());
        let point = |a: f32, v: f32| match self.along {
            Axis::X => (a, v),
            Axis::Y => (v, a),
        };
        let mut out: Vec<(f32, f32)> = (0..n).map(|i| point(self.at[i], self.lower[i])).collect();
        out.extend((0..n).rev().map(|i| point(self.at[i], self.upper[i])));
        out
    }

    pub fn extent(&self) -> Option<((f32, f32), (f32, f32))> {
        extent_of(self.outline())
    }
}
