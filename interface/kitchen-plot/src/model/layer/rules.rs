//! Line segments: whiskers, error bars, medians, raster ticks.

use serde::{Deserialize, Serialize};

use super::extent_of;
use crate::model::Ink;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rules {
    pub ink: Ink,
    pub alpha: f32,
    /// Width in logical px.
    pub width: f32,
    pub segments: Vec<[(f32, f32); 2]>,
}

impl Rules {
    pub fn new(ink: Ink, segments: Vec<[(f32, f32); 2]>) -> Self {
        Self { ink, alpha: 1.0, width: 1.2, segments }
    }

    pub fn extent(&self) -> Option<((f32, f32), (f32, f32))> {
        extent_of(self.segments.iter().flatten().copied())
    }
}
