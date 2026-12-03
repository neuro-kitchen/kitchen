//! The table's rows from somewhere else, a page at a time ([`TableView::set_source`]): a table too
//! large to hold, or one a server keeps. The widget knows only how many rows the view has; the
//! rows on screen are asked of a [`RowSource`] off the UI thread, [`PAGE`] at a time, and kept
//! while they are near. Sorting and the toolbar's filter go to the source, which answers the rows
//! in the view's order; the summaries come from the app ([`TableView::set_summaries`]).
//!
//! [`TableView::set_source`]: crate::table::TableView::set_source
//! [`TableView::set_summaries`]: crate::table::TableView::set_summaries

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui_kit::SharedString;

use crate::table::TableData;

/// Rows asked for at once.
pub const PAGE: usize = 256;
/// Pages kept: those on screen and around them (the rest are asked again when scrolled back).
pub const KEPT: usize = 24;

/// The view a source applies before it answers: sorted by a column, filtered to one value of the
/// toolbar's column.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct RowView {
    /// `(column, ascending)`.
    pub sort: Option<(usize, bool)>,
    /// `(column, value)`: only the rows whose column reads `value`.
    pub only: Option<(usize, SharedString)>,
}

/// Rows of a view.
#[derive(Debug, Clone, Default)]
pub struct Page {
    /// The first row's place in the view.
    pub start: usize,
    /// The rows the view has.
    pub total: usize,
    /// The rows: the table's columns, these rows only.
    pub data: TableData,
    /// Each row's number in the table (for selection and row marks); empty: `start..`.
    pub rows: Vec<usize>,
}

impl Page {
    /// Row `k` of the page's number in the table.
    pub fn row(&self, k: usize) -> usize {
        self.rows.get(k).copied().unwrap_or(self.start + k)
    }
}

/// Where the rows come from. Called off the UI thread (a worker in a browser build with
/// threads), so it may wait for a server.
pub trait RowSource: Send + Sync + 'static {
    /// `len` rows of `view` from `start` (fewer at its end).
    fn rows(&self, view: &RowView, start: usize, len: usize) -> Result<Page, String>;
}

/// The pages a [`TableView`](crate::table::TableView) holds.
pub(crate) struct Pages {
    pub(crate) source: Arc<dyn RowSource>,
    pub(crate) view: RowView,
    /// The rows of the view (the first answer says).
    pub(crate) total: usize,
    pub(crate) pages: HashMap<usize, Arc<Page>>,
    /// Pages asked for and not back yet.
    pub(crate) asked: HashSet<usize>,
    /// Changes with the view: answers for an older view are dropped.
    pub(crate) generation: u64,
    /// Why the last page failed.
    pub(crate) error: Option<String>,
}

impl Pages {
    pub(crate) fn new(source: Arc<dyn RowSource>, total: usize) -> Self {
        Self {
            source,
            view: RowView::default(),
            total,
            pages: HashMap::new(),
            asked: HashSet::new(),
            generation: 0,
            error: None,
        }
    }

    /// A new view: every page goes.
    pub(crate) fn set_view(&mut self, view: RowView) {
        self.view = view;
        self.pages.clear();
        self.asked.clear();
        self.generation += 1;
    }

    /// The page holding view row `i`, and the row's place in it.
    pub(crate) fn at(&self, i: usize) -> Option<(&Arc<Page>, usize)> {
        let p = self.pages.get(&(i / PAGE))?;
        let k = i - p.start;
        (k < p.data.rows()).then_some((p, k))
    }

    /// The pages rows `range` need that are neither here nor asked for (marked asked).
    pub(crate) fn missing(&mut self, range: std::ops::Range<usize>) -> Vec<usize> {
        if range.is_empty() {
            return Vec::new();
        }
        let (first, last) = (range.start / PAGE, (range.end - 1) / PAGE);
        let want: Vec<usize> =
            (first..=last).filter(|p| !self.pages.contains_key(p) && !self.asked.contains(p)).collect();
        self.asked.extend(want.iter().copied());
        // Keep the pages near the screen
        if self.pages.len() > KEPT {
            let middle = (first + last) / 2;
            let mut far: Vec<usize> = self.pages.keys().copied().collect();
            far.sort_by_key(|p| std::cmp::Reverse(p.abs_diff(middle)));
            for p in far.into_iter().take(self.pages.len() - KEPT) {
                self.pages.remove(&p);
            }
        }
        want
    }

    /// Page `page`'s answer for `generation`.
    pub(crate) fn arrived(&mut self, generation: u64, page: usize, answer: Result<Page, String>) {
        if generation != self.generation {
            return;
        }
        self.asked.remove(&page);
        match answer {
            Ok(p) => {
                self.total = p.total;
                self.error = None;
                self.pages.insert(page, Arc::new(p));
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// The table rows of the view rows held, in view order (unheld rows are left out).
    pub(crate) fn held_rows(&self) -> Vec<usize> {
        let mut pages: Vec<&Arc<Page>> = self.pages.values().collect();
        pages.sort_by_key(|p| p.start);
        pages.iter().flat_map(|p| (0..p.data.rows()).map(|k| p.row(k))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::table::{Column, TableData};

    struct Numbers(usize);

    impl RowSource for Numbers {
        fn rows(&self, view: &RowView, start: usize, len: usize) -> Result<Page, String> {
            let mut all: Vec<usize> = (0..self.0).collect();
            if view.sort == Some((0, false)) {
                all.reverse();
            }
            let end = (start + len).min(all.len());
            let rows = all[start.min(end)..end].to_vec();
            let data = TableData::new("n", vec![Column::numbers("n", rows.iter().map(|r| Some(*r as f64)).collect())]);
            Ok(Page { start, total: all.len(), data, rows })
        }
    }

    #[test]
    fn pages_are_asked_once_kept_near_and_dropped_with_the_view() {
        let source = Arc::new(Numbers(10_000));
        let mut pages = Pages::new(source.clone(), 10_000);
        assert_eq!(pages.missing(0..40), vec![0]);
        assert!(pages.missing(0..40).is_empty(), "asked already");
        let g = pages.generation;
        pages.arrived(g, 0, source.rows(&pages.view, 0, PAGE));
        let (p, k) = pages.at(5).unwrap();
        assert_eq!(p.row(k), 5);
        assert_eq!(pages.missing(250..270), vec![1]);
        // A new view: old pages go, a late answer for the old view is dropped
        pages.set_view(RowView { sort: Some((0, false)), only: None });
        pages.arrived(g, 1, source.rows(&RowView::default(), PAGE, PAGE));
        assert!(pages.at(300).is_none());
        let g = pages.generation;
        pages.arrived(g, 0, source.rows(&pages.view, 0, PAGE));
        let (p, k) = pages.at(0).unwrap();
        assert_eq!(p.row(k), 9_999);
        // Only so many pages are kept
        for page in 0..40 {
            let rows = source.rows(&pages.view, page * PAGE, PAGE);
            pages.arrived(g, page, rows);
            pages.missing(page * PAGE..page * PAGE + 1);
        }
        assert!(pages.pages.len() <= KEPT + 1);
        assert!(pages.held_rows().len() <= (KEPT + 1) * PAGE);
    }
}
