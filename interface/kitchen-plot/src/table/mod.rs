//! A plot of a table's rows: which columns a plot of the [catalog](crate::catalog) shows
//! ([`Mapping`], chosen or defaulted by [`resolve`]) and its chart ([`chart`]), for every plot
//! kitchen-plot draws live. An app hands its columns as [`Columns`] and the rows it shows; lucem's
//! Analyze plots are this (moved from lucem, 2026-12-09).
//!
//! | File | What |
//! |---|---|
//! | [`draw`] | the chart of each kind |
//! | [`groups`] | the rows split by a text column |

pub mod draw;
pub mod groups;

pub use draw::{Drawn, chart};

use serde::{Deserialize, Serialize};

use crate::catalog::PlotKind;
use crate::catalog::input::ColumnKind;

/// A table's columns as a plot reads them: each column's name, whether it holds numbers, its
/// numbers (`num[c][row]`, `None` where empty; empty for a text column) and its text
/// (`text[c][row]`; empty for a number column).
#[derive(Clone, Copy)]
pub struct Columns<'a> {
    pub names: &'a [String],
    pub numeric: &'a [bool],
    pub num: &'a [Vec<Option<f64>>],
    pub text: &'a [Vec<String>],
}

impl Columns<'_> {
    /// Column `name`'s index.
    pub fn index(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name)
    }

    /// The number columns' names.
    pub fn numbers(&self) -> Vec<String> {
        self.names.iter().zip(self.numeric).filter(|(_, n)| **n).map(|(n, _)| n.clone()).collect()
    }

    /// The text columns' names (ids and object keys left out: no plot groups by them).
    pub fn texts(&self) -> Vec<String> {
        self.names
            .iter()
            .zip(self.numeric)
            .filter(|(n, numeric)| !**numeric && *n != "id" && *n != "object")
            .map(|(n, _)| n.clone())
            .collect()
    }

    /// Row `r`'s number in column `c` (finite only).
    pub fn number(&self, c: usize, r: usize) -> Option<f64> {
        self.num.get(c).and_then(|col| col.get(r).copied().flatten()).filter(|v| v.is_finite())
    }
}

/// The columns a plot shows, by its inputs' parameters (`x`, `y`, `z`, `group`, `columns`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Mapping {
    pub x: Option<String>,
    pub y: Option<String>,
    pub z: Option<String>,
    pub group: Option<String>,
    pub columns: Vec<String>,
}

/// At most this many columns for a plot of several (a correlogram's).
pub const MAX_COLUMNS: usize = 16;

/// `kind`'s columns: the chosen ones that fit its inputs, and for each input it needs and has
/// none, a default (a number column named `area…` first, the `class` column for groups). An
/// optional input stays empty unless chosen, but plots comparing groups (box, violin, bar) split
/// by `class` (or the first text column) by default.
pub fn resolve(kind: PlotKind, chosen: &Mapping, cols: &Columns) -> Mapping {
    let (numbers, texts) = (cols.numbers(), cols.texts());
    let fits = |name: &Option<String>, kind: ColumnKind| {
        name.clone().filter(|n| match kind {
            ColumnKind::Numeric | ColumnKind::NumericList => numbers.contains(n),
            ColumnKind::Categorical | ColumnKind::TwoLevels => texts.contains(n),
            ColumnKind::Any => cols.index(n).is_some(),
        })
    };
    let mut out = Mapping::default();
    for role in kind.inputs() {
        match role.param {
            "columns" => {
                let kept: Vec<String> = chosen.columns.iter().filter(|c| numbers.contains(c)).cloned().collect();
                out.columns = if kept.is_empty() { numbers.iter().take(MAX_COLUMNS).cloned().collect() } else { kept };
            }
            param => {
                let current = match param {
                    "x" => &chosen.x,
                    "y" => &chosen.y,
                    "z" => &chosen.z,
                    _ => &chosen.group,
                };
                let taken: Vec<&String> = [&out.x, &out.y].into_iter().flatten().collect();
                // Plots that compare groups split by one by default, though it may stay empty
                let wanted = !role.optional || (param == "group" && kind.compares_groups());
                let value = fits(current, role.kind).or_else(|| {
                    wanted.then(|| match role.kind {
                        ColumnKind::Categorical | ColumnKind::TwoLevels => texts
                            .iter()
                            .find(|n| n.eq_ignore_ascii_case("class"))
                            .or_else(|| texts.first())
                            .cloned(),
                        _ => numbers
                            .iter()
                            .find(|n| n.starts_with("area") && !taken.contains(n))
                            .or_else(|| numbers.iter().find(|n| !taken.contains(n)))
                            .or_else(|| numbers.first())
                            .cloned(),
                    })?
                });
                match param {
                    "x" => out.x = value,
                    "y" => out.y = value,
                    "z" => out.z = value,
                    _ => out.group = value,
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
