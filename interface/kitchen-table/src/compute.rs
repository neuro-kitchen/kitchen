//! Off-UI-thread table computations: summaries (reusing [`kitchen_dataframe::histogram`]),
//! sorting, filtering, selection clicks, and bar geometry.

use std::collections::{BTreeSet, HashMap, HashSet};

use gpui_kit::SharedString;

use crate::data::{BarRange, Column, TableData, Values};
use crate::options::{Selection, TableSpec};

/// What a column's summary draws.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// Numbers: counts in equal bins from `min` to `max` (empty: no values).
    #[allow(missing_docs)]
    Histogram { min: f64, max: f64, counts: Vec<usize> },
    /// Text with few values: the most common with their counts; `other` rows hold `others` more.
    #[allow(missing_docs)]
    Top { values: Vec<(SharedString, usize)>, other: usize, others: usize },
    /// Text with many values: only their count is shown (the summary's `unique`).
    Distinct,
}

/// A column's summary.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnSummary {
    /// Rows in the column.
    pub rows: usize,
    /// Missing values (and non-finite numbers).
    pub missing: usize,
    /// Distinct values.
    pub unique: usize,
    /// What it draws.
    pub shape: Shape,
}

/// Where a table's summaries are computed: on the CPU here by default ([`CpuSummarizer`]), or
/// by a backend the app plugs in ([`TableView::with_summarizer`](crate::TableView::with_summarizer)).
pub trait Summarizer: Send + Sync {
    /// The minimum, the maximum and the counts in `bins` equal bins of a number column's finite
    /// values (`None` when it has none).
    fn histogram(&self, values: &[Option<f64>], bins: usize) -> Option<(f64, f64, Vec<usize>)> {
        cpu_histogram(values, bins)
    }

    /// Every column's summary.
    fn summarize(&self, data: &TableData, spec: &TableSpec) -> Vec<ColumnSummary> {
        data.columns.iter().map(|c| summarize_column(self, &c.values, spec)).collect()
    }
}

/// Summaries on the CPU, in this thread.
#[derive(Debug, Clone, Copy, Default)]
pub struct CpuSummarizer;

impl Summarizer for CpuSummarizer {}

/// Every column's summary on the CPU (blocking: run it off the UI thread for a large table).
pub fn summarize(data: &TableData, spec: &TableSpec) -> Vec<ColumnSummary> {
    CpuSummarizer.summarize(data, spec)
}

/// The CPU histogram [`Summarizer::histogram`] defaults to (delegates to [`kitchen_dataframe::histogram`]).
pub fn cpu_histogram(values: &[Option<f64>], bins: usize) -> Option<(f64, f64, Vec<usize>)> {
    kitchen_dataframe::histogram(values, bins)
}

/// A column's summary, its histogram from `by`.
pub fn summarize_column<S: Summarizer + ?Sized>(by: &S, values: &Values, spec: &TableSpec) -> ColumnSummary {
    let rows = values.len();
    match values {
        Values::Number(v) => {
            let present = v.iter().flatten().filter(|x| x.is_finite()).count();
            let unique =
                v.iter().flatten().filter(|x| x.is_finite()).map(|x| x.to_bits()).collect::<HashSet<_>>().len();
            let (min, max, counts) = by.histogram(v, spec.bins).unwrap_or((0., 0., Vec::new()));
            ColumnSummary { rows, missing: rows - present, unique, shape: Shape::Histogram { min, max, counts } }
        }
        Values::Text(v) => {
            let mut counts: HashMap<&str, usize> = HashMap::new();
            let mut missing = 0;
            for x in v {
                match x {
                    Some(s) => *counts.entry(s.as_ref()).or_default() += 1,
                    None => missing += 1,
                }
            }
            let unique = counts.len();
            let shape = if unique > spec.many_unique {
                Shape::Distinct
            } else {
                let mut all: Vec<(&str, usize)> = counts.into_iter().collect();
                all.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
                let k = spec.top_values.min(all.len());
                let other = all[k..].iter().map(|x| x.1).sum();
                let others = all.len() - k;
                Shape::Top {
                    values: all[..k].iter().map(|(s, n)| (SharedString::from(s.to_string()), *n)).collect(),
                    other,
                    others,
                }
            };
            ColumnSummary { rows, missing, unique, shape }
        }
    }
}

/// The rows in order of column `col` (missing values last, ties in table order).
pub fn sort_order(data: &TableData, col: usize, ascending: bool) -> Vec<usize> {
    let n = data.rows();
    let mut order: Vec<usize> = (0..n).collect();
    let Some(c) = data.columns.get(col) else { return order };
    let flip = |o: std::cmp::Ordering| if ascending { o } else { o.reverse() };
    match &c.values {
        Values::Number(v) => order.sort_by(|&a, &b| match (v.get(a).copied().flatten(), v.get(b).copied().flatten()) {
            (Some(x), Some(y)) => flip(x.total_cmp(&y)),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }),
        Values::Text(v) => order.sort_by(|&a, &b| match (v.get(a).cloned().flatten(), v.get(b).cloned().flatten()) {
            (Some(x), Some(y)) => flip(x.cmp(&y)),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        }),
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
        Some(Values::Text(t)) => t.iter().flatten().cloned().collect::<BTreeSet<SharedString>>().into_iter().collect(),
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
