//! Table steps as data: what a person does to a table before it is analysed (keep rows, sort, fill
//! gaps, make a column, group). A step is saved in a session or a pipeline and run by any
//! [`Engine`](crate::engine::Engine).

use serde::{Deserialize, Serialize};

/// How a filter compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum FilterCmp {
    /// Equal.
    Eq,
    /// Different.
    Ne,
    /// Greater.
    Gt,
    /// Greater or equal.
    Ge,
    /// Less.
    Lt,
    /// Less or equal.
    Le,
}

impl FilterCmp {
    /// Every comparison, in menu order.
    pub const ALL: [Self; 6] = [Self::Ne, Self::Eq, Self::Gt, Self::Ge, Self::Lt, Self::Le];

    /// As written in code.
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Gt => ">",
            Self::Ge => ">=",
            Self::Lt => "<",
            Self::Le => "<=",
        }
    }
}

/// Arithmetic between two columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub enum ArithOp {
    /// Sum.
    Add,
    /// Difference.
    Sub,
    /// Product.
    Mul,
    /// Ratio (missing where the divisor is zero).
    Div,
}

impl ArithOp {
    /// Every operation, in menu order.
    pub const ALL: [Self; 4] = [Self::Div, Self::Mul, Self::Add, Self::Sub];

    /// As written in code.
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Sub => "-",
            Self::Mul => "*",
            Self::Div => "/",
        }
    }
}

/// What a group is reduced to, over its finite values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Reduce {
    /// Their mean.
    Mean,
    /// Their median.
    Median,
    /// Their sum (0 for none).
    Sum,
    /// The smallest.
    Min,
    /// The largest.
    Max,
    /// How many there are.
    Count,
}

impl Reduce {
    /// Its name, the suffix of the column it makes (`rate_mean`).
    pub fn name(self) -> &'static str {
        match self {
            Self::Mean => "mean",
            Self::Median => "median",
            Self::Sum => "sum",
            Self::Min => "min",
            Self::Max => "max",
            Self::Count => "count",
        }
    }
}

/// One aggregate of a [`Step::GroupBy`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Aggregate {
    /// The number column reduced.
    pub column: String,
    /// How.
    pub reduce: Reduce,
}

impl Aggregate {
    /// The column it makes (`rate_mean`).
    pub fn output(&self) -> String {
        format!("{}_{}", self.column, self.reduce.name())
    }
}

/// One step on a table. Missing is a null or a number that is not finite.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Step {
    /// Drops rows with a missing value in `column` (none: in any column).
    DropNulls {
        /// The column checked.
        column: Option<String>,
    },
    /// Fills a number column's missing values with its median (none: every number column).
    FillNullMedian {
        /// The column filled.
        column: Option<String>,
    },
    /// Keeps the rows whose `column` compares with `value`; a missing value never does.
    Filter {
        /// The column.
        column: String,
        /// The comparison.
        cmp: FilterCmp,
        /// The value, as typed: a number for a number column, else text.
        value: String,
    },
    /// Sorts by `column`; missing values go last, ties keep their order.
    Sort {
        /// The column.
        column: String,
        /// Largest first.
        descending: bool,
    },
    /// Makes column `name` from two number columns.
    Mutate {
        /// The new column (empty: `derived`).
        name: String,
        /// The left column.
        left: String,
        /// What is done.
        arith: ArithOp,
        /// The right column.
        right: String,
    },
    /// Makes column `alias`: `column` less its mean, over its standard deviation (n).
    ZScore {
        /// The column.
        column: String,
        /// The new column (empty: `<column>_z`).
        alias: String,
    },
    /// One row per distinct `keys`, in the order each first appears, with the aggregates.
    GroupBy {
        /// The grouping columns.
        keys: Vec<String>,
        /// The aggregates (none: only the keys).
        aggregates: Vec<Aggregate>,
    },
    /// A SQL query over the table, named `t` (`SELECT class, count(*) FROM t GROUP BY class`),
    /// by DataFusion (feature `sql`; without it the step is refused).
    Sql {
        /// The query.
        query: String,
    },
}

impl Step {
    /// The column it makes, if it makes one.
    pub fn derived(&self) -> Option<String> {
        match self {
            Self::Mutate { name, .. } => {
                Some(if name.trim().is_empty() { "derived".into() } else { name.trim().into() })
            }
            Self::ZScore { column, alias } => {
                Some(if alias.trim().is_empty() { format!("{column}_z") } else { alias.trim().into() })
            }
            _ => None,
        }
    }
}
