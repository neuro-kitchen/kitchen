//! The table: Arrow arrays and what kitchen knows about each column beyond its values (its
//! [`Role`], unit and label), with the plain accessors operations and figures read
//! ([`Table::values`], [`Table::labels`], [`Table::groups`]) and the arrow compute kernels
//! (sort, filter, take, casts, summaries) that work on every target.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use arrow::array::{
    Array, ArrayRef, AsArray as _, BooleanArray, Float64Array, Int64Array, RecordBatch, RecordBatchOptions,
    StringArray, UInt32Array, UInt64Array,
};
use arrow::compute::{SortColumn, SortOptions, cast, filter_record_batch, lexsort_to_indices, take_record_batch};
use arrow::datatypes::{DataType, Field, Float64Type, Metadata, Schema, SchemaRef};
use serde::{Deserialize, Serialize};

use crate::columns::{Column, ColumnSource};
use crate::{TableError, TableResult};

/// The field metadata keys a column's role, unit and label are kept under in a schema, so they
/// travel with the arrays (Parquet, Arrow IPC).
pub const META_ROLE: &str = "kitchen.role";
/// See [`META_ROLE`].
pub const META_UNIT: &str = "kitchen.unit";
/// See [`META_ROLE`].
pub const META_LABEL: &str = "kitchen.label";

/// What a column is for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// A value measured (a firing rate, an intensity): what statistics describe and test.
    Measure,
    /// A grouping (a condition, a genotype, a treatment): what statistics compare.
    Group,
    /// An identifier (an animal, a cell, a recording): what repeated measures pair by.
    Id,
    /// Anything else.
    #[default]
    Other,
}

impl Role {
    /// Its name as written (`measure`, `group`, `id`, `other`).
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Measure => "measure",
            Role::Group => "group",
            Role::Id => "id",
            Role::Other => "other",
        }
    }

    /// The role written as `text` (as [`Role::as_str`] writes it).
    pub fn parse(text: &str) -> Option<Role> {
        match text {
            "measure" => Some(Role::Measure),
            "group" => Some(Role::Group),
            "id" => Some(Role::Id),
            "other" => Some(Role::Other),
            _ => None,
        }
    }
}

/// What kitchen knows about a column beyond its values.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnMeta {
    /// What it is for.
    #[serde(default)]
    pub role: Role,
    /// Its unit (`Hz`, `µm²`), shown on axes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// What to call it on a figure, when not its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

impl ColumnMeta {
    /// A column with `role`.
    pub fn role(role: Role) -> Self {
        Self { role, ..Self::default() }
    }

    /// With its unit.
    pub fn unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    /// With its label.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    fn from_field(field: &Field) -> Option<ColumnMeta> {
        let m = field.metadata();
        let role = m.get(META_ROLE).and_then(|r| Role::parse(r));
        let unit = m.get(META_UNIT).cloned();
        let label = m.get(META_LABEL).cloned();
        (role.is_some() || unit.is_some() || label.is_some()).then(|| ColumnMeta {
            role: role.unwrap_or_default(),
            unit,
            label,
        })
    }

    fn write_into(&self, metadata: &mut Metadata) {
        metadata.remove(META_ROLE);
        metadata.remove(META_UNIT);
        metadata.remove(META_LABEL);
        if self.role != Role::Other {
            metadata.insert(META_ROLE, self.role.as_str());
        }
        if let Some(u) = &self.unit {
            metadata.insert(META_UNIT, u.as_str());
        }
        if let Some(l) = &self.label {
            metadata.insert(META_LABEL, l.as_str());
        }
    }
}

/// One column's values, to build a table from (results, examples, tests).
#[derive(Debug, Clone, PartialEq)]
pub enum ColumnData {
    /// Numbers (`NaN` reads back as missing through [`Table::values`]).
    F64(Vec<f64>),
    /// Numbers, some missing.
    OptF64(Vec<Option<f64>>),
    /// Signed integers.
    I64(Vec<i64>),
    /// Unsigned integers.
    U64(Vec<u64>),
    /// Small unsigned integers (row keys, indices).
    U32(Vec<u32>),
    /// Text.
    Text(Vec<String>),
    /// Text, some missing.
    OptText(Vec<Option<String>>),
    /// Yes or no.
    Bool(Vec<bool>),
}

