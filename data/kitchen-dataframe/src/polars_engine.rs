//! The Polars engine (feature `polars`, native only): lazy queries, group-by and joins, with the
//! table converted between Arrow and Polars at the edge.
//!
//! Polars keeps its own Arrow (`polars-arrow`), not arrow-rs, so the two meet through the
//! [Arrow C Data Interface](https://arrow.apache.org/docs/format/CDataInterface.html): both
//! crates export and import the same `#[repr(C)]` structs, so an array crosses as one struct
//! moved from one crate's type to the other's, its buffers shared, released by whoever drops it
//! last. What crosses costs:
//!
//! - numbers, booleans, dates, nulls: nothing but the per-array structs (zero-copy both ways);
//! - text, arrow-rs → Polars: Polars holds text as views (`Utf8View`); `Utf8` becomes views over
//!   the same bytes (one 16-byte view per row is built; the bytes are not copied);
//! - text, Polars → arrow-rs: `Utf8View` as it is (zero-copy); kitchen-table reads views like
//!   any text;
//! - a Polars column in many chunks is made one first (a copy, only when it has many).

use std::sync::Arc;

use arrow::array::{ArrayRef, RecordBatch, make_array};
use arrow::datatypes::{Field, Schema};
use arrow::ffi::{FFI_ArrowArray, FFI_ArrowSchema, from_ffi, to_ffi};
use polars::prelude::{
    Column, CompatLevel, DataFrame, Expr, IntoLazy as _, JoinArgs, JoinType, LazyFrame, PlSmallStr, Series, col,
};
use polars_arrow::ffi as pl;

use crate::{Table, TableError, TableResult};

fn polars_error(e: impl std::fmt::Display) -> TableError {
    TableError::Polars(e.to_string())
}

/// An arrow-rs array as a Polars series named `name`.
pub fn series_from_arrow(name: &str, array: &ArrayRef) -> TableResult<Series> {
    let (array, schema) = to_ffi(&array.to_data())?;
    // SAFETY: both are the C Data Interface's `ArrowArray` / `ArrowSchema` (`#[repr(C)]`, the
    // same fields in the same order; transmute checks their sizes). Ownership moves with the
    // struct: its release callback runs once, from Polars' side.
    let (array, schema) = unsafe {
        (
            std::mem::transmute::<FFI_ArrowArray, pl::ArrowArray>(array),
            std::mem::transmute::<FFI_ArrowSchema, pl::ArrowSchema>(schema),
        )
    };
    // SAFETY: the structs were just exported by arrow-rs, valid by its contract
    let field = unsafe { pl::import_field_from_c(&schema) }.map_err(polars_error)?;
    let imported = unsafe { pl::import_array_from_c(array, field.dtype) }.map_err(polars_error)?;
    Series::from_arrow(PlSmallStr::from(name), imported).map_err(polars_error)
}

/// A Polars series as an arrow-rs array (its chunks made one first).
pub fn series_to_arrow(series: &Series) -> TableResult<ArrayRef> {
    let series = if series.n_chunks() == 1 { series.clone() } else { series.rechunk() };
    let array = series.to_arrow(0, CompatLevel::newest());
    let field = polars_arrow::datatypes::Field::new(series.name().clone(), array.dtype().clone(), true);
    let schema = pl::export_field_to_c(&field);
    let array = pl::export_array_to_c(array);
    // SAFETY: as in `series_from_arrow`, the other way
    let (array, schema) = unsafe {
        (
            std::mem::transmute::<pl::ArrowArray, FFI_ArrowArray>(array),
            std::mem::transmute::<pl::ArrowSchema, FFI_ArrowSchema>(schema),
        )
    };
    // SAFETY: the structs were just exported by Polars, valid by its contract
    let data = unsafe { from_ffi(array, &schema) }?;
    Ok(make_array(data))
}

/// The table as a Polars data frame (its columns' meta stays with the [`Table`]).
pub fn to_polars(table: &Table) -> TableResult<DataFrame> {
    let batch = table.batch()?;
    let columns: Vec<Column> = batch
        .schema()
        .fields()
        .iter()
        .zip(batch.columns())
        .map(|(f, a)| series_from_arrow(f.name(), a).map(Column::from))
        .collect::<TableResult<_>>()?;
    DataFrame::new(table.height(), columns).map_err(polars_error)
}

/// A Polars data frame as a table (no column meta).
pub fn from_polars(frame: &DataFrame) -> TableResult<Table> {
    let mut fields = Vec::with_capacity(frame.width());
    let mut arrays = Vec::with_capacity(frame.width());
    for c in frame.columns() {
        let a = series_to_arrow(c.as_materialized_series())?;
        fields.push(Field::new(c.name().as_str(), a.data_type().clone(), true));
        arrays.push(a);
    }
    let options = arrow::array::RecordBatchOptions::new().with_row_count(Some(frame.height()));
    Ok(Table::new(RecordBatch::try_new_with_options(Arc::new(Schema::new(fields)), arrays, &options)?))
}

impl Table {
    /// The table as a Polars data frame ([`to_polars`]).
    pub fn to_polars(&self) -> TableResult<DataFrame> {
        to_polars(self)
    }

