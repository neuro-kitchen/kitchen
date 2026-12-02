//! Each column's summary: rows, missing and distinct values, and a shape (a histogram for numbers,
//! the most common values for text). The table widget (`kitchen-ui`) draws it; a CLI, a notebook
//! or a server reads the same numbers here, with no screen.

use std::collections::{HashMap, HashSet};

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
    let finite = || values.iter().flatten().copied().filter(|x| x.is_finite());
    let min = finite().reduce(f64::min)?;
    let max = finite().reduce(f64::max)?;
    let bins = bins.max(1);
    let mut counts = vec![0; bins];
    let span = if max > min { max - min } else { 1. };
    for x in finite() {
        counts[((((x - min) / span) * bins as f64) as usize).min(bins - 1)] += 1;
    }
    Some((min, max, counts))
}

impl Table {
    /// One column's summary.
    pub fn summary_of(&self, column: &str, spec: &SummarySpec) -> TableResult<ColumnSummary> {
        let rows = self.height();
        let name = column.to_string();
        if self.is_numeric(column) {
            let values = self.values(column)?;
            let present = values.iter().flatten().count();
            let unique = values.iter().flatten().map(|x| x.to_bits()).collect::<HashSet<_>>().len();
            let (min, max, counts) = histogram(&values, spec.bins).unwrap_or((0., 0., Vec::new()));
            let shape = ColumnShape::Histogram { min, max, counts };
            return Ok(ColumnSummary { name, rows, missing: rows - present, unique, shape });
        }
        let text = self.text(column)?;
        let missing = text.iter().filter(|t| t.is_none()).count();
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for t in text.iter().flatten() {
            *counts.entry(t.as_str()).or_default() += 1;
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
        Ok(ColumnSummary { name, rows, missing, unique, shape })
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
