//! One table for the neuro-kitchen apps (lucem, garnish, dsp-kitchen), on Arrow arrays, on
//! native targets and in the browser (`wasm32-unknown-unknown`).
//!
//! - [`Table`]: Arrow arrays (a [`RecordBatch`](arrow::array::RecordBatch)) and each column's
//!   [`ColumnMeta`]: its [`Role`] (a measurement, a grouping, an identifier), unit and label for
//!   axes and legends. Operations and figures read it through plain vectors:
//!   [`Table::values`], [`Table::labels`], [`Table::groups`].
//! - [`TableView`]: the table as a screen reads it: each cell's text and number, the filters
//!   people type (`> 10`, `10..50`, `= Tumor`, plain text), search, sort; CSV out and in.
//! - [`Table::summary`]: each column's missing and distinct values, and its histogram or most common
//!   values ([`ColumnSummary`]), as the table widget draws it.
//! - [`Step`]: what is done to a table, as data (filter, sort, fill, derive, group), run by any
//!   [`Engine`] ([`Table::apply`]).
//! - [`order()`]: the row order a view asks for (sorted by a column, optionally only the rows with
//!   one value of a text column), as indices.
//! - [`parquet`]: Parquet in and out; a column's role, unit and label travel in the file.
//!
//! # Two engines, one API
//!
//! - **Arrow compute kernels** (always; the engine in a browser): sort, filter, take, casts,
//!   summaries ([`Table::sort`], [`Table::filter`], [`Table::take`], [`Table::cast`],
//!   [`Table::stats`]), and everything above.
//! - **Polars** (feature `polars`, native only, off by default): lazy queries, group-by, joins
//!   (`Table::query`, `Table::group_by`, `Table::join`), converted between Arrow and Polars
//!   at the edge through the Arrow C Data Interface: numbers cross without a copy, text as views
//!   over the same bytes (`to_polars`, `from_polars`). Polars does not build for wasm32, so the
//!   feature does nothing there; a build without it is smaller and faster to compile (the
//!   browser, a CLI, the sorters).
//!
//! The arrow crate is re-exported (`kitchen_dataframe::arrow`), and Polars with the feature
//! (`kitchen_dataframe::polars`), so an app builds one of each.
//!
//! # Example
//!
//! ```
//! use kitchen_dataframe::{ColumnData, ColumnMeta, Compression, Only, Role, Table, TableView};
//!
//! let units = Table::from_columns(vec![
//!     ("unit", ColumnData::U32(vec![0, 1, 2])),
//!     ("label", ColumnData::Text(vec!["good".into(), "mua".into(), "good".into()])),
//!     ("rate", ColumnData::F64(vec![4.0, 9.5, 1.25])),
//! ])?
//! .with_meta("rate", ColumnMeta::role(Role::Measure).unit("Hz"))?;
//!
//! let good = Only { column: "label", value: "good" };
//! assert_eq!(kitchen_dataframe::order(&units, "unit", "rate", true, Some(good))?, [0, 2]);
//! let view = TableView::of(&units);
//! assert_eq!(view.order(&[(2, "> 2".into())], "", None), [0, 1]);
//! let bytes = units.to_parquet(Compression::default())?;
//! assert_eq!(Table::from_parquet(bytes)?.axis_label("rate"), "rate (Hz)");
//! # Ok::<(), kitchen_dataframe::TableError>(())
//! ```

#![warn(missing_docs)]

#[cfg(all(feature = "polars", not(target_arch = "wasm32")))]
pub use ::polars;
pub use arrow;

pub mod columns;
pub mod engine;
pub mod ipc;
#[cfg(all(feature = "mapped", not(target_arch = "wasm32")))]
pub mod mapped;
mod order;
pub mod parquet;
#[cfg(all(feature = "polars", not(target_arch = "wasm32")))]
mod polars_engine;
mod sql;
mod step;
pub use sql::query as sql_query;
mod summary;
mod table;
mod view;

pub use self::parquet::Compression;
pub use engine::{ArrowEngine, Engine, default_engine, engines};
pub use order::{Only, distinct_text, order, rows_in_order, sort_by_numbers, sort_by_text};
#[cfg(all(feature = "polars", not(target_arch = "wasm32")))]
pub use polars_engine::{from_polars, series_from_arrow, series_to_arrow, to_polars};
pub use step::{Aggregate, ArithOp, FilterCmp, Reduce, Step};
pub use summary::{
    ColumnShape, ColumnSummary, NumberStats, SummarySpec, describe_numbers, describe_text, histogram,
    summarize_numbers, summarize_text,
};
pub use table::{ColumnData, ColumnMeta, Group, META_LABEL, META_ROLE, META_UNIT, Role, SortKey, Stats, Table};
pub use view::{TableView, cell, parse_csv, parse_filters, short_num, split_csv};

/// What can go wrong with a table.
#[derive(Debug, thiserror::Error)]
pub enum TableError {
    /// No column of that name.
    #[error("no column {column:?} (the table has {have})")]
    NoColumn {
        /// The column asked for.
        column: String,
        /// The columns there are.
        have: String,
    },
    /// Columns of different lengths, or tables of different heights.
    #[error("{0}")]
    Length(String),
    /// A number was asked of a column that does not hold numbers.
    #[error("column {column:?} is not numeric ({ty})")]
    NotNumeric {
        /// The column.
        column: String,
        /// Its type.
        ty: String,
    },
    /// A value needed is missing.
    #[error("column {column:?} has no value at row {row}")]
    Missing {
        /// The column.
        column: String,
        /// The row.
        row: usize,
    },
    /// CSV that cannot be read.
    #[error("CSV: {0}")]
    Csv(String),
    /// Arrow refused the operation (a wrong type, a cast it cannot do).
    #[error("arrow: {0}")]
    Arrow(#[from] arrow::error::ArrowError),
    /// Parquet that cannot be read or written.
    #[error("parquet: {0}")]
    Parquet(#[from] ::parquet::errors::ParquetError),
    /// A file that could not be created or opened.
    #[error("{0}: {1}")]
    Io(String, std::io::Error),
    /// The work was asked to stop.
    #[error("cancelled")]
    Cancelled,
    /// Polars refused the operation.
    #[error("polars: {0}")]
    Polars(String),
    /// A SQL Step was refused (not understood, or no SQL in this build).
    #[error("sql: {0}")]
    Sql(String),
}

/// Result of a table operation.
pub type TableResult<T> = Result<T, TableError>;