impl ColumnData {
    /// Its rows.
    pub fn len(&self) -> usize {
        match self {
            Self::F64(v) => v.len(),
            Self::OptF64(v) => v.len(),
            Self::I64(v) => v.len(),
            Self::U64(v) => v.len(),
            Self::U32(v) => v.len(),
            Self::Text(v) => v.len(),
            Self::OptText(v) => v.len(),
            Self::Bool(v) => v.len(),
        }
    }

    /// No rows.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// As an Arrow array.
    pub fn into_array(self) -> ArrayRef {
        match self {
            Self::F64(v) => Arc::new(Float64Array::from(v)),
            Self::OptF64(v) => Arc::new(Float64Array::from(v)),
            Self::I64(v) => Arc::new(Int64Array::from(v)),
            Self::U64(v) => Arc::new(UInt64Array::from(v)),
            Self::U32(v) => Arc::new(UInt32Array::from(v)),
            Self::Text(v) => Arc::new(StringArray::from(v)),
            Self::OptText(v) => Arc::new(StringArray::from(v)),
            Self::Bool(v) => Arc::new(BooleanArray::from(v)),
        }
    }
}

/// The values of one group: its key (one label per grouping column) and its measurements.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// One label per grouping column.
    pub key: Vec<String>,
    /// Its measurements, in row order.
    pub values: Vec<f64>,
    /// Rows left out: a missing or not-a-number measurement.
    pub missing: usize,
    /// The rows of the group, in table order (its measurements' and its missing ones').
    pub rows: Vec<usize>,
}

impl Group {
    /// The key as one label (`"control"`, `"KO / day 3"`).
    pub fn label(&self) -> String {
        self.key.join(" / ")
    }
}

/// One sort key: a column, up or down. Missing values go last either way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortKey {
    /// The column.
    pub column: String,
    /// Largest first.
    pub descending: bool,
}

impl SortKey {
    /// Sorts by `column`, smallest first.
    pub fn asc(column: impl Into<String>) -> Self {
        Self { column: column.into(), descending: false }
    }

    /// Sorts by `column`, largest first.
    pub fn desc(column: impl Into<String>) -> Self {
        Self { column: column.into(), descending: true }
    }
}

/// A number column's summary (from its finite values).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stats {
    /// Rows.
    pub rows: usize,
    /// Missing or not-a-number rows.
    pub missing: usize,
    /// Smallest (`None`: no values).
    pub min: Option<f64>,
    /// Largest.
    pub max: Option<f64>,
    /// Sum of the values.
    pub sum: f64,
    /// Their mean.
    pub mean: Option<f64>,
}

/// Arrow arrays of one length and each column's role, unit and label. A column of a large file may be
/// read only when first used ([`crate::columns`]).
#[derive(Debug, Clone)]
pub struct Table {
    schema: SchemaRef,
    rows: usize,
    columns: Vec<Column>,
    meta: BTreeMap<String, ColumnMeta>,
    /// Where a table larger than memory keeps what steps make of it.
    #[cfg(all(feature = "mapped", not(target_arch = "wasm32")))]
    pub(crate) store: Option<Arc<crate::mapped::Store>>,
}

impl Default for Table {
    fn default() -> Self {
        Self::new(RecordBatch::new_empty(Arc::new(Schema::empty())))
    }
}

impl PartialEq for Table {
    fn eq(&self, other: &Self) -> bool {
        self.names() == other.names()
            && self.height() == other.height()
            && self.names().iter().all(|n| matches!((self.column(n), other.column(n)), (Ok(a), Ok(b)) if a == b))
            && self.names().iter().all(|n| self.meta(n) == other.meta(n))
    }
}

