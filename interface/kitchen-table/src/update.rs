//! State mutations, sorting/filtering updates, and async paging/thumbnail fetches for [`TableView`].

use std::sync::Arc;

use gpui_kit::{Context, Hsla, SharedString};

use crate::TableView;
use crate::colors::RowColorizer;
use crate::compute::{ColumnSummary, bar_range, click_selection, distinct_text, view_order};
use crate::data::TableData;
use crate::options::{Selection, SummaryStart, TableEvent, TableOptions, TableSpec, TableStyle};
use crate::source::{PAGE, Pages, RowSource, RowView};
use crate::thumbnails::{ThumbnailCache, ThumbnailProvider, ThumbnailRequest, ThumbnailState};

impl TableView {
    /// Summaries computed elsewhere (a server's answer, a cache), in column order.
    pub fn set_summaries(&mut self, summaries: Arc<Vec<ColumnSummary>>, cx: &mut Context<Self>) {
        self.summary_task = None;
        self.summaries = Some(summaries);
        cx.notify();
    }

    /// Changes the options: the summary starts again as they say, the toolbar's filter clears.
    pub fn set_options(&mut self, options: TableOptions, cx: &mut Context<Self>) {
        self.spec.summary = options.summary == SummaryStart::Open;
        self.options = options;
        self.filter = None;
        self.filter_values =
            self.options.toolbar.as_ref().map(|t| distinct_text(&self.data, t.column)).unwrap_or_default();
        if self.summaries.is_none() && self.summary_task.is_none() {
            self.resummarize(cx);
        }
        self.refresh_order(cx);
    }

    /// The options.
    pub fn options(&self) -> &TableOptions {
        &self.options
    }

    /// Changes the style.
    pub fn set_style(&mut self, style: TableStyle, cx: &mut Context<Self>) {
        self.style = style;
        cx.notify();
    }

    /// The style.
    pub fn style(&self) -> &TableStyle {
        &self.style
    }

    /// Each row's mark colour, in table order (`None`: no mark).
    pub fn set_row_colors(&mut self, colors: Vec<Option<Hsla>>, cx: &mut Context<Self>) {
        self.colors.row_colors = Arc::new(colors);
        cx.notify();
    }

    /// Sets or clears the dynamic row/cell colorizer.
    pub fn set_colorizer(&mut self, colorizer: Option<Arc<dyn RowColorizer>>, cx: &mut Context<Self>) {
        self.colors.colorizer = colorizer;
        cx.notify();
    }

    /// Sets or replaces the row thumbnail provider and its state.
    pub fn set_thumbnails(
        &mut self,
        provider: Option<Arc<dyn ThumbnailProvider>>,
        state: ThumbnailState,
        cx: &mut Context<Self>,
    ) {
        self.thumbnails = provider.map(|p| ThumbnailCache::new(p, state));
        cx.notify();
    }

    /// Current persisted thumbnail state, if a provider is configured.
    pub fn thumbnail_state(&self) -> Option<ThumbnailState> {
        self.thumbnails.as_ref().map(|t| t.state.clone())
    }

