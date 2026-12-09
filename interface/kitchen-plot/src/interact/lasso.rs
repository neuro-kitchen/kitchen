//! A lasso drawn on a plot: fractions of the plot area while it is drawn, the data polygon
//! when it closes.

use crate::scale::Range2;

/// Points closer than this (fraction of the plot) to the last one are not added.
const MIN_STEP: f32 = 0.002;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lasso {
    /// Fractions of the plot area (x from the left, y from the top).
    pub path: Vec<(f32, f32)>,
}

impl Lasso {
    pub fn start(at: (f32, f32)) -> Self {
        Self { path: vec![at] }
    }

    /// Adds the pointer's position (skipped when it barely moved).
    pub fn extend(&mut self, at: (f32, f32)) {
        if self.path.last().is_none_or(|l| (l.0 - at.0).hypot(l.1 - at.1) >= MIN_STEP) {
            self.path.push(at);
        }
    }

    /// Whether it holds an area (3 points or more).
    pub fn is_closed(&self) -> bool {
        self.path.len() >= 3
    }

    /// The polygon in the data's units for the range `view` it was drawn on.
    pub fn polygon(&self, view: &Range2) -> Vec<(f32, f32)> {
        self.path.iter().map(|&f| view.at(f)).collect()
    }
}