fn batch(schema: SchemaRef, columns: Vec<ArrayRef>, rows: usize) -> TableResult<RecordBatch> {
    Ok(RecordBatch::try_new_with_options(schema, columns, &RecordBatchOptions::new().with_row_count(Some(rows)))?)
}

impl Table {
    /// The table of `batch`; a column's role, unit and label are read from its field metadata
    /// (as [`Table::to_batch`] writes them).
    pub fn new(batch: RecordBatch) -> Self {
        let meta = batch
            .schema()
            .fields()
            .iter()
            .filter_map(|f| ColumnMeta::from_field(f).map(|m| (f.name().clone(), m)))
            .collect();
        let columns = batch.columns().iter().map(|a| Column::of(a.clone())).collect();
        Self::of_parts(batch.schema(), batch.num_rows(), columns, meta)
    }

    fn of_parts(schema: SchemaRef, rows: usize, columns: Vec<Column>, meta: BTreeMap<String, ColumnMeta>) -> Self {
        Self {
            schema,
            rows,
            columns,
            meta,
            #[cfg(all(feature = "mapped", not(target_arch = "wasm32")))]
            store: None,
        }
    }

    /// A table whose columns `source` reads when they are first used.
    pub fn of_source(schema: SchemaRef, rows: usize, source: Arc<dyn ColumnSource>) -> Self {
        let columns = (0..schema.fields().len()).map(|i| Column::later(source.clone(), i, rows)).collect();
        let mut t = Self::new(RecordBatch::new_empty(schema));
        (t.rows, t.columns) = (rows, columns);
        t
    }

    /// Whether steps run on it in batches (it was opened larger than memory may hold).
    pub fn in_batches(&self) -> bool {
        #[cfg(all(feature = "mapped", not(target_arch = "wasm32")))]
        return self.store.is_some();
        #[cfg(not(all(feature = "mapped", not(target_arch = "wasm32"))))]
        false
    }

    /// Whether column `column` is in memory or mapped already.
    pub fn is_loaded(&self, column: &str) -> bool {
        self.schema.index_of(column).is_ok_and(|i| self.columns[i].loaded())
    }

    /// A table from named Arrow arrays of equal length.
    pub fn from_arrays(columns: Vec<(&str, ArrayRef)>) -> TableResult<Self> {
        if let Some((first, rest)) = columns.split_first()
            && let Some((name, a)) = rest.iter().find(|(_, a)| a.len() != first.1.len())
        {
            return Err(TableError::Length(format!(
                "column {name} has {} values, {} has {}",
                a.len(),
                first.0,
                first.1.len()
            )));
        }
        let rows = columns.first().map_or(0, |(_, a)| a.len());
        let fields: Vec<Field> = columns.iter().map(|(n, a)| Field::new(*n, a.data_type().clone(), true)).collect();
        let arrays = columns.into_iter().map(|(_, a)| a).collect();
        Ok(Self::new(batch(Arc::new(Schema::new(fields)), arrays, rows)?))
    }

    /// A table from named columns of equal length (results, examples, tests).
    pub fn from_columns(columns: Vec<(&str, ColumnData)>) -> TableResult<Self> {
        Self::from_arrays(columns.into_iter().map(|(n, d)| (n, d.into_array())).collect())
    }

    /// This table with `other`'s columns added (same height; a column of the same name is
    /// replaced). Roles and units of both are kept. Used for derived columns: PCA scores, cluster
    /// labels, residuals.
    pub fn with_columns_of(&self, other: &Table) -> TableResult<Table> {
        if other.height() != self.height() {
            return Err(TableError::Length(format!(
                "{} rows cannot join a table of {}",
                other.height(),
                self.height()
            )));
        }
        let mut fields: Vec<Field> = self.schema.fields().iter().map(|f| f.as_ref().clone()).collect();
        let mut columns = self.columns.clone();
        for (f, c) in other.schema.fields().iter().zip(&other.columns) {
            match fields.iter().position(|g| g.name() == f.name()) {
                Some(i) => {
                    fields[i] = f.as_ref().clone();
                    columns[i] = c.clone();
                }
                None => {
                    fields.push(f.as_ref().clone());
                    columns.push(c.clone());
                }
            }
        }
        let mut meta = self.meta.clone();
        meta.extend(other.meta.clone());
        Ok(Self::of_parts(Arc::new(Schema::new(fields)), self.height(), columns, meta))
    }

