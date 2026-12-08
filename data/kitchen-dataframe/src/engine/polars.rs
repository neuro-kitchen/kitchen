//! Steps as lazy Polars queries (native): many threads, large tables.

use polars::prelude::{DataType, Expr, NULL, SortMultipleOptions, col, lit, when};

use super::{Engine, check, filled_columns};
use crate::{ArithOp, FilterCmp, Reduce, Step, Table, TableResult};

/// Polars.
#[derive(Debug, Clone, Copy, Default)]
pub struct PolarsEngine;

/// A number column, what is not finite as null.
fn number(name: &str) -> Expr {
    let x = col(name).cast(DataType::Float64);
    finite(x)
}

fn finite(x: Expr) -> Expr {
    when(x.clone().is_finite()).then(x).otherwise(lit(NULL))
}

fn compares(cmp: FilterCmp, a: Expr, b: Expr) -> Expr {
    match cmp {
        FilterCmp::Eq => a.eq(b),
        FilterCmp::Ne => a.neq(b),
        FilterCmp::Gt => a.gt(b),
        FilterCmp::Ge => a.gt_eq(b),
        FilterCmp::Lt => a.lt(b),
        FilterCmp::Le => a.lt_eq(b),
    }
}

impl Engine for PolarsEngine {
    fn name(&self) -> &'static str {
        "polars"
    }

    fn apply(&self, t: &Table, step: &Step) -> TableResult<Table> {
        check(t, step)?;
        // A column read as a value: numbers as finite numbers, the rest as they are
        let value_of = |c: &str| if t.is_numeric(c) { number(c) } else { col(c) };
        match step {
            Step::Sql { query } => crate::sql::run(t, query),
            Step::DropNulls { column } => {
                let columns = column.clone().map_or_else(|| t.names(), |c| vec![c]);
                let keep = columns.iter().map(|c| value_of(c).is_not_null()).reduce(Expr::and);
                match keep {
                    Some(keep) => t.query(|q| q.filter(keep)),
                    None => Ok(t.clone()),
                }
            }
            Step::FillNullMedian { column } => {
                let mut fills = Vec::new();
                for c in filled_columns(t, column) {
                    // A column with no values stays as it is
                    if t.values(&c)?.iter().any(Option::is_some) {
                        fills.push(number(&c).fill_null(number(&c).median()).alias(c.as_str()));
                    }
                }
                t.query(|q| q.with_columns(fills))
            }
            Step::Filter { column, cmp, value } => {
                let value = value.trim();
                let keep = if t.is_numeric(column) {
                    match value.parse::<f64>() {
                        Ok(rhs) => compares(*cmp, number(column), lit(rhs)),
                        Err(_) => lit(false),
                    }
                } else {
                    compares(*cmp, col(column.as_str()).cast(DataType::String), lit(value.to_string()))
                };
                t.query(|q| q.filter(keep))
            }
            Step::Sort { column, descending } => {
                let options = SortMultipleOptions::default()
                    .with_order_descending(*descending)
                    .with_nulls_last(true)
                    .with_maintain_order(true);
                let key =
                    if t.is_numeric(column) { number(column) } else { col(column.as_str()).cast(DataType::String) };
                t.query(|q| q.sort_by_exprs([key], options))
            }
            Step::Mutate { left, arith, right, .. } => {
                let (a, b) = (number(left), number(right));
                let x = match arith {
                    ArithOp::Add => a + b,
                    ArithOp::Sub => a - b,
                    ArithOp::Mul => a * b,
                    ArithOp::Div => a / b,
                };
                let name = step.derived().unwrap_or_default();
                t.query(|q| q.with_columns([finite(x).alias(name.as_str())]))
            }
            Step::ZScore { column, .. } => {
                let x = number(column);
                let (mean, sd) = (x.clone().mean(), x.clone().std(0));
                let z = when(x.clone().is_null())
                    .then(lit(NULL))
                    .when(sd.clone().gt(lit(0.0)))
                    .then((x - mean) / sd)
                    .otherwise(lit(0.0));
                let name = step.derived().unwrap_or_default();
                t.query(|q| q.with_columns([z.alias(name.as_str())]))
            }
            Step::GroupBy { keys, aggregates } => {
                let made: Vec<Expr> = aggregates
                    .iter()
                    .map(|a| {
                        let x = number(&a.column);
                        let x = match a.reduce {
                            Reduce::Mean => x.mean(),
                            Reduce::Median => x.median(),
                            Reduce::Sum => x.sum(),
                            Reduce::Min => x.min(),
                            Reduce::Max => x.max(),
                            Reduce::Count => x.count(),
                        };
                        x.cast(DataType::Float64).alias(a.output().as_str())
                    })
                    .collect();
                let keys: Vec<Expr> = keys.iter().map(|k| col(k.as_str())).collect();
                t.query(|q| q.group_by_stable(keys).agg(made))
            }
        }
    }
}
