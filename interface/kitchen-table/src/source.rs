//! Paged row sources for large or server-backed tables ([`TableView::set_source`](crate::TableView::set_source)),
//! including [`DataFrameRows`] backed directly by [`kitchen_dataframe::TableView`].

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use gpui_kit::SharedString;
use kitchen_dataframe::TableView as DataFrameView;

use crate::compute::{ColumnSummary, number_summary, text_summary};
use crate::data::{Column, TableData};
use crate::options::TableSpec;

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

    /// Every column's summary over all the source's rows (none: the source has no summaries;
    /// the summary row then stays empty).
    fn summaries(&self, _spec: &TableSpec) -> Option<Vec<ColumnSummary>> {
        None
    }
}

/// A [`RowSource`] backed by a [`kitchen_dataframe::TableView`] and a base row subset (after
/// screen filters/search), applying the grid's sort and toolbar filter off the UI thread.
pub struct DataFrameRows {
    model: Arc<DataFrameView>,
    base: Arc<Vec<usize>>,
    name: SharedString,
    last: Mutex<Option<(RowView, Arc<Vec<usize>>)>>,
}

impl DataFrameRows {
    /// Creates a paged source over `base` rows of `model`, named `name`.
    pub fn new(model: Arc<DataFrameView>, base: Arc<Vec<usize>>, name: impl Into<SharedString>) -> Self {
        Self { model, base, name: name.into(), last: Mutex::new(None) }
    }

    /// The grid's column headers (names and kinds, no values).
    pub fn columns(&self) -> TableData {
        TableData::new(self.name.clone(), (0..self.model.names.len()).map(|c| self.column(c, &[])).collect())
    }

    /// Total rows before the grid's own toolbar filter.
    pub fn total(&self) -> usize {
        self.base.len()
    }

    /// The rows in `view`'s order (cached across page requests for the same view).
    pub fn order(&self, view: &RowView) -> Arc<Vec<usize>> {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((v, o)) = last.as_ref()
            && v == view
        {
            return o.clone();
        }
        let m = &self.model;
        let mut order: Vec<usize> = match &view.only {
            Some((c, value)) => self.base.iter().copied().filter(|&r| m.text[*c][r] == value.as_ref()).collect(),
            None => self.base.as_ref().clone(),
        };
        if let Some((c, ascending)) = view.sort {
            if m.numeric[c] {
                order.sort_by(|&a, &b| match (m.num[c][a], m.num[c][b]) {
                    (Some(x), Some(y)) => {
                        let o = x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal);
                        if ascending { o } else { o.reverse() }
                    }
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                });
            } else {
                order.sort_by(|&a, &b| {
                    let o = m.text[c][a].cmp(&m.text[c][b]);
                    if ascending { o } else { o.reverse() }
                });
            }
        }
        let order = Arc::new(order);
        *last = Some((view.clone(), order.clone()));
        order
    }

    fn column(&self, c: usize, rows: &[usize]) -> Column {
        let m = &self.model;
        let name = m.names[c].clone();
        if m.numeric[c] {
            Column::numbers(name, rows.iter().map(|&r| m.num[c][r]).collect())
        } else {
            Column::text(
                name,
                rows.iter()
                    .map(|&r| {
                        let t = &m.text[c][r];
                        (!t.is_empty()).then(|| SharedString::from(t.clone()))
                    })
                    .collect(),
            )
        }
    }
}

impl RowSource for DataFrameRows {
    fn rows(&self, view: &RowView, start: usize, len: usize) -> Result<Page, String> {
        let order = self.order(view);
        let end = (start + len).min(order.len());
        let rows: Vec<usize> = order.get(start..end).map(<[usize]>::to_vec).unwrap_or_default();
        let data =
            TableData::new(self.name.clone(), (0..self.model.names.len()).map(|c| self.column(c, &rows)).collect());
        Ok(Page { start, total: order.len(), data, rows })
    }

    /// The summaries of the base rows, each column read once, the columns split over threads.
    fn summaries(&self, spec: &TableSpec) -> Option<Vec<ColumnSummary>> {
        let m = &self.model;
        let base = &self.base;
        let columns: Vec<usize> = (0..m.names.len()).collect();
        Some(kitchen_threads::map(&columns, |&c| {
            if m.numeric[c] {
                number_summary(kitchen_dataframe::describe_numbers(base.iter().map(|&r| m.num[c][r]), spec.bins))
            } else {
                text_summary(base.iter().map(|&r| Some(m.text[c][r].as_str()).filter(|t| !t.is_empty())), spec)
            }
        }))
    }
}

/// The pages a [`TableView`](crate::TableView) holds.
pub(crate) struct Pages {
    pub(crate) source: Arc<dyn RowSource>,
    pub(crate) view: RowView,
    pub(crate) total: usize,
    pub(crate) pages: HashMap<usize, Arc<Page>>,
    pub(crate) asked: HashSet<usize>,
    pub(crate) generation: u64,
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

    pub(crate) fn set_view(&mut self, view: RowView) {
        self.view = view;
        self.pages.clear();
        self.asked.clear();
        self.generation += 1;
    }

    pub(crate) fn at(&self, i: usize) -> Option<(&Arc<Page>, usize)> {
        let p = self.pages.get(&(i / PAGE))?;
        let k = i - p.start;
        (k < p.data.rows()).then_some((p, k))
    }

    pub(crate) fn missing(&mut self, range: std::ops::Range<usize>) -> Vec<usize> {
        if range.is_empty() {
            return Vec::new();
        }
        let (first, last) = (range.start / PAGE, (range.end - 1) / PAGE);
        let want: Vec<usize> =
            (first..=last).filter(|p| !self.pages.contains_key(p) && !self.asked.contains(p)).collect();
        self.asked.extend(want.iter().copied());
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

    pub(crate) fn held_rows(&self) -> Vec<usize> {
        let mut pages: Vec<&Arc<Page>> = self.pages.values().collect();
        pages.sort_by_key(|p| p.start);
        pages.iter().flat_map(|p| (0..p.data.rows()).map(|k| p.row(k))).collect()
    }
}
