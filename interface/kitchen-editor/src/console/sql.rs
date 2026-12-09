//! SQL cells, as the Console draws them: the query runs in the Console's session (kitchen-scripts
//! `languages::sql`, by the SQL program found); here is only its answer as rows to show (plan 66:
//! the editor draws, the runtime runs).

use kitchen_scripts::languages::sql::Table;

/// Rows of a result shown before "N more rows".
pub(super) const SHOWN_ROWS: usize = 10;
/// Rows of a result drawn at most ("N more rows" shows up to this).
const DRAWN_ROWS: usize = 200;

/// A result, as the Console draws it: the column names and the first rows as text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    /// Its name in later cells (`q1`).
    pub name: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// All its rows.
    pub total: usize,
}

impl Preview {
    pub(super) fn of(name: &str, table: &Table) -> Self {
        let columns = table.names();
        let drawn = table.height().min(DRAWN_ROWS);
        let text: Vec<Vec<String>> =
            columns.iter().map(|c| table.labels(c).unwrap_or_default().into_iter().take(drawn).collect()).collect();
        let rows =
            (0..drawn).map(|r| text.iter().map(|col| col.get(r).cloned().unwrap_or_default()).collect()).collect();
        Self { name: name.to_string(), columns, rows, total: table.height() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kitchen_dataframe::ColumnData;

    /// An answer shows its columns and its first rows as text (the query itself is the
    /// runtime's: kitchen-scripts `languages::sql`).
    #[test]
    fn an_answer_shows_its_columns_and_first_rows() {
        let t = Table::from_columns(vec![
            ("label", ColumnData::Text(vec!["a".into(), "b".into()])),
            ("n", ColumnData::F64(vec![2.0, 1.0])),
        ])
        .unwrap();
        let p = Preview::of("q1", &t);
        assert_eq!((p.name.as_str(), p.total), ("q1", 2));
        assert_eq!(p.columns, ["label", "n"]);
        assert_eq!(p.rows, [["a", "2.0"], ["b", "1.0"]]);
    }
}
