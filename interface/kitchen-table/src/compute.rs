//! Off-UI-thread table computations. Summaries, sorts and a column's distinct values are
//! kitchen-dataframe's (one copy for every table); here: the threads they run on, selection
//! clicks and bar geometry.

use std::collections::BTreeSet;

use gpui_kit::SharedString;

pub use kitchen_dataframe::{ColumnShape, ColumnSummary};

use crate::data::{BarRange, Column, TableData, Values};
use crate::options::{Selection, TableSpec};

/// Where a table's summaries are computed: on the CPU here by default ([`CpuSummarizer`]), or
/// by a backend the app plugs in ([`TableView::with_summarizer`](crate::TableView::with_summarizer)).
pub trait Summarizer: Send + Sync {
    /// Every column's summary (the columns split over the threads there are).
    fn summarize(&self, data: &TableData, spec: &TableSpec) -> Vec<ColumnSummary> {
        kitchen_threads::map(&data.columns, |c| summarize_column(c, spec))
    }
}

/// Summaries on the CPU.
#[derive(Debug, Clone, Copy, Default)]
pub struct CpuSummarizer;

impl Summarizer for CpuSummarizer {}

/// Every column's summary on the CPU (blocking: run it off the UI thread for a large table).
pub fn summarize(data: &TableData, spec: &TableSpec) -> Vec<ColumnSummary> {
    CpuSummarizer.summarize(data, spec)
}

/// A column's summary (kitchen-dataframe's, each value read once).
pub fn summarize_column(c: &Column, spec: &TableSpec) -> ColumnSummary {
    let df = TableData::summary_spec(spec);
    match &c.values {
        Values::Number(v) => kitchen_dataframe::summarize_numbers(&c.name, v.iter().copied(), &df),
        Values::Text(v) => kitchen_dataframe::summarize_text(&c.name, v.iter().map(|t| t.as_deref()), &df),
    }
}

/// The rows in order of column `col` (missing values last, ties in table order).
pub fn sort_order(data: &TableData, col: usize, ascending: bool) -> Vec<usize> {
    let mut order: Vec<usize> = (0..data.rows()).collect();
    match data.columns.get(col).map(|c| &c.values) {
        Some(Values::Number(v)) => {
            kitchen_dataframe::sort_by_numbers(&mut order, |r| v.get(r).copied().flatten(), !ascending)
        }
        Some(Values::Text(v)) => {
            kitchen_dataframe::sort_by_text(&mut order, |r| v.get(r).and_then(|t| t.as_deref()), !ascending)
        }
        None => {}
    }
    order
}

/// The rows a view shows, in order: sorted by `sort` (`(column, ascending)`, as [`sort_order`]),
/// keeping only those whose text column `only.0` reads `only.1` (the toolbar's filter).
pub fn view_order(data: &TableData, sort: Option<(usize, bool)>, only: Option<(usize, &str)>) -> Option<Vec<usize>> {
    if sort.is_none() && only.is_none() {
        return None;
    }
    let mut rows = match sort {
        Some((c, up)) => sort_order(data, c, up),
        None => (0..data.rows()).collect(),
    };
    if let Some((c, value)) = only {
        match data.columns.get(c).map(|c| &c.values) {
            Some(Values::Text(t)) => rows.retain(|&r| t.get(r).and_then(|x| x.as_ref()).is_some_and(|x| x == value)),
            _ => rows.clear(),
        }
    }
    Some(rows)
}

/// The distinct values of text column `col`, sorted (the toolbar's menu).
pub fn distinct_text(data: &TableData, col: usize) -> Vec<SharedString> {
    match data.columns.get(col).map(|c| &c.values) {
        Some(Values::Text(t)) => kitchen_dataframe::distinct_text(t.iter().map(|x| x.as_deref()))
            .into_iter()
            .map(SharedString::from)
            .collect(),
        _ => Vec::new(),
    }
}

/// The rows selected after a click on the row shown at `pos` of `order` (`shift`: range from
/// `anchor`; `toggle`: ctrl or cmd, add or remove the row).
pub fn click_selection(
    selected: &BTreeSet<usize>,
    anchor: Option<usize>,
    order: &[usize],
    pos: usize,
    mode: Selection,
    shift: bool,
    toggle: bool,
) -> (BTreeSet<usize>, Option<usize>) {
    let Some(&row) = order.get(pos) else { return (selected.clone(), anchor) };
    match mode {
        Selection::None => (selected.clone(), anchor),
        Selection::Single => {
            if toggle && selected.contains(&row) {
                (BTreeSet::new(), None)
            } else {
                (BTreeSet::from([row]), Some(row))
            }
        }
        Selection::Multiple => {
            if shift && let Some(from) = anchor.and_then(|a| order.iter().position(|&r| r == a)) {
                let (lo, hi) = if from <= pos { (from, pos) } else { (pos, from) };
                let mut out = if toggle { selected.clone() } else { BTreeSet::new() };
                out.extend(order[lo..=hi].iter().copied());
                (out, anchor)
            } else if toggle {
                let mut out = selected.clone();
                if !out.remove(&row) {
                    out.insert(row);
                }
                (out, Some(row))
            } else {
                (BTreeSet::from([row]), Some(row))
            }
        }
    }
}

/// The range a bar column spans (`None`: no finite values).
pub(crate) fn bar_range(c: &Column) -> Option<(f64, f64)> {
    match (c.bar?, &c.values) {
        (BarRange::Fixed(lo, hi), Values::Number(_)) => Some((lo, hi)),
        (BarRange::Auto, Values::Number(v)) => {
            let finite = v.iter().flatten().copied().filter(|x| x.is_finite());
            let (lo, hi) = finite.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)));
            (lo <= hi).then(|| (lo.min(0.), hi.max(0.)))
        }
        _ => None,
    }
}

/// How much of a bar over `range` `x` fills.
pub(crate) fn bar_fraction(x: f64, (lo, hi): (f64, f64)) -> f32 {
    if hi > lo { ((x - lo) / (hi - lo)).clamp(0., 1.) as f32 } else { 1. }
}

/// Share of `n` in `of`, as the summary writes it.
pub(crate) fn share(n: usize, of: usize) -> String {
    if of == 0 {
        return "0%".into();
    }
    let p = n as f64 / of as f64 * 100.;
    if n > 0 && p < 1. { "<1%".into() } else { format!("{p:.0}%") }
}
