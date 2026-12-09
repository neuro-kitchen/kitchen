//! Polylines in data coordinates (waveforms, curves, contours, trajectories).

use serde::{Deserialize, Serialize};

use super::extent_of;
use crate::model::Ink;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lines {
    pub ink: Ink,
    pub alpha: f32,
    /// Width in logical px.
    pub width: f32,
    pub lines: Vec<Vec<(f32, f32)>>,
}

impl Lines {
    /// One opaque line, 1.2 px wide.
    pub fn one(ink: Ink, line: Vec<(f32, f32)>) -> Self {
        Self { ink, alpha: 1.0, width: 1.2, lines: vec![line] }
    }

    pub fn extent(&self) -> Option<((f32, f32), (f32, f32))> {
        extent_of(self.lines.iter().flatten().copied())
    }
}