    /// The arrays as they are (their schema's metadata as it came in).
    pub fn batch(&self) -> TableResult<RecordBatch> {
        let arrays = self.columns.iter().map(|c| c.get().cloned()).collect::<TableResult<_>>()?;
        batch(self.schema.clone(), arrays, self.rows)
    }

    /// Its columns' names and types.
    pub fn schema(&self) -> &SchemaRef {
        &self.schema
    }

    /// The arrays with each column's role, unit and label written into its field metadata
    /// ([`META_ROLE`], [`META_UNIT`], [`META_LABEL`]): what Parquet and Arrow IPC keep.
    pub fn to_batch(&self) -> TableResult<RecordBatch> {
        let schema = &self.schema;
        let fields: Vec<Field> = schema
            .fields()
            .iter()
            .map(|f| {
                let mut md = f.metadata().clone();
                self.meta(f.name()).write_into(&mut md);
                f.as_ref().clone().with_metadata(md)
            })
            .collect();
        let schema = Schema::new_with_metadata(fields, schema.metadata().clone());
        Ok(self.batch()?.with_schema(Arc::new(schema))?)
    }

    /// The arrays, consumed.
    pub fn into_batch(self) -> TableResult<RecordBatch> {
        self.to_batch()
    }

    /// Rows.
    pub fn height(&self) -> usize {
        self.rows
    }

    /// Columns.
    pub fn width(&self) -> usize {
        self.columns.len()
    }

    /// Column names, in order.
    pub fn names(&self) -> Vec<String> {
        self.schema.fields().iter().map(|f| f.name().clone()).collect()
    }

    /// Whether it has a column `column`.
    pub fn has(&self, column: &str) -> bool {
        self.schema.index_of(column).is_ok()
    }

    /// A column's role, unit and label (the default when none was set).
    pub fn meta(&self, column: &str) -> ColumnMeta {
        self.meta.get(column).cloned().unwrap_or_default()
    }

    /// Sets a column's role, unit and label; the column must exist.
    pub fn set_meta(&mut self, column: &str, meta: ColumnMeta) -> TableResult<()> {
        self.index(column)?;
        self.meta.insert(column.to_string(), meta);
        Ok(())
    }

    /// With a column's role, unit and label set.
    pub fn with_meta(mut self, column: &str, meta: ColumnMeta) -> TableResult<Self> {
        self.set_meta(column, meta)?;
        Ok(self)
    }

    /// The columns with `role`, in order.
    pub fn with_role(&self, role: Role) -> Vec<String> {
        self.names().into_iter().filter(|n| self.meta(n).role == role).collect()
    }

    /// The column's label for a figure: its label, else its name, with its unit (`rate (Hz)`).
    pub fn axis_label(&self, column: &str) -> String {
        let meta = self.meta(column);
        let name = meta.label.unwrap_or_else(|| column.to_string());
        match meta.unit {
            Some(unit) => format!("{name} ({unit})"),
            None => name,
        }
    }

    fn index(&self, column: &str) -> TableResult<usize> {
        self.schema.index_of(column).map_err(|_| TableError::NoColumn { column: column.to_string(), have: self.names().join(", ") })
    }

    /// A column's type (the column is not read).
    pub fn data_type(&self, column: &str) -> TableResult<&DataType> {
        Ok(self.schema.field(self.index(column)?).data_type())
    }

    /// A column's array (read now, when it was not yet).
    pub fn column(&self, column: &str) -> TableResult<&ArrayRef> {
        self.columns[self.index(column)?].get()
    }

    /// Whether a column holds numbers (by its type: text that would parse as numbers is text).
    pub fn is_numeric(&self, column: &str) -> bool {
        self.data_type(column).is_ok_and(DataType::is_numeric)
    }

