//! Builders: data in, a [`Chart`](crate::Chart) out. One chart per file; each family in its
//! folder. A builder returns `None` when there is nothing finite to draw.

pub mod series;
pub mod spatial2d;
pub mod stat;
pub mod xy;

use crate::model::{Ink, Rows};

/// One group of values (a unit's, a condition's): what statistics charts compare.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: String,
    pub ink: Ink,
    pub values: Vec<f64>,
}

impl Group {
    pub fn new(name: impl Into<String>, ink: Ink, values: Vec<f64>) -> Self {
        Self { name: name.into(), ink, values }
    }
}

/// One group of points, optionally rows of an entity (what a lasso selects).
#[derive(Debug, Clone, PartialEq)]
pub struct XyGroup {
    pub ink: Ink,
    pub points: Vec<(f32, f32)>,
    pub rows: Rows,
}

impl XyGroup {
    pub fn new(ink: Ink, points: Vec<(f32, f32)>) -> Self {
        Self { ink, points, rows: Rows::none() }
    }

    pub fn with_rows(mut self, rows: Rows) -> Self {
        self.rows = rows;
        self
    }
}

/// The names of `groups`, for categorical x axes.
pub(crate) fn names(groups: &[Group]) -> Vec<String> {
    groups.iter().map(|g| g.name.clone()).collect()
}
