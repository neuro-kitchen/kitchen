//! Who runs a [`Step`]: an [`Engine`] takes an Arrow table and gives one back, so an app never sees
//! an engine's own types.
//!
//! | Engine | Where |
//! |---|---|
//! | [`ArrowEngine`] | every target, the browser too |
//! | `PolarsEngine` | native, feature `polars` |
//!
//! Every engine gives the same rows and values for the same step; `engines_agree` holds them to
//! it, and a new engine joins that test.

pub(crate) mod arrow;
#[cfg(all(feature = "polars", not(target_arch = "wasm32")))]
mod polars;

pub use self::arrow::ArrowEngine;
#[cfg(all(feature = "polars", not(target_arch = "wasm32")))]
pub use self::polars::PolarsEngine;

use crate::{ColumnSummary, Reduce, Step, SummarySpec, Table, TableError, TableResult};

/// Runs steps on tables.
pub trait Engine: Send + Sync {
    /// Its name (`arrow`, `polars`).
    fn name(&self) -> &'static str;

    /// `table` after `step`; columns it keeps keep their role, unit and label.
    fn apply(&self, table: &Table, step: &Step) -> TableResult<Table>;

    /// Every column's summary (describe). The default reads each Arrow column once, on every
    /// target; an engine overrides it only when measured faster.
    fn describe(&self, table: &Table, spec: &SummarySpec) -> TableResult<Vec<ColumnSummary>> {
        table.summary(spec)
    }
}

/// The engines this build has, the preferred one first.
pub fn engines() -> Vec<&'static dyn Engine> {
    vec![
        #[cfg(all(feature = "polars", not(target_arch = "wasm32")))]
        &PolarsEngine,
        &ArrowEngine,
    ]
}

/// The engine of this build: Polars when it has it, else Arrow.
pub fn default_engine() -> &'static dyn Engine {
    engines()[0]
}

impl Table {
    /// The table after `step`, by this build's engine; a table larger than memory (opened by
    /// `kitchen_table::mapped`) in batches, the outcome in column files.
    pub fn apply(&self, step: &Step) -> TableResult<Table> {
        #[cfg(all(feature = "mapped", not(target_arch = "wasm32")))]
        if let Some(store) = &self.store {
            check(self, step)?;
            return crate::mapped::apply(self, store, step);
        }
        default_engine().apply(self, step)
    }
}

/// What every engine refuses, in the same words: a column that is not there, text where a number
/// is needed.
fn check(table: &Table, step: &Step) -> TableResult<()> {
    let there = |c: &str| table.data_type(c).map(|_| ());
    let number = |c: &str| {
        let ty = table.data_type(c)?;
        if table.is_numeric(c) {
            Ok(())
        } else {
            Err(TableError::NotNumeric { column: c.to_string(), ty: ty.to_string() })
        }
    };
    match step {
        Step::DropNulls { column } => column.as_deref().map_or(Ok(()), there),
        Step::FillNullMedian { column } => column.as_deref().map_or(Ok(()), number),
        Step::Filter { column, .. } | Step::Sort { column, .. } => there(column),
        Step::Mutate { left, right, .. } => number(left).and_then(|()| number(right)),
        Step::ZScore { column, .. } => number(column),
        Step::GroupBy { keys, aggregates } => {
            keys.iter().try_for_each(|k| there(k))?;
            aggregates.iter().try_for_each(|a| number(&a.column))
        }
        Step::Sql { .. } => Ok(()),
    }
}

/// The number columns a median fill works on.
pub(crate) fn filled_columns(table: &Table, column: &Option<String>) -> Vec<String> {
    match column {
        Some(c) => vec![c.clone()],
        None => table.names().into_iter().filter(|n| table.is_numeric(n)).collect(),
    }
}

/// The median (the mean of the two middle values of an even count).
pub(crate) fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    match n {
        0 => None,
        _ if n % 2 == 1 => Some(values[n / 2]),
        _ => Some((values[n / 2 - 1] + values[n / 2]) / 2.0),
    }
}

/// `values` reduced.
fn reduce(values: &[f64], how: Reduce) -> Option<f64> {
    let some = |x: f64| (!values.is_empty()).then_some(x);
    match how {
        Reduce::Mean => some(values.iter().sum::<f64>() / values.len().max(1) as f64),
        Reduce::Median => median(values.to_vec()),
        Reduce::Sum => Some(values.iter().sum()),
        Reduce::Min => values.iter().copied().reduce(f64::min),
        Reduce::Max => values.iter().copied().reduce(f64::max),
        Reduce::Count => Some(values.len() as f64),
    }
}

#[cfg(test)]
pub(crate) mod tests;