    /// A column as numbers (`None`: missing, or not a finite number); yes or no as 1 or 0. Text is
    /// not numeric.
    pub fn values(&self, column: &str) -> TableResult<Vec<Option<f64>>> {
        let c = self.column(column)?;
        if !c.data_type().is_numeric() && *c.data_type() != DataType::Boolean {
            return Err(TableError::NotNumeric { column: column.to_string(), ty: c.data_type().to_string() });
        }
        let f = cast(c, &DataType::Float64)?;
        Ok(f.as_primitive::<Float64Type>().iter().map(|v| v.filter(|x| x.is_finite())).collect())
    }

    /// A column as labels (any type, written as text; missing values as an empty label).
    pub fn labels(&self, column: &str) -> TableResult<Vec<String>> {
        Ok(self.text(column)?.into_iter().map(Option::unwrap_or_default).collect())
    }

    /// A column as text, missing values as `None`.
    pub fn text(&self, column: &str) -> TableResult<Vec<Option<String>>> {
        let c = cast(self.column(column)?, &DataType::Utf8)?;
        Ok(c.as_string::<i32>().iter().map(|v| v.map(str::to_string)).collect())
    }

    /// The measurements of `value` split by the `by` columns, in the order each group first
    /// appears (the order a person wrote the data in, kept on figures). Missing and not-a-number
    /// measurements are left out and counted. No `by`: one group with every value.
    pub fn groups(&self, value: &str, by: &[&str]) -> TableResult<Vec<Group>> {
        let values = self.values(value)?;
        let keys: Vec<Vec<String>> = by.iter().map(|c| self.labels(c)).collect::<TableResult<_>>()?;
        let mut index: HashMap<Vec<String>, usize> = HashMap::new();
        let mut groups: Vec<Group> = Vec::new();
        for (row, v) in values.into_iter().enumerate() {
            let key: Vec<String> = keys.iter().map(|k| k[row].clone()).collect();
            let at = *index.entry(key.clone()).or_insert_with(|| {
                groups.push(Group { key, values: Vec::new(), missing: 0, rows: Vec::new() });
                groups.len() - 1
            });
            groups[at].rows.push(row);
            match v {
                Some(x) => groups[at].values.push(x),
                None => groups[at].missing += 1,
            }
        }
        Ok(groups)
    }

    /// A number column's count, missing, minimum, maximum, sum and mean.
    pub fn stats(&self, column: &str) -> TableResult<Stats> {
        let values = self.values(column)?;
        let present: Vec<f64> = values.iter().flatten().copied().collect();
        let sum: f64 = present.iter().sum();
        Ok(Stats {
            rows: values.len(),
            missing: values.len() - present.len(),
            min: present.iter().copied().reduce(f64::min),
            max: present.iter().copied().reduce(f64::max),
            sum,
            mean: (!present.is_empty()).then(|| sum / present.len() as f64),
        })
    }

    /// The rows in the order of `keys` (the first decides, the next break ties; missing values
    /// last; rows still tied keep their table order).
    pub fn sorted_rows(&self, keys: &[SortKey]) -> TableResult<Vec<usize>> {
        let mut columns: Vec<SortColumn> = keys
            .iter()
            .map(|k| {
                Ok(SortColumn {
                    values: self.column(&k.column)?.clone(),
                    options: Some(SortOptions { descending: k.descending, nulls_first: false }),
                })
            })
            .collect::<TableResult<_>>()?;
        // The row itself breaks the last tie: the same order on every target
        columns.push(SortColumn {
            values: Arc::new(UInt32Array::from_iter_values(0..self.height() as u32)),
            options: None,
        });
        let idx = lexsort_to_indices(&columns, None)?;
        Ok(idx.values().iter().map(|&i| i as usize).collect())
    }

    /// The table sorted by `keys` (see [`Table::sorted_rows`]).
    pub fn sort(&self, keys: &[SortKey]) -> TableResult<Table> {
        self.take(&self.sorted_rows(keys)?)
    }

