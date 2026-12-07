//! Points (scatters, features, amplitudes), each optionally a row of an entity.

use serde::{Deserialize, Serialize};

use super::extent_of;
use crate::model::{Ink, Rows};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Points {
    pub ink: Ink,
    pub alpha: f32,
    /// Half the side of the square drawn, in logical px.
    pub radius: f32,
    pub points: Vec<(f32, f32)>,
    /// The row each point is (what a lasso selects).
    #[serde(default, skip_serializing_if = "Rows::is_empty")]
    pub rows: Rows,
}

impl Points {
    pub fn new(ink: Ink, points: Vec<(f32, f32)>) -> Self {
        Self { ink, alpha: 0.6, radius: 1.6, points, rows: Rows::none() }
    }

    pub fn with_rows(mut self, rows: Rows) -> Self {
        self.rows = rows;
        self
    }

    pub fn extent(&self) -> Option<((f32, f32), (f32, f32))> {
        extent_of(self.points.iter().copied())
    }
}
