//! The interactive GPUI table surface shared by every neuro-kitchen app: virtualized rows,
//! collapsible per-column summaries, paged [`RowSource`] support (including [`DataFrameRows`] over
//! [`kitchen_dataframe`]), row/cell color rules, and async cached row thumbnails.

#![warn(missing_docs)]

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, EventEmitter, SharedString, Task, UniformListScrollHandle};

pub mod colors;
pub mod compute;
pub mod data;
pub mod fit;
mod header;
pub mod options;
mod rows;
pub mod source;
mod summary;
pub mod thumbnails;
mod update;

#[cfg(test)]
mod tests;

pub use colors::{CellStyle, RowColorizer, RowStyle};
pub use compute::{
    ColumnSummary, CpuSummarizer, Shape, Summarizer, click_selection, cpu_histogram, distinct_text, sort_order,
    summarize, summarize_column, view_order,
};
pub use data::{BarRange, Column, TableData, Values};
pub use options::{
    BarColor, Density, HeaderStyle, Lines, Selection, SummaryStart, TableEvent, TableOptions, TableSpec, TableStyle,
    Toolbar,
};
pub use source::{DataFrameRows, KEPT, PAGE, Page, RowSource, RowView};
pub use thumbnails::{
    DEFAULT_THUMBNAIL_WIDTH, MAX_CACHED_THUMBNAILS, ThumbnailPixels, ThumbnailProvider, ThumbnailRequest,
    ThumbnailState, ThumbnailStyle,
};

/// The row marks' column (px).
pub(crate) const MARK_W: f32 = 18.;
/// The toolbar line's height (px).
pub(crate) const TOOLBAR_H: f32 = 34.;

/// The table view.
pub struct TableView {
    pub(crate) id: SharedString,
    pub(crate) data: Arc<TableData>,
    pub(crate) spec: TableSpec,
    pub(crate) options: TableOptions,
    pub(crate) style: TableStyle,
    pub(crate) roles: Vec<Option<SharedString>>,
    pub(crate) summaries: Option<Arc<Vec<ColumnSummary>>>,
    pub(crate) order: Option<Arc<Vec<usize>>>,
    pub(crate) order_gen: u64,
    pub(crate) sort: Option<(usize, bool)>,
    pub(crate) filter: Option<SharedString>,
    pub(crate) filter_values: Vec<SharedString>,
    pub(crate) colors: colors::ColorRules,
    pub(crate) bar_ranges: Vec<Option<(f64, f64)>>,
    pub(crate) selected_rows: BTreeSet<usize>,
    pub(crate) anchor: Option<usize>,
    pub(crate) selected: Option<usize>,
    pub(crate) manual: HashMap<usize, f32>,
    /// Each column's width fitted to its content ([`fit::natural_widths`], before the floor).
    pub(crate) natural: Vec<f32>,
    pub(crate) scroll: UniformListScrollHandle,
    pub(crate) width: Rc<Cell<f32>>,
    pub(crate) drag: Option<(usize, f32, f32)>,
    pub(crate) summary_task: Option<Task<()>>,
    pub(crate) sort_task: Option<Task<()>>,
    pub(crate) summarizer: Arc<dyn Summarizer>,
    pub(crate) paged: Option<source::Pages>,
    pub(crate) thumbnails: Option<thumbnails::ThumbnailCache>,
    pub(crate) menu_open: bool,
}

impl EventEmitter<TableEvent> for TableView {}

impl TableView {
    /// An empty table; `id` keeps its elements apart from another table's in the same window.
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            data: Arc::new(TableData::default()),
            spec: TableSpec::default(),
            options: TableOptions::default(),
            style: TableStyle::default(),
            roles: Vec::new(),
            summaries: None,
            order: None,
            order_gen: 0,
            sort: None,
            filter: None,
            filter_values: Vec::new(),
            colors: colors::ColorRules::default(),
            bar_ranges: Vec::new(),
            selected_rows: BTreeSet::new(),
            anchor: None,
            selected: None,
            manual: HashMap::new(),
            natural: Vec::new(),
            scroll: UniformListScrollHandle::new(),
            width: Rc::new(Cell::new(0.)),
            drag: None,
            summary_task: None,
            sort_task: None,
            summarizer: Arc::new(CpuSummarizer),
            paged: None,
            thumbnails: None,
            menu_open: false,
        }
    }

    /// Computes the summaries with `by` (a backend) instead of the CPU.
    pub fn with_summarizer(mut self, by: Arc<dyn Summarizer>) -> Self {
        self.summarizer = by;
        self
    }

    /// With `options` (set before the data; [`TableView::set_options`] later).
    pub fn with_options(mut self, options: TableOptions) -> Self {
        self.spec.summary = options.summary == SummaryStart::Open;
        self.options = options;
        self
    }

    /// With `style`.
    pub fn with_style(mut self, style: TableStyle) -> Self {
        self.style = style;
        self
    }

    /// With a dynamic row/cell colorizer.
    pub fn with_colorizer(mut self, colorizer: Arc<dyn RowColorizer>) -> Self {
        self.colors.colorizer = Some(colorizer);
        self
    }

    /// With an async row thumbnail provider and initial persisted [`ThumbnailState`].
    pub fn with_thumbnails(mut self, provider: Arc<dyn ThumbnailProvider>, state: ThumbnailState) -> Self {
        self.thumbnails = Some(thumbnails::ThumbnailCache::new(provider, state));
        self
    }
}

/// The view's own entity, made for `data` (convenience for apps).
pub fn table(id: impl Into<SharedString>, data: Arc<TableData>, cx: &mut App) -> gpui_kit::Entity<TableView> {
    use gpui_kit::AppContext as _;
    cx.new(|cx| {
        let mut t = TableView::new(id);
        t.set_data(data, cx);
        t
    })
}