    /// `batch` with this table's roles, units and labels.
    fn of_batch(&self, batch: RecordBatch) -> Table {
        let mut t = Table::new(batch);
        t.meta = self.meta.clone();
        t
    }

    /// The rows at `rows`, in that order.
    pub fn take(&self, rows: &[usize]) -> TableResult<Table> {
        let idx = UInt32Array::from_iter_values(rows.iter().map(|&r| r as u32));
        Ok(self.of_batch(take_record_batch(&self.batch()?, &idx)?))
    }

    /// The rows where `mask` is true.
    pub fn filter(&self, mask: &BooleanArray) -> TableResult<Table> {
        Ok(self.of_batch(filter_record_batch(&self.batch()?, mask)?))
    }

    /// The rows `keep` says yes to.
    pub fn filter_rows(&self, keep: impl Fn(usize) -> bool) -> TableResult<Table> {
        self.filter(&BooleanArray::from_iter((0..self.height()).map(|r| Some(keep(r)))))
    }

    /// Only `columns`, in that order.
    pub fn select(&self, columns: &[&str]) -> TableResult<Table> {
        let idx: Vec<usize> = columns
            .iter()
            .map(|c| self.index(c))
            .collect::<TableResult<_>>()?;
        let meta = columns.iter().filter_map(|c| self.meta.get(*c).map(|m| (c.to_string(), m.clone()))).collect();
        let picked = idx.iter().map(|i| self.columns[*i].clone()).collect();
        Ok(Self::of_parts(Arc::new(self.schema.project(&idx)?), self.rows, picked, meta))
    }

    /// The table with `column` cast to `to` (Arrow's casts: numbers, text, dates).
    pub fn cast(&self, column: &str, to: &DataType) -> TableResult<Table> {
        let at = self.index(column)?;
        let mut fields: Vec<Field> = self.schema.fields().iter().map(|f| f.as_ref().clone()).collect();
        let mut columns = self.columns.clone();
        columns[at] = Column::of(cast(columns[at].get()?, to)?);
        fields[at] = fields[at].clone().with_data_type(to.clone()).with_nullable(true);
        Ok(Self::of_parts(Arc::new(Schema::new(fields)), self.rows, columns, self.meta.clone()))
    }

