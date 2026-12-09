//! SQL cells: DataFusion over the app's tables, each there by its name (`SELECT … FROM cells`),
//! and over the earlier results (`q1`, `q2`…). A table is read from the column files the app
//! writes for Python and Rust (only the tables the query names), so every app's tables work.
//! Feature `sql`, native builds only; elsewhere a SQL cell says so.

use std::sync::Arc;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

#[cfg(not(target_arch = "wasm32"))]
use kitchen_dataframe::ColumnData;
/// A result kept for later cells.
#[cfg(not(target_arch = "wasm32"))]
pub(super) use kitchen_dataframe::Table;
#[cfg(not(target_arch = "wasm32"))]
use kitchen_scripts::ColumnFile;
use kitchen_scripts::Variables;

/// A page keeps no results: SQL cells run in the desktop app.
#[cfg(target_arch = "wasm32")]
pub(super) struct Table;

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

#[cfg(not(target_arch = "wasm32"))]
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

/// Whether this build runs SQL cells.
pub(super) const HAS_SQL: bool = cfg!(all(feature = "sql", not(target_arch = "wasm32")));

/// A page has no SQL cells.
#[cfg(target_arch = "wasm32")]
pub(super) fn run(
    _: &str,
    _: &str,
    _: &dyn Variables,
    _: &[(String, Arc<Table>)],
) -> Result<(Arc<Table>, Preview, Duration), String> {
    Err("SQL cells run in the desktop app".into())
}

/// A page writes no files.
#[cfg(target_arch = "wasm32")]
pub(super) fn write(_: &Table, _: &std::path::Path) -> Result<(), String> {
    Err("SQL cells run in the desktop app".into())
}

/// Writes `table` to `file` as Arrow IPC (the file handed to the app).
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn write(table: &Table, file: &std::path::Path) -> Result<(), String> {
    let bytes = kitchen_dataframe::ipc::to_ipc(table).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(file.parent().unwrap_or(file)).map_err(|e| e.to_string())?;
    std::fs::write(file, bytes).map_err(|e| format!("{}: {e}", file.display()))
}

#[cfg(not(target_arch = "wasm32"))]
/// Runs `code` over the tables it names in `variables` and the `kept` results; the result is
/// `name`. Off the UI thread: it reads the column files.
pub(super) fn run(
    code: &str,
    name: &str,
    variables: &dyn Variables,
    kept: &[(String, Arc<Table>)],
) -> Result<(Arc<Table>, Preview, Duration), String> {
    if !HAS_SQL {
        return Err("This build has no SQL cells (kitchen-editor feature `sql`)".into());
    }
    let named = words(code);
    let mut tables: Vec<(String, Table)> =
        kept.iter().filter(|(n, _)| named.contains(n)).map(|(n, t)| (n.clone(), (**t).clone())).collect();
    for v in variables.list().into_iter().filter(|v| named.contains(&v.name)) {
        let mut columns = Vec::new();
        for (c, numeric) in &v.columns {
            let file = variables.column(&v.name, c)?;
            columns.push((c.clone(), read_column(&file, *numeric)?));
        }
        let t = Table::from_columns(columns.iter().map(|(c, d)| (c.as_str(), d.clone())).collect())
            .map_err(|e| e.to_string())?;
        tables.push((v.name.clone(), t));
    }
    let started = Instant::now();
    let out = kitchen_dataframe::sql_query(&tables, code).map_err(|e| e.to_string())?;
    let took = started.elapsed();
    let preview = Preview::of(name, &out);
    Ok((Arc::new(out), preview, took))
}

/// The words of `code` that could name a table.
#[cfg(not(target_arch = "wasm32"))]
fn words(code: &str) -> Vec<String> {
    code.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

#[cfg(not(target_arch = "wasm32"))]
/// A column from its file: little-endian `f64` (NaN: missing), or UTF-8 with `i64` offsets.
fn read_column(f: &ColumnFile, numeric: bool) -> Result<ColumnData, String> {
    let bytes = std::fs::read(&f.file).map_err(|e| format!("{}: {e}", f.file.display()))?;
    let part =
        |(start, len): (u64, u64)| bytes.get(start as usize..(start + len) as usize).ok_or("a column file is short");
    let values = part(f.values)?;
    match (numeric, f.offsets) {
        (true, _) | (_, None) => Ok(ColumnData::OptF64(
            values
                .chunks_exact(8)
                .map(|b| f64::from_le_bytes(b.try_into().unwrap_or_default()))
                .map(|v| (!v.is_nan()).then_some(v))
                .collect(),
        )),
        (false, Some(o)) => {
            let offsets: Vec<usize> = part(o)?
                .chunks_exact(8)
                .map(|b| i64::from_le_bytes(b.try_into().unwrap_or_default()) as usize)
                .collect();
            Ok(ColumnData::Text(
                offsets
                    .windows(2)
                    .map(|w| String::from_utf8_lossy(values.get(w[0]..w[1]).unwrap_or_default()).into_owned())
                    .collect(),
            ))
        }
    }
}

#[cfg(all(test, feature = "sql"))]
mod tests {
    use super::*;
    use crate::TableVariables;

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
        let _ = std::fs::remove_dir_all(&dir);
    }
}
