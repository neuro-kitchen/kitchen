//! The row order a view asks for: sorted by a column, optionally only the rows with one value of
//! a text column, as indices (from dspk's table).

use arrow::array::{Array as _, AsArray as _};
use arrow::compute::cast;
use arrow::datatypes::{DataType, UInt64Type};

use crate::{SortKey, Table, TableError, TableResult};

/// Only the rows whose column `column` reads `value` (as [`Table::labels`] writes it).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Only<'a> {
    /// The column.
    pub column: &'a str,
    /// The value kept.
    pub value: &'a str,
}

/// The rows (positions in `table`) in the order a view shows them: sorted by `by` (`descending`;
/// missing values last; ties in table order), keeping only the rows `only` selects when given.
pub fn rows_in_order(table: &Table, by: &str, descending: bool, only: Option<Only<'_>>) -> TableResult<Vec<usize>> {
    let mut rows = table.sorted_rows(&[SortKey { column: by.to_string(), descending }])?;
    if let Some(only) = only {
        let labels = table.labels(only.column)?;
        rows.retain(|&r| labels[r] == only.value);
    }
    Ok(rows)
}

/// The values of the integer column `index` in the order a view shows the rows
/// ([`rows_in_order`]).
///
/// `index` is the caller's own row key (a unit's position in its sorting), so the result indexes
/// the caller's records, not this table.
pub fn order(
    table: &Table,
    index: &str,
    by: &str,
    descending: bool,
    only: Option<Only<'_>>,
) -> TableResult<Vec<usize>> {
    let keys = table.column(index)?;
    if !keys.data_type().is_integer() {
        return Err(TableError::NotNumeric { column: index.to_string(), ty: keys.data_type().to_string() });
    }
    let keys = cast(keys, &DataType::UInt64)?;
    let keys = keys.as_primitive::<UInt64Type>();
    rows_in_order(table, by, descending, only)?
        .into_iter()
        .map(|r| {
            if keys.is_null(r) {
                Err(TableError::Missing { column: index.to_string(), row: r })
            } else {
                Ok(keys.value(r) as usize)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ColumnData;

    fn units() -> Table {
        Table::from_columns(vec![
            ("index", ColumnData::U32(vec![0, 1, 2, 3])),
            ("label", ColumnData::Text(["good", "mua", "good", "noise"].map(String::from).to_vec())),
            ("rate", ColumnData::OptF64(vec![Some(4.0), Some(9.5), None, Some(1.25)])),
        ])
        .unwrap()
    }

    #[test]
    fn order_sorts_filters_and_puts_nulls_last() {
        let t = units();
        assert_eq!(order(&t, "index", "rate", false, None).unwrap(), vec![3, 0, 1, 2]);
        assert_eq!(order(&t, "index", "rate", true, None).unwrap(), vec![1, 0, 3, 2]);
        let good = Only { column: "label", value: "good" };
        assert_eq!(order(&t, "index", "rate", true, Some(good)).unwrap(), vec![0, 2]);
        assert!(order(&t, "index", "missing", true, None).is_err());
        assert!(order(&t, "label", "rate", true, None).is_err());
        let shifted = t
            .with_columns_of(&Table::from_columns(vec![("index", ColumnData::U32(vec![10, 11, 12, 13]))]).unwrap())
            .unwrap();
        assert_eq!(order(&shifted, "index", "label", false, None).unwrap(), vec![10, 12, 11, 13]);
        assert_eq!(rows_in_order(&t, "label", true, None).unwrap(), vec![3, 1, 0, 2]);
    }
}