    /// Rows `offset..offset + len` (no copy; of a column not read yet, only those rows are read).
    pub fn slice(&self, offset: usize, len: usize) -> Table {
        assert!(offset + len <= self.rows, "rows {offset}..{} of {}", offset + len, self.rows);
        let columns = self.columns.iter().map(|c| c.slice(offset, len)).collect();
        Self::of_parts(self.schema.clone(), len, columns, self.meta.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Table {
        Table::from_columns(vec![
            ("condition", ColumnData::Text(["ko", "wt", "ko", "wt", "ko"].map(String::from).to_vec())),
            ("rate", ColumnData::F64(vec![1.0, 2.0, f64::NAN, 4.0, 5.0])),
        ])
        .unwrap()
    }

    #[test]
    fn groups_keep_their_first_order_and_count_what_is_missing() {
        let groups = example().groups("rate", &["condition"]).unwrap();
        assert_eq!(groups.iter().map(Group::label).collect::<Vec<_>>(), ["ko", "wt"]);
        assert_eq!(groups[0].values, [1.0, 5.0]);
        assert_eq!(groups[0].missing, 1);
        assert_eq!(groups[0].rows, [0, 2, 4]);
        assert_eq!(groups[1].values, [2.0, 4.0]);
        let all = example().groups("rate", &[]).unwrap();
        assert_eq!((all.len(), all[0].values.len()), (1, 4));
    }

    #[test]
    fn roles_units_and_labels() {
        let mut table = example();
        table.set_meta("rate", ColumnMeta::role(Role::Measure).unit("Hz")).unwrap();
        assert_eq!(table.axis_label("rate"), "rate (Hz)");
        assert_eq!(table.with_role(Role::Measure), ["rate"]);
        assert!(table.set_meta("nope", ColumnMeta::default()).is_err());
        assert!(table.values("nope").is_err());
        assert!(matches!(table.values("condition"), Err(TableError::NotNumeric { .. })));
        assert!(Table::from_columns(vec![("a", ColumnData::F64(vec![1.0])), ("b", ColumnData::U64(vec![]))]).is_err());
        // The meta travels in the schema and comes back from it
        let back = Table::new(table.to_batch().unwrap());
        assert_eq!(back.meta("rate"), table.meta("rate"));
        assert_eq!(back.meta("condition"), ColumnMeta::default());
        let json = serde_json::to_string(&table.meta("rate")).unwrap();
        assert_eq!(json, r#"{"role":"measure","unit":"Hz"}"#);
    }

    #[test]
    fn values_labels_and_stats() {
        let t = example();
        assert_eq!(t.values("rate").unwrap(), [Some(1.0), Some(2.0), None, Some(4.0), Some(5.0)]);
        assert_eq!(t.labels("rate").unwrap()[0], "1.0");
        assert_eq!(t.labels("condition").unwrap(), ["ko", "wt", "ko", "wt", "ko"]);
        let s = t.stats("rate").unwrap();
        assert_eq!((s.rows, s.missing, s.min, s.max, s.sum, s.mean), (5, 1, Some(1.0), Some(5.0), 12.0, Some(3.0)));
        let ints = Table::from_columns(vec![("n", ColumnData::U32(vec![3, 1]))]).unwrap();
        assert!(ints.is_numeric("n"));
        assert_eq!(ints.values("n").unwrap(), [Some(3.0), Some(1.0)]);
    }

    #[test]
    fn sort_filter_take_select_cast_and_join_columns() {
        let t = Table::from_columns(vec![
            ("g", ColumnData::Text(["b", "a", "b", "a"].map(String::from).to_vec())),
            ("x", ColumnData::OptF64(vec![Some(2.0), None, Some(1.0), Some(2.0)])),
        ])
        .unwrap()
        .with_meta("x", ColumnMeta::role(Role::Measure))
        .unwrap();
        // Missing last both ways; ties keep table order
        assert_eq!(t.sorted_rows(&[SortKey::asc("x")]).unwrap(), [2, 0, 3, 1]);
        assert_eq!(t.sorted_rows(&[SortKey::desc("x")]).unwrap(), [0, 3, 2, 1]);
        assert_eq!(t.sorted_rows(&[SortKey::asc("g"), SortKey::desc("x")]).unwrap(), [3, 1, 0, 2]);
        assert!(t.sorted_rows(&[SortKey::asc("nope")]).is_err());
        let sorted = t.sort(&[SortKey::asc("x")]).unwrap();
        assert_eq!(sorted.labels("g").unwrap(), ["b", "b", "a", "a"]);
        assert_eq!(sorted.meta("x").role, Role::Measure);
        let only_a = t.filter_rows(|r| r % 2 == 1).unwrap();
        assert_eq!(only_a.labels("g").unwrap(), ["a", "a"]);
        assert_eq!(t.take(&[3, 0]).unwrap().values("x").unwrap(), [Some(2.0), Some(2.0)]);
        let x = t.select(&["x"]).unwrap();
        assert_eq!((x.names(), x.meta("x").role), (vec!["x".to_string()], Role::Measure));
        assert!(t.select(&["nope"]).is_err());
        let text = t.cast("x", &DataType::Utf8).unwrap();
        assert!(!text.is_numeric("x"));
        assert_eq!(text.text("x").unwrap()[1], None);
        let more = Table::from_columns(vec![("y", ColumnData::I64(vec![1, 2, 3, 4]))]).unwrap();
        let both = t.with_columns_of(&more).unwrap();
        assert_eq!(both.names(), ["g", "x", "y"]);
        assert!(t.with_columns_of(&more.slice(0, 2)).is_err());
        assert_eq!(t.slice(1, 2).height(), 2);
        assert_eq!(t, t.clone());
        assert_eq!(Table::default().height(), 0);
    }
}
