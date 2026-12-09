//! SQL: DataFusion over the app's tables, each there by its name (`SELECT … FROM cells`), and over
//! earlier results (`q1`, `q2`…). A table the app holds in memory ([`Variables::table`]) is
//! queried as it is; any other is read from the column files the app writes for Python and Rust
//! (only the tables the query names). Feature `sql`, native builds; elsewhere a query says so.
//! (Moved from kitchen-editor's Console, plan 66 row 2: the editor draws, the runtime runs.)

use std::sync::Arc;
use std::time::Duration;

pub use kitchen_dataframe::Table;

use crate::console::Variables;

/// Whether this build runs SQL.
pub const HAS_SQL: bool = cfg!(all(feature = "sql", not(target_arch = "wasm32")));

/// Why a build without SQL can't run a query.
const NO_SQL: &str = "SQL runs in the desktop app (kitchen-scripts feature `sql`)";

/// Runs `code` over the tables it names in `variables` and the `kept` results: the answer and
/// how long the query took. Blocking: it may read column files.
pub fn run(code: &str, variables: &dyn Variables, kept: &[(String, Arc<Table>)]) -> Result<(Table, Duration), String> {
    if !HAS_SQL {
        return Err(NO_SQL.into());
    }
    native::run(code, variables, kept)
}

/// Writes `table` to `file` as Arrow IPC (a result handed to the app).
pub fn write(table: &Table, file: &std::path::Path) -> Result<(), String> {
    let bytes = kitchen_dataframe::ipc::to_ipc(table).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(file.parent().unwrap_or(file)).map_err(|e| e.to_string())?;
    std::fs::write(file, bytes).map_err(|e| format!("{}: {e}", file.display()))
}

#[cfg(target_arch = "wasm32")]
mod native {
    use super::*;

    pub(super) fn run(_: &str, _: &dyn Variables, _: &[(String, Arc<Table>)]) -> Result<(Table, Duration), String> {
        Err(NO_SQL.into())
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::time::Instant;

    use kitchen_dataframe::ColumnData;

    use super::*;
    use crate::console::ColumnFile;

    pub(super) fn run(
        code: &str,
        variables: &dyn Variables,
        kept: &[(String, Arc<Table>)],
    ) -> Result<(Table, Duration), String> {
        let named = words(code);
        let mut tables: Vec<(String, Table)> =
            kept.iter().filter(|(n, _)| named.contains(n)).map(|(n, t)| (n.clone(), (**t).clone())).collect();
        for v in variables.list().into_iter().filter(|v| named.contains(&v.name)) {
            // In memory when the app holds it there; else from its column files
            if let Some(t) = variables.table(&v.name) {
                tables.push((v.name.clone(), (*t).clone()));
                continue;
            }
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
        Ok((out, started.elapsed()))
    }

    /// The words of `code` that could name a table.
    fn words(code: &str) -> Vec<String> {
        code.split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// A column from its file: little-endian `f64` (NaN: missing), or UTF-8 with `i64` offsets.
    fn read_column(f: &ColumnFile, numeric: bool) -> Result<ColumnData, String> {
        let bytes = std::fs::read(&f.file).map_err(|e| format!("{}: {e}", f.file.display()))?;
        let part = |(start, len): (u64, u64)| {
            bytes.get(start as usize..(start + len) as usize).ok_or("a column file is short")
        };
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
}

#[cfg(all(test, feature = "sql", not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::console::{ColumnFile, Variable};
    use kitchen_dataframe::ColumnData;

    /// Tables held in memory, as an app gives them.
    struct InMemory(Vec<(String, Arc<Table>)>);

    impl Variables for InMemory {
        fn list(&self) -> Vec<Variable> {
            self.0
                .iter()
                .map(|(n, t)| Variable {
                    name: n.clone(),
                    title: n.clone(),
                    rows: t.height(),
                    version: "1".into(),
                    columns: t.names().into_iter().map(|c| (c.clone(), t.is_numeric(&c))).collect(),
                })
                .collect()
        }
        fn column(&self, _: &str, _: &str) -> Result<ColumnFile, String> {
            Err("in memory: no column files".into())
        }
        fn table(&self, name: &str) -> Option<Arc<Table>> {
            self.0.iter().find(|(n, _)| n == name).map(|(_, t)| t.clone())
        }
    }

    #[test]
    fn a_query_reads_the_tables_it_names_in_place_and_earlier_results() {
        let t = Arc::new(
            Table::from_columns(vec![
                ("unit", ColumnData::F64(vec![1.0, 2.0, 1.0])),
                ("label", ColumnData::Text(vec!["a".into(), "b".into(), "a".into()])),
            ])
            .unwrap(),
        );
        let v = InMemory(vec![("spikes".into(), t)]);
        let (out, _) =
            run("SELECT label, count(*) AS n FROM spikes GROUP BY label ORDER BY label", &v, &[]).unwrap();
        assert_eq!(out.names(), ["label", "n"]);
        assert_eq!(out.labels("n").unwrap(), ["2", "1"]);
        let (again, _) = run("SELECT sum(n) AS all_rows FROM q1", &v, &[("q1".into(), Arc::new(out))]).unwrap();
        assert_eq!(again.labels("all_rows").unwrap(), ["3"]);
        assert!(run("SELECT nope FROM spikes", &v, &[]).is_err());
    }
}
