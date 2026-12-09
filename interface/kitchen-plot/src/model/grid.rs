//! Charts in a grid (correlograms of several units, a template's channels): one view, cells
//! sharing the x range. Arranging many views is kitchen-views' container.

use serde::{Deserialize, Serialize};

use super::chart::Chart;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartGrid {
    pub cells: Vec<Chart>,
    pub cols: usize,
}

impl ChartGrid {
    /// A single chart.
    pub fn one(chart: Chart) -> Self {
        Self { cells: vec![chart], cols: 1 }
    }

    /// `cells` in `cols` columns.
    pub fn of(cells: Vec<Chart>, cols: usize) -> Self {
        Self { cells, cols: cols.max(1) }
    }

    pub fn rows(&self) -> usize {
        self.cells.len().div_ceil(self.cols.max(1)).max(1)
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }
}
