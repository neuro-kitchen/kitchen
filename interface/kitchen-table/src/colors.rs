//! Row and cell coloring rules for curation and status tables.

use std::sync::Arc;

use gpui_kit::Hsla;

/// Optional color overrides for a single cell.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CellStyle {
    /// Background tint for the cell.
    pub background: Option<Hsla>,
    /// Text color override for the cell.
    pub text: Option<Hsla>,
}

/// Optional color overrides for an entire row.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RowStyle {
    /// Background tint for the row (when not selected).
    pub background: Option<Hsla>,
    /// Mark dot color on the left of the row.
    pub mark: Option<Hsla>,
}

/// Supplies dynamic row and cell colors from app domain rules (e.g. quality labels or thresholds).
pub trait RowColorizer: Send + Sync + 'static {
    /// Optional style for table row `row`.
    fn row_style(&self, _row: usize) -> RowStyle {
        RowStyle::default()
    }

    /// Optional style for cell `(row, col)` with formatted text `text` and numeric value `number`.
    fn cell_style(&self, _row: usize, _col: usize, _text: &str, _number: Option<f64>) -> CellStyle {
        CellStyle::default()
    }
}

/// Holds both static per-row mark colors and an optional dynamic [`RowColorizer`].
#[derive(Clone, Default)]
pub(crate) struct ColorRules {
    pub(crate) row_colors: Arc<Vec<Option<Hsla>>>,
    pub(crate) colorizer: Option<Arc<dyn RowColorizer>>,
}

impl ColorRules {
    pub(crate) fn has_marks(&self) -> bool {
        self.row_colors.iter().any(Option::is_some)
    }

    pub(crate) fn row_style(&self, row: usize) -> RowStyle {
        let mut style = self.colorizer.as_ref().map(|c| c.row_style(row)).unwrap_or_default();
        if style.mark.is_none() {
            style.mark = self.row_colors.get(row).copied().flatten();
        }
        style
    }

    pub(crate) fn cell_style(&self, row: usize, col: usize, text: &str, number: Option<f64>) -> CellStyle {
        self.colorizer.as_ref().map(|c| c.cell_style(row, col, text, number)).unwrap_or_default()
    }
}
