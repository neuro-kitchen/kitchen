//! Each column's summary: rows, missing and distinct values, and a shape (a histogram for numbers,
//! the most common values for text). The table widget (`kitchen-ui`) draws it; a CLI, a notebook
//! or a server reads the same numbers here, with no screen.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{Table, TableResult};

/// What a summary counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SummarySpec {
    /// Bars in a number column's histogram.
    pub bins: usize,
    /// How many of a text column's most common values are listed.
    pub top_values: usize,
    /// A text column with more distinct values shows only their count.
    pub many_unique: usize,
}

impl Default for SummarySpec {
    fn default() -> Self {
        Self { bins: 24, top_values: 3, many_unique: 30 }
    }
}

/// What a column's values look like.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnShape {
    /// Numbers: counts in equal bins from `min` to `max` (no bins: no values).
    Histogram {
        /// The smallest value.
        min: f64,
        /// The largest value.
        max: f64,
        /// Values per bin.
        counts: Vec<usize>,
    },
    /// Text with few values: the most common with their counts.
    Top {
        /// The most common values, largest count first.
        values: Vec<(String, usize)>,
        /// Rows holding any other value.
        other: usize,
        /// How many other values there are.
        others: usize,
    },
    /// Text with many values: only [`ColumnSummary::unique`] is kept.
    Distinct,
}

/// One column's summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnSummary {
    /// The column.
    pub name: String,
    /// Its rows.
    pub rows: usize,
    /// Missing values (and not-a-number or infinite numbers).
    pub missing: usize,
    /// Distinct values.
    pub unique: usize,
    /// What its values look like.
    pub shape: ColumnShape,
}

/// The minimum, the maximum and the counts in `bins` equal bins of the finite values (`None` when
/// there are none).
pub fn histogram(values: &[Option<f64>], bins: usize) -> Option<(f64, f64, Vec<usize>)> {
    describe_numbers(values.iter().copied(), bins).histogram
}

/// What [`describe_numbers`] finds in a number column.
#[derive(Debug, Clone, PartialEq)]
pub struct NumberStats {
    /// Rows.
    pub rows: usize,
    /// Missing values (and not-a-number or infinite ones).
    pub missing: usize,
    /// Distinct finite values.
    pub unique: usize,
    /// The minimum, the maximum and the counts in equal bins (`None`: no finite values).
    pub histogram: Option<(f64, f64, Vec<usize>)>,
}

/// A number column's rows, missing and distinct values, and histogram in `bins` bins. The values
/// are read once; the distinct count sorts the finite ones (faster than a set on large columns).
pub fn describe_numbers(values: impl Iterator<Item = Option<f64>>, bins: usize) -> NumberStats {
    let mut rows = 0;
    let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut finite: Vec<f64> = Vec::with_capacity(values.size_hint().0);
    for v in values {
        rows += 1;
        if let Some(x) = v.filter(|x| x.is_finite()) {
            min = min.min(x);
            max = max.max(x);
            finite.push(x);
        }
    }
    let missing = rows - finite.len();
    if finite.is_empty() {
        return NumberStats { rows, missing, unique: 0, histogram: None };
    }
    let bins = bins.max(1);
    let mut counts = vec![0; bins];
    let span = if max > min { max - min } else { 1. };
    let scale = bins as f64 / span;
    for &x in &finite {
        counts[(((x - min) * scale) as usize).min(bins - 1)] += 1;
    }
    finite.sort_unstable_by(f64::total_cmp);
    let unique = 1 + finite.windows(2).filter(|w| w[0].to_bits() != w[1].to_bits()).count();
    NumberStats { rows, missing, unique, histogram: Some((min, max, counts)) }
}

/// A text column's rows, missing and distinct values, and shape (its most common values, or only
/// their count past `spec.many_unique`).
pub fn describe_text<'a>(
    values: impl Iterator<Item = Option<&'a str>>,
    spec: &SummarySpec,
) -> (usize, usize, usize, ColumnShape) {
    let (mut rows, mut missing) = (0, 0);
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for v in values {
        rows += 1;
        match v {
            Some(t) => *counts.entry(t).or_default() += 1,
            None => missing += 1,
        }
    }
    let unique = counts.len();
    let shape = if unique > spec.many_unique {
        ColumnShape::Distinct
    } else {
        let mut all: Vec<(&str, usize)> = counts.into_iter().collect();
        all.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let k = spec.top_values.min(all.len());
        ColumnShape::Top {
            values: all[..k].iter().map(|(s, n)| (s.to_string(), *n)).collect(),
            other: all[k..].iter().map(|x| x.1).sum(),
            others: all.len() - k,
        }
    };
    (rows, missing, unique, shape)
}

/// A number column's summary ([`describe_numbers`]).
pub fn summarize_numbers(name: &str, values: impl Iterator<Item = Option<f64>>, spec: &SummarySpec) -> ColumnSummary {
    let n = describe_numbers(values, spec.bins);
    let (min, max, counts) = n.histogram.unwrap_or((0., 0., Vec::new()));
    let shape = ColumnShape::Histogram { min, max, counts };
    ColumnSummary { name: name.to_string(), rows: n.rows, missing: n.missing, unique: n.unique, shape }
}

/// A text column's summary ([`describe_text`]).
pub fn summarize_text<'a>(
    name: &str,
    values: impl Iterator<Item = Option<&'a str>>,
    spec: &SummarySpec,
) -> ColumnSummary {
    let (rows, missing, unique, shape) = describe_text(values, spec);
    ColumnSummary { name: name.to_string(), rows, missing, unique, shape }
}

impl Table {
    /// One column's summary.
    pub fn summary_of(&self, column: &str, spec: &SummarySpec) -> TableResult<ColumnSummary> {
        if self.is_numeric(column) {
            return Ok(summarize_numbers(column, self.values(column)?.into_iter(), spec));
        }
        let text = self.text(column)?;
        Ok(summarize_text(column, text.iter().map(|t| t.as_deref()), spec))
    }

    /// Every column's summary, in column order.
    pub fn summary(&self, spec: &SummarySpec) -> TableResult<Vec<ColumnSummary>> {
        self.names().iter().map(|n| self.summary_of(n, spec)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ColumnData;

    #[test]
    fn columns_are_summarised() {
        let t = Table::from_columns(vec![
            ("x", ColumnData::F64(vec![1., 2., f64::NAN, 4., 4.])),
            (
                "g",
                ColumnData::OptText(["a", "b", "a", "c"].iter().map(|s| Some(s.to_string())).chain([None]).collect()),
            ),
        ])
        .unwrap();
        let spec = SummarySpec { bins: 3, top_values: 2, many_unique: 30 };
        let s = t.summary(&spec).unwrap();
        assert_eq!((s[0].rows, s[0].missing, s[0].unique), (5, 1, 3));
        assert_eq!(s[0].shape, ColumnShape::Histogram { min: 1., max: 4., counts: vec![1, 1, 2] });
        assert_eq!((s[1].missing, s[1].unique), (1, 3));
        assert_eq!(
            s[1].shape,
            ColumnShape::Top { values: vec![("a".into(), 2), ("b".into(), 1)], other: 1, others: 1 }
        );
        let few = SummarySpec { many_unique: 2, ..spec };
        assert_eq!(t.summary_of("g", &few).unwrap().shape, ColumnShape::Distinct);
        assert!(t.summary_of("nope", &spec).is_err());
    }
}
