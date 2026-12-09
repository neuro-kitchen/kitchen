//! Tick labels at fractions of the plot area.

use crate::model::ChartGrid;
use crate::scale::{GridView as _, Range2, tick_label, ticks};

/// A label at a fraction (0–1) along its axis: x from the left, y from the top.
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub at: f32,
    pub text: String,
}

/// What the axes of a grid say for a visible range.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AxisLabels {
    pub x: Vec<Label>,
    /// Empty for grids (each cell has its own y).
    pub y: Vec<Label>,
    pub x_name: String,
    pub y_name: String,
    /// Each cell's title, by cell.
    pub titles: Vec<(usize, String)>,
}

/// The labels of `grid` viewed at `view`: categories by name when the chart has them.
pub fn labels(grid: &ChartGrid, view: &Range2) -> AxisLabels {
    let Some(first) = grid.cells.first() else { return AxisLabels::default() };
    let frac_x = |v: f32| (v - view.x.0) / (view.x.1 - view.x.0);
    let x: Vec<Label> = if first.x_categories.is_empty() {
        ticks(view.x, 6).into_iter().map(|v| Label { at: frac_x(v), text: tick_label(v) }).collect()
    } else {
        first.x_categories.iter().enumerate().map(|(i, n)| Label { at: frac_x(i as f32), text: n.clone() }).collect()
    };
    let y = if grid.cells.len() == 1 {
        let y = grid.cell_y(0, view);
        ticks(y, 4).into_iter().map(|v| Label { at: 1.0 - (v - y.0) / (y.1 - y.0), text: tick_label(v) }).collect()
    } else {
        Vec::new()
    };
    let inside = |l: &Label| (0.0..=1.0).contains(&l.at);
    AxisLabels {
        x: x.into_iter().filter(inside).collect(),
        y: y.into_iter().filter(inside).collect(),
        x_name: first.x_label.clone(),
        y_name: first.y_label.clone(),
        titles: grid
            .cells
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.title.is_empty())
            .map(|(i, c)| (i, c.title.clone()))
            .collect(),
    }
}
