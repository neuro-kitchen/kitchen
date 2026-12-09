//! A matrix as a heat map (similarities, correlations, a confusion matrix): row 0 on top, as
//! it is read.

use crate::model::layer::Heatmap;
use crate::model::{Chart, Layer};

/// `values` (`rows × cols`, row-major, row 0 first) with its rows' and columns' names.
pub fn matrix(
    values: &[f32],
    rows: usize,
    cols: usize,
    col_names: Vec<String>,
    range: Option<(f32, f32)>,
    y_label: &str,
) -> Option<Chart> {
    if rows == 0 || cols == 0 || values.len() < rows * cols {
        return None;
    }
    // The layer's row 0 is at the bottom
    let flipped: Vec<f32> = (0..rows).rev().flat_map(|r| values[r * cols..(r + 1) * cols].iter().copied()).collect();
    let layer =
        Heatmap { x: (-0.5, cols as f32 - 0.5), y: (-0.5, rows as f32 - 0.5), cols, rows, values: flipped, range };
    let mut c = Chart::of(vec![Layer::Heatmap(layer)], "", y_label)?;
    (c.x, c.y) = ((-0.5, cols as f32 - 0.5), (-0.5, rows as f32 - 0.5));
    if col_names.len() == cols {
        c.x_categories = col_names;
    }
    Some(c)
}
