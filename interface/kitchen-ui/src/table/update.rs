//! New values for the table shown: the same columns, so the sort, the filter, the widths and the
//! rows selected stay ([`TableView::set_data`] starts over).

use std::sync::Arc;

use gpui_kit::Context;

use super::{TableData, TableView, bar_range, distinct_text};

impl TableView {
    /// Shows `data`, newer values of the table shown. With the same columns (names and kinds) the
    /// sort, the toolbar's filter, the column widths and the selected column stay, and so do the
    /// selected rows that still exist (an app whose rows moved selects them again,
    /// [`TableView::set_selected_rows`]). With other columns it is [`TableView::set_data`].
    pub fn update_data(&mut self, data: Arc<TableData>, cx: &mut Context<Self>) {
        if Arc::ptr_eq(&self.data, &data) {
            return;
        }
        if self.paged.is_some() || !same_columns(&self.data, &data) {
            self.set_data(data, cx);
            return;
        }
        let rows = data.rows();
        // The order shown holds until the new one is worked out, when it fits
        if rows != self.data.rows() {
            self.order = None;
        }
        self.data = data;
        self.selected_rows.retain(|&r| r < rows);
        self.anchor = self.anchor.filter(|&r| r < rows);
        self.bar_ranges = self.data.columns.iter().map(bar_range).collect();
        self.filter_values =
            self.options.toolbar.as_ref().map(|t| distinct_text(&self.data, t.column)).unwrap_or_default();
        if self.filter.as_ref().is_some_and(|f| !self.filter_values.contains(f)) {
            self.filter = None;
        }
        self.resummarize(cx);
        self.refresh_order(cx);
        cx.notify();
    }

    /// The column sorted by, and whether ascending (`None`: the table's own order).
    pub fn sort(&self) -> Option<(usize, bool)> {
        self.sort
    }

    /// Sorts by column `.0`, ascending when `.1` (`None`: the table's own order; a column the
    /// table does not have is ignored).
    pub fn set_sort(&mut self, sort: Option<(usize, bool)>, cx: &mut Context<Self>) {
        if sort.is_some_and(|(c, _)| c >= self.data.columns.len()) {
            return;
        }
        self.sort = sort;
        self.refresh_order(cx);
    }
}

/// Whether `b` has `a`'s columns: names and kinds, in order.
fn same_columns(a: &TableData, b: &TableData) -> bool {
    a.columns.len() == b.columns.len()
        && a.columns
            .iter()
            .zip(&b.columns)
            .all(|(x, y)| x.name == y.name && x.values.is_number() == y.values.is_number())
}