    /// A Polars data frame as a table ([`from_polars`]).
    pub fn from_polars(frame: &DataFrame) -> TableResult<Table> {
        from_polars(frame)
    }

    /// The table as a lazy Polars query to build on.
    pub fn lazy(&self) -> TableResult<LazyFrame> {
        Ok(self.to_polars()?.lazy())
    }

    /// The table `query` makes of this one, run by Polars; columns it keeps by name keep their
    /// role, unit and label.
    pub fn query(&self, query: impl FnOnce(LazyFrame) -> LazyFrame) -> TableResult<Table> {
        let frame = query(self.lazy()?).collect().map_err(polars_error)?;
        let mut out = Table::from_polars(&frame)?;
        for name in out.names() {
            if self.has(&name) {
                out.set_meta(&name, self.meta(&name))?;
            }
        }
        Ok(out)
    }

    /// One row per distinct `keys` (in the order each first appears) with the `aggs`
    /// (`col("rate").mean()`, `len()`).
    pub fn group_by(&self, keys: &[&str], aggs: Vec<Expr>) -> TableResult<Table> {
        let keys: Vec<Expr> = keys.iter().map(|k| col(*k)).collect();
        self.query(|lf| lf.group_by_stable(keys).agg(aggs))
    }

    /// The rows of this table joined with `other`'s where `left_on` equals `right_on`.
    pub fn join(&self, other: &Table, left_on: &[&str], right_on: &[&str], how: JoinType) -> TableResult<Table> {
        let left: Vec<Expr> = left_on.iter().map(|k| col(*k)).collect();
        let right: Vec<Expr> = right_on.iter().map(|k| col(*k)).collect();
        let other_lf = other.lazy()?;
        let mut out = self.query(|lf| lf.join(other_lf, left, right, JoinArgs::new(how)))?;
        for name in out.names() {
            if !self.has(&name) && other.has(&name) {
                out.set_meta(&name, other.meta(&name))?;
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ColumnData, ColumnMeta, Role};
    use polars::prelude::{len, lit};

    fn units() -> Table {
        Table::from_columns(vec![
            ("index", ColumnData::U32(vec![0, 1, 2, 3])),
            ("label", ColumnData::Text(["good", "mua", "good", "noise"].map(String::from).to_vec())),
            ("rate", ColumnData::OptF64(vec![Some(4.0), Some(9.5), None, Some(1.25)])),
            ("ok", ColumnData::Bool(vec![true, false, true, false])),
        ])
        .unwrap()
        .with_meta("rate", ColumnMeta::role(Role::Measure).unit("Hz"))
        .unwrap()
    }

    #[test]
    fn arrow_and_polars_round_trip() {
        let t = units();
        let df = t.to_polars().unwrap();
        assert_eq!(df.height(), 4);
        assert_eq!(df.column("rate").unwrap().null_count(), 1);
        let back = Table::from_polars(&df).unwrap();
        assert_eq!(back.values("rate").unwrap(), t.values("rate").unwrap());
        assert_eq!(back.labels("label").unwrap(), t.labels("label").unwrap());
        assert_eq!(back.labels("ok").unwrap(), ["true", "false", "true", "false"]);
        assert_eq!(back.values("index").unwrap(), t.values("index").unwrap());
        // The numbers cross without a copy: the same buffer on both sides
        let rate = t.column("rate").unwrap();
        let s = series_from_arrow("rate", rate).unwrap();
        let ptr = s.f64().unwrap().downcast_iter().next().unwrap().values().as_ptr();
        assert_eq!(ptr, rate.to_data().buffers()[0].as_ptr() as *const f64);
        // Many chunks become one
        let mut two = s.clone();
        two.append(&s).unwrap();
        assert_eq!(series_to_arrow(&two).unwrap().len(), 8);
    }

    #[test]
    fn queries_group_by_and_joins_keep_the_meta() {
        let t = units();
        let fast = t.query(|lf| lf.filter(col("rate").gt(lit(2.0)))).unwrap();
        assert_eq!(fast.labels("label").unwrap(), ["good", "mua"]);
        assert_eq!(fast.meta("rate").unit.as_deref(), Some("Hz"));
        let by = t.group_by(&["label"], vec![col("rate").mean().alias("rate"), len().alias("n")]).unwrap();
        assert_eq!(by.labels("label").unwrap(), ["good", "mua", "noise"]);
        assert_eq!(by.values("rate").unwrap(), [Some(4.0), Some(9.5), Some(1.25)]);
        assert_eq!(by.values("n").unwrap(), [Some(2.0), Some(1.0), Some(1.0)]);
        let names = Table::from_columns(vec![
            ("label", ColumnData::Text(["good", "mua"].map(String::from).to_vec())),
            ("kept", ColumnData::Bool(vec![true, false])),
        ])
        .unwrap()
        .with_meta("kept", ColumnMeta::role(Role::Group))
        .unwrap();
        let joined = t.join(&names, &["label"], &["label"], JoinType::Inner).unwrap();
        assert_eq!(joined.height(), 3);
        assert_eq!(joined.meta("kept").role, Role::Group);
        assert_eq!(joined.meta("rate").role, Role::Measure);
    }
}
