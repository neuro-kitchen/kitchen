//! SQL cells, as the Console draws them: the query runs in the runtime (kitchen-scripts
//! `languages::sql`, over the app's tables where they are); here is only its answer as rows to
//! show (plan 66 row 2: the editor draws, the runtime runs).

use std::sync::Arc;
use std::time::Duration;

pub(super) use kitchen_scripts::languages::sql::{HAS_SQL, Table, write};
use kitchen_scripts::Variables;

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
    fn of(name: &str, table: &Table) -> Self {
        let columns = table.names();
        let drawn = table.height().min(DRAWN_ROWS);
        let text: Vec<Vec<String>> =
            columns.iter().map(|c| table.labels(c).unwrap_or_default().into_iter().take(drawn).collect()).collect();
        let rows =
            (0..drawn).map(|r| text.iter().map(|col| col.get(r).cloned().unwrap_or_default()).collect()).collect();
        Self { name: name.to_string(), columns, rows, total: table.height() }
    }
}

/// Runs `code` in the runtime over `variables` and the `kept` results; the answer is `name`.
/// Off the UI thread.
pub(super) fn run(
    code: &str,
    name: &str,
    variables: &dyn Variables,
    kept: &[(String, Arc<Table>)],
) -> Result<(Arc<Table>, Preview, Duration), String> {
    let (out, took) = kitchen_scripts::languages::sql::run(code, variables, kept)?;
    let preview = Preview::of(name, &out);
    Ok((Arc::new(out), preview, took))
}

#[cfg(all(test, feature = "sql", not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::TableVariables;
    use kitchen_dataframe::ColumnData;

    #[test]
    fn a_query_reads_the_tables_it_names_and_earlier_results() {
        let dir = std::env::temp_dir().join(format!("kitchen-console-sql-{}", std::process::id()));
        let t = Arc::new(
            Table::from_columns(vec![
                ("unit", ColumnData::F64(vec![1.0, 2.0, 1.0])),
                ("label", ColumnData::Text(vec!["a".into(), "b".into(), "a".into()])),
            ])
            .unwrap(),
        );
        let v = TableVariables::new(&dir, vec![("spikes.parquet".into(), t, "1".into())]);
        let q = "SELECT label, count(*) AS n FROM spikes GROUP BY label ORDER BY label";
        let (out, preview, _) = run(q, "q1", &v, &[]).unwrap();
        assert_eq!(preview.columns, ["label", "n"]);
        assert_eq!(preview.rows, [["a", "2"], ["b", "1"]]);
        let (_, again, _) = run("SELECT sum(n) AS all_rows FROM q1", "q2", &v, &[("q1".into(), out)]).unwrap();
        assert_eq!(again.rows, [["3"]]);
        assert!(run("SELECT nope FROM spikes", "q3", &v, &[]).is_err());
        // In memory: no column file was written for the query
        assert!(!dir.exists() || std::fs::read_dir(&dir).map(|mut d| d.next().is_none()).unwrap_or(true));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