    /// Turns row thumbnails on or off and emits [`TableEvent::ThumbnailsChanged`].
    pub fn set_thumbnails_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if let Some(t) = self.thumbnails.as_mut() {
            t.set_enabled(enabled);
            cx.emit(TableEvent::ThumbnailsChanged(t.state.clone()));
            cx.notify();
        }
    }

    /// Selects a thumbnail style by id and emits [`TableEvent::ThumbnailsChanged`].
    pub fn set_thumbnail_style(&mut self, style: SharedString, cx: &mut Context<Self>) {
        if let Some(t) = self.thumbnails.as_mut() {
            t.set_style(style);
            t.set_enabled(true);
            cx.emit(TableEvent::ThumbnailsChanged(t.state.clone()));
            cx.notify();
        }
    }

    /// The selected rows (rows of the table, ascending).
    pub fn selected_rows(&self) -> Vec<usize> {
        self.selected_rows.iter().copied().collect()
    }

    /// Selects `rows` (rows of the table), as the app decides; no event is sent.
    pub fn set_selected_rows(&mut self, rows: impl IntoIterator<Item = usize>, cx: &mut Context<Self>) {
        self.selected_rows = rows.into_iter().collect();
        self.anchor = self.selected_rows.first().copied();
        cx.notify();
    }

    /// The toolbar's filter (`None`: every row).
    pub fn filter(&self) -> Option<&SharedString> {
        self.filter.as_ref()
    }

    /// Filters the rows to those whose toolbar column reads `value` (`None`: every row).
    pub fn set_filter(&mut self, value: Option<SharedString>, cx: &mut Context<Self>) {
        self.filter = value;
        self.refresh_order(cx);
    }

    /// The values the toolbar's menu offers (after its "All" entry).
    pub fn filter_values(&self) -> &[SharedString] {
        &self.filter_values
    }

    /// Shows rows from a paged [`RowSource`].
    pub fn set_source(&mut self, columns: TableData, total: usize, source: Arc<dyn RowSource>, cx: &mut Context<Self>) {
        self.data = Arc::new(columns);
        self.natural = crate::fit::natural_widths(&self.data, &self.spec, 0.);
        self.sort = None;
        self.order = None;
        self.selected = None;
        self.selected_rows.clear();
        self.anchor = None;
        self.manual.clear();
        self.roles.clear();
        self.bar_ranges = self.data.columns.iter().map(bar_range).collect();
        self.summary_task = None;
        self.summaries = None;
        self.filter = None;
        self.paged = Some(Pages::new(source, total));
        if let Some(t) = self.thumbnails.as_mut() {
            t.clear();
        }
        self.resummarize(cx);
        cx.notify();
    }

    /// The rows the view has (sorted and filtered): held, or the source's.
    pub fn row_count(&self) -> usize {
        match (&self.paged, &self.order) {
            (Some(p), _) => p.total,
            (None, Some(o)) => o.len(),
            (None, None) => self.data.rows(),
        }
    }

    /// Why the source's last page failed.
    pub fn source_error(&self) -> Option<&str> {
        self.paged.as_ref().and_then(|p| p.error.as_deref())
    }

    /// The values the toolbar's menu offers, as the app knows them (a table from a source).
    pub fn set_filter_values(&mut self, values: Vec<SharedString>, cx: &mut Context<Self>) {
        self.filter_values = values;
        cx.notify();
    }

    pub(crate) fn fetch_page(&mut self, page: usize, cx: &mut Context<Self>) {
        let Some(p) = &self.paged else { return };
        let (source, view, generation) = (p.source.clone(), p.view.clone(), p.generation);
        let work = cx.background_executor().spawn(async move { source.rows(&view, page * PAGE, PAGE) });
        cx.spawn(async move |this, cx| {
            let answer = work.await;
            let _ = this.update(cx, |t, cx| {
                if let Some(p) = t.paged.as_mut() {
                    p.arrived(generation, page, answer);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn fetch_thumbnail(&mut self, row: usize, width: u32, height: u32, cx: &mut Context<Self>) {
        let Some(cache) = self.thumbnails.as_mut() else { return };
        let Some(style) = cache.active_style() else { return };
        if !cache.request(row) {
            return;
        }
        let (provider, generation) = (cache.provider.clone(), cache.generation);
        let req = ThumbnailRequest { row, width, height, style };
        let work =
            cx.background_executor().spawn(async move { provider.render(&req).and_then(|px| px.to_render_image()) });
        cx.spawn(async move |this, cx| {
            let image = work.await;
            let _ = this.update(cx, |t, cx| {
                if let Some(c) = t.thumbnails.as_mut() {
                    c.arrived(generation, row, image);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The rows shown, in the order shown (from a source, the rows held).
    pub fn shown_rows(&self) -> Vec<usize> {
        if let Some(p) = &self.paged {
            return p.held_rows();
        }
        match &self.order {
            Some(o) => o.as_ref().clone(),
            None => (0..self.data.rows()).collect(),
        }
    }

    /// A click on the row shown at `pos` (`shift`: range; `toggle`: ctrl or cmd).
    pub fn click_row(&mut self, pos: usize, shift: bool, toggle: bool, cx: &mut Context<Self>) {
        if self.options.selection == Selection::None {
            return;
        }
        let order = self.shown_rows();
        let pos = match &self.paged {
            Some(p) => match p.at(pos) {
                Some((page, k)) => order.iter().position(|&r| r == page.row(k)).unwrap_or(usize::MAX),
                None => return,
            },
            None => pos,
        };
        let (rows, anchor) =
            click_selection(&self.selected_rows, self.anchor, &order, pos, self.options.selection, shift, toggle);
        self.selected_rows = rows;
        self.anchor = anchor;
        cx.emit(TableEvent::RowsSelected(self.selected_rows()));
        cx.notify();
    }

    pub(crate) fn pick_filter(&mut self, i: usize, cx: &mut Context<Self>) {
        let value = i.checked_sub(1).and_then(|k| self.filter_values.get(k).cloned());
        if value != self.filter {
            self.set_filter(value.clone(), cx);
            cx.emit(TableEvent::FilterChanged(value));
        }
    }

    /// Shows `data` (summaries computed off the UI thread); sort, selection, and widths reset.
    pub fn set_data(&mut self, data: Arc<TableData>, cx: &mut Context<Self>) {
        if !Arc::ptr_eq(&self.data, &data) || self.paged.is_some() {
            self.paged = None;
            self.data = data;
            self.natural = crate::fit::natural_widths(&self.data, &self.spec, 0.);
            self.sort = None;
            self.order = None;
            self.selected = None;
            self.selected_rows.clear();
            self.anchor = None;
            self.manual.clear();
            self.roles.clear();
            self.bar_ranges = self.data.columns.iter().map(bar_range).collect();
            self.filter_values =
                self.options.toolbar.as_ref().map(|t| distinct_text(&self.data, t.column)).unwrap_or_default();
            if self.filter.as_ref().is_some_and(|f| !self.filter_values.contains(f)) {
                self.filter = None;
            }
            if let Some(t) = self.thumbnails.as_mut() {
                t.clear();
            }
            self.resummarize(cx);
            self.refresh_order(cx);
        }
        cx.notify();
    }

    /// Shows `data`, newer values of the same table: keeps sort, filter, widths, and selection.
    pub fn update_data(&mut self, data: Arc<TableData>, cx: &mut Context<Self>) {
        if Arc::ptr_eq(&self.data, &data) {
            return;
        }
        if self.paged.is_some() || !same_columns(&self.data, &data) {
            self.set_data(data, cx);
            return;
        }
        let rows = data.rows();
        if rows != self.data.rows() {
            self.order = None;
        }
        self.data = data;
        self.natural = crate::fit::natural_widths(&self.data, &self.spec, 0.);
        self.selected_rows.retain(|&r| r < rows);
        self.anchor = self.anchor.filter(|&r| r < rows);
        self.bar_ranges = self.data.columns.iter().map(bar_range).collect();
        self.filter_values =
            self.options.toolbar.as_ref().map(|t| distinct_text(&self.data, t.column)).unwrap_or_default();
        if self.filter.as_ref().is_some_and(|f| !self.filter_values.contains(f)) {
            self.filter = None;
        }
        if let Some(t) = self.thumbnails.as_mut() {
            t.clear();
        }
        self.resummarize(cx);
        self.refresh_order(cx);
        cx.notify();
    }

    /// The column sorted by, and whether ascending (`None`: table order).
    pub fn sort(&self) -> Option<(usize, bool)> {
        self.sort
    }

    /// Sorts by column `.0`, ascending when `.1`.
    pub fn set_sort(&mut self, sort: Option<(usize, bool)>, cx: &mut Context<Self>) {
        if sort.is_some_and(|(c, _)| c >= self.data.columns.len()) {
            return;
        }
        self.sort = sort;
        self.refresh_order(cx);
    }

    /// The table shown.
    pub fn data(&self) -> &Arc<TableData> {
        &self.data
    }

    /// The settings (a change of bins or text limits computes summaries again).
    pub fn set_spec(&mut self, spec: TableSpec, cx: &mut Context<Self>) {
        let again = spec.bins != self.spec.bins
            || spec.top_values != self.spec.top_values
            || spec.many_unique != self.spec.many_unique;
        self.spec = spec;
        if again {
            self.resummarize(cx);
        }
        cx.notify();
    }

    /// The settings.
    pub fn spec(&self) -> &TableSpec {
        &self.spec
    }

    /// Each column's role tag, in column order (`None`: no tag).
    pub fn set_roles(&mut self, roles: Vec<Option<SharedString>>, cx: &mut Context<Self>) {
        self.roles = roles;
        cx.notify();
    }

    /// Folds or unfolds the summary (none when options turn it off).
    pub fn toggle_summary(&mut self, cx: &mut Context<Self>) {
        if self.options.summary != SummaryStart::Off {
            self.spec.summary = !self.spec.summary;
            cx.emit(TableEvent::SummaryToggled(self.spec.summary));
        }
        cx.notify();
    }

    /// The selected column.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Selects column `col` (or none), as a click on its summary does.
    pub fn select(&mut self, col: Option<usize>, cx: &mut Context<Self>) {
        self.selected = col;
        cx.emit(TableEvent::Selected(col));
        cx.notify();
    }

    /// The summaries, once computed.
    pub fn summaries(&self) -> Option<&Arc<Vec<ColumnSummary>>> {
        self.summaries.as_ref()
    }

    pub(crate) fn resummarize(&mut self, cx: &mut Context<Self>) {
        self.summaries = None;
        if self.options.summary == SummaryStart::Off || self.options.compact {
            self.summary_task = None;
            return;
        }
        let spec = self.spec.clone();
        let work = match &self.paged {
            // A source: its own summaries over all its rows (none: the row stays empty)
            Some(p) => {
                let source = p.source.clone();
                cx.background_executor().spawn(async move { source.summaries(&spec).unwrap_or_default() })
            }
            None => {
                let (data, by) = (self.data.clone(), self.summarizer.clone());
                cx.background_executor().spawn(async move { by.summarize(&data, &spec) })
            }
        };
        self.summary_task = Some(cx.spawn(async move |this, cx| {
            let done = work.await;
            let _ = this.update(cx, |t, cx| {
                t.summaries = Some(Arc::new(done));
                cx.notify();
            });
        }));
    }

    pub(crate) fn cycle_sort(&mut self, col: usize, cx: &mut Context<Self>) {
        self.sort = match self.sort {
            Some((c, true)) if c == col => Some((col, false)),
            Some((c, false)) if c == col => None,
            _ => Some((col, true)),
        };
        self.refresh_order(cx);
    }

    pub(crate) fn refresh_order(&mut self, cx: &mut Context<Self>) {
        self.order_gen += 1;
        let generation = self.order_gen;
        let only = self.filter.clone().zip(self.options.toolbar.as_ref().map(|t| t.column));
        if let Some(p) = self.paged.as_mut() {
            p.set_view(RowView { sort: self.sort, only: only.map(|(v, c)| (c, v)) });
            self.order = None;
            cx.notify();
            return;
        }
        if self.sort.is_none() && only.is_none() {
            self.order = None;
            self.sort_task = None;
            cx.notify();
            return;
        }
        let (data, sort) = (self.data.clone(), self.sort);
        let work = cx
            .background_executor()
            .spawn(async move { view_order(&data, sort, only.as_ref().map(|(v, c)| (*c, v.as_ref()))) });
        self.sort_task = Some(cx.spawn(async move |this, cx| {
            let order = work.await;
            let _ = this.update(cx, |t, cx| {
                if t.order_gen == generation {
                    t.order = order.map(Arc::new);
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }
}

fn same_columns(a: &TableData, b: &TableData) -> bool {
    a.columns.len() == b.columns.len()
        && a.columns
            .iter()
            .zip(&b.columns)
            .all(|(x, y)| x.name == y.name && x.values.is_number() == y.values.is_number())
}
