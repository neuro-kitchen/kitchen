//! Steps on Arrow's compute kernels: every target, no other library.

use std::sync::Arc;

use arrow::array::{Array as _, ArrayRef, BooleanArray, Float64Array};
use arrow::datatypes::DataType;

use super::{Engine, check, filled_columns, median, reduce};
use crate::{ArithOp, ColumnData, FilterCmp, SortKey, Step, Table, TableResult};

/// Arrow's compute kernels.
#[derive(Debug, Clone, Copy, Default)]
pub struct ArrowEngine;

fn column(name: &str, values: Vec<Option<f64>>) -> TableResult<Table> {
    Table::from_arrays(vec![(name, Arc::new(Float64Array::from(values)) as ArrayRef)])
}

/// `table` with number column `name`; a column replaced keeps its role, unit and label.
fn with_column(table: &Table, name: &str, values: Vec<Option<f64>>) -> TableResult<Table> {
    table.with_columns_of(&column(name, values)?)
}

/// Which rows of `column` hold a value.
fn present(table: &Table, name: &str) -> TableResult<Vec<bool>> {
    if table.is_numeric(name) {
        return Ok(table.values(name)?.iter().map(Option::is_some).collect());
    }
    let a = table.column(name)?;
    Ok((0..a.len()).map(|r| a.is_valid(r)).collect())
}

fn compares<T: PartialOrd + ?Sized>(cmp: FilterCmp, a: &T, b: &T) -> bool {
    match cmp {
        FilterCmp::Eq => a == b,
        FilterCmp::Ne => a != b,
        FilterCmp::Gt => a > b,
        FilterCmp::Ge => a >= b,
        FilterCmp::Lt => a < b,
        FilterCmp::Le => a <= b,
    }
}

/// The rows a filter or a drop of missing values keeps.
pub(crate) fn kept(t: &Table, step: &Step) -> TableResult<BooleanArray> {
    let keep: Vec<bool> = match step {
        Step::DropNulls { column } => {
            let columns = column.clone().map_or_else(|| t.names(), |c| vec![c]);
            let mut keep = vec![true; t.height()];
            for c in columns {
                for (k, p) in keep.iter_mut().zip(present(t, &c)?) {
                    *k &= p;
                }
            }
            keep
        }
        Step::Filter { column, cmp, value } => {
            let value = value.trim();
            if t.is_numeric(column) {
                let rhs = value.parse::<f64>().ok();
                t.values(column)?.into_iter().map(|v| v.zip(rhs).is_some_and(|(a, b)| compares(*cmp, &a, &b))).collect()
            } else {
                t.text(column)?.iter().map(|v| v.as_deref().is_some_and(|a| compares(*cmp, a, value))).collect()
            }
        }
        _ => vec![true; t.height()],
    };
    Ok(BooleanArray::from(keep))
}

/// The rows in the order of `column`. A number that is not finite is missing: it sorts last with the nulls.
pub(crate) fn sorted(t: &Table, column: &str, descending: bool) -> TableResult<Vec<usize>> {
    let key = if t.is_numeric(column) {
        self::column(column, t.values(column)?)?
    } else {
        t.select(&[column])?.cast(column, &DataType::LargeUtf8)?
    };
    key.sorted_rows(&[SortKey { column: column.to_string(), descending }])
}

impl Engine for ArrowEngine {
    fn name(&self) -> &'static str {
        "arrow"
    }

    fn apply(&self, t: &Table, step: &Step) -> TableResult<Table> {
        check(t, step)?;
        match step {
            Step::Sql { query } => crate::sql::run(t, query),
            Step::DropNulls { .. } | Step::Filter { .. } => t.filter(&kept(t, step)?),
            Step::FillNullMedian { column } => {
                let mut out = t.clone();
                for c in filled_columns(t, column) {
                    let values = t.values(&c)?;
                    if let Some(m) = median(values.iter().flatten().copied().collect()) {
                        out = with_column(&out, &c, values.into_iter().map(|v| v.or(Some(m))).collect())?;
                    }
                }
                Ok(out)
            }
            Step::Sort { column, descending } => t.take(&sorted(t, column, *descending)?),
            Step::Mutate { left, arith, right, .. } => {
                let values = t.values(left)?.into_iter().zip(t.values(right)?).map(|(a, b)| {
                    let (a, b) = a.zip(b)?;
                    let x = match arith {
                        ArithOp::Add => a + b,
                        ArithOp::Sub => a - b,
                        ArithOp::Mul => a * b,
                        ArithOp::Div => a / b,
                    };
                    x.is_finite().then_some(x)
                });
                with_column(t, &step.derived().unwrap_or_default(), values.collect())
            }
            Step::ZScore { column, .. } => {
                let values = t.values(column)?;
                let v: Vec<f64> = values.iter().flatten().copied().collect();
                let n = v.len().max(1) as f64;
                let mean = v.iter().sum::<f64>() / n;
                let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n).sqrt();
                // Equal values are all at their mean
                let z = |x: f64| if sd > 0.0 { (x - mean) / sd } else { 0.0 };
                with_column(t, &step.derived().unwrap_or_default(), values.into_iter().map(|x| x.map(z)).collect())
            }
            Step::GroupBy { keys, aggregates } => {
                let by: Vec<&str> = keys.iter().map(String::as_str).collect();
                let text: Vec<Vec<Option<String>>> = by.iter().map(|k| t.text(k)).collect::<TableResult<_>>()?;
                let mut index: std::collections::HashMap<Vec<Option<&str>>, usize> = Default::default();
                let mut groups: Vec<Vec<usize>> = Vec::new();
                for row in 0..t.height() {
                    let key = text.iter().map(|c| c[row].as_deref()).collect();
                    let at = *index.entry(key).or_insert_with(|| {
                        groups.push(Vec::new());
                        groups.len() - 1
                    });
                    groups[at].push(row);
                }
                let first: Vec<usize> = groups.iter().map(|g| g[0]).collect();
                let mut out = t.select(&by)?.take(&first)?;
                for a in aggregates {
                    let values = t.values(&a.column)?;
                    let made = groups.iter().map(|g| {
                        let v: Vec<f64> = g.iter().filter_map(|&r| values[r]).collect();
                        reduce(&v, a.reduce)
                    });
                    let made = ColumnData::OptF64(made.collect());
                    out = out.with_columns_of(&Table::from_columns(vec![(a.output().as_str(), made)])?)?;
                }
                Ok(out)
            }
        }
    }
}
