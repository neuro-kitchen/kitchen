//! SQL: a query over the app's tables, each there by its name (`SELECT … FROM cells`), and over
//! earlier results (`q1`, `q2`…), run by an SQL program found on this machine, as Python runs in
//! `python3`: no SQL engine is built into kitchen-scripts (the user, 2026-12-09).
//!
//! The engines it drives ([`engines`]): DuckDB (`duckdb`) and DataFusion's (`datafusion-cli`),
//! `$KITCHEN_SQL` first. The tables a query names go to it as Parquet files, and its answer comes
//! back as one ([`run`]); [`can_run`] says which program is missing and where to get one.

pub(crate) mod console;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kitchen_dataframe::ColumnData;
pub use kitchen_dataframe::Table;

use super::servers::{Install, Tool, find};
use crate::console::{ColumnFile, Variables};

/// The SQL programs this plugin drives, in the order they are looked for.
pub fn engines() -> Vec<Tool> {
    vec![
        Tool { name: "duckdb", server_args: None, install: Install::Page("https://duckdb.org/docs/installation/") },
        Tool {
            name: "datafusion-cli",
            server_args: None,
            install: Install::Page("https://datafusion.apache.org/user-guide/cli/installation.html"),
        },
    ]
}

/// An SQL program: which one (its dialect for loading tables), and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Engine {
    pub kind: EngineKind,
    pub program: PathBuf,
}

/// Which engine a program is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineKind {
    DuckDb,
    DataFusion,
}

impl EngineKind {
    fn of(program: &Path) -> Self {
        let stem = program.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        if stem.contains("datafusion") { EngineKind::DataFusion } else { EngineKind::DuckDb }
    }

    /// The script that loads `tables` (name, Parquet file) and writes the answer of `query` to `out`.
    fn script(self, tables: &[(String, PathBuf)], query: &str, out: &Path) -> String {
        let quoted = |p: &Path| p.display().to_string().replace('\'', "''");
        let mut s = String::new();
        for (name, file) in tables {
            s.push_str(&match self {
                EngineKind::DuckDb => {
                    format!("CREATE VIEW \"{name}\" AS SELECT * FROM read_parquet('{}');\n", quoted(file))
                }
                EngineKind::DataFusion => {
                    format!("CREATE EXTERNAL TABLE \"{name}\" STORED AS PARQUET LOCATION '{}';\n", quoted(file))
                }
            });
        }
        let query = query.trim().trim_end_matches(';');
        s.push_str(&match self {
            EngineKind::DuckDb => format!("COPY ({query}) TO '{}' (FORMAT PARQUET);\n", quoted(out)),
            EngineKind::DataFusion => format!("COPY ({query}) TO '{}' STORED AS PARQUET;\n", quoted(out)),
        });
        s
    }

    /// The command that runs `script` (a file).
    fn command(self, program: &Path, script: &Path) -> Command {
        let mut c = Command::new(program);
        match self {
            EngineKind::DuckDb => c.arg(":memory:").arg("-c").arg(format!(".read '{}'", script.display())),
            EngineKind::DataFusion => c.arg("--quiet").arg("-f").arg(script),
        };
        c
    }
}

/// The SQL program to use: `$KITCHEN_SQL`, else the first of [`engines`] found.
pub fn engine() -> Option<Engine> {
    let chosen = std::env::var_os("KITCHEN_SQL").map(PathBuf::from).filter(|p| p.is_file());
    let program = chosen.or_else(|| engines().iter().find_map(|t| find(t.name)))?;
    Some(Engine { kind: EngineKind::of(&program), program })
}

/// Whether a query can run here; else what is missing and where to get it.
pub fn can_run() -> Result<Engine, String> {
    if cfg!(target_arch = "wasm32") {
        return Err("SQL runs where programs run: the desktop app or a server".into());
    }
    engine().ok_or_else(|| {
        let names: Vec<String> = engines()
            .iter()
            .map(|t| match &t.install {
                Install::Page(url) => format!("{} ({url})", t.name),
                _ => t.name.to_string(),
            })
            .collect();
        format!("SQL needs an SQL program: install {}, or set $KITCHEN_SQL", names.join(" or "))
    })
}

/// Runs `code` over the tables it names in `variables` and the `kept` results, by the SQL
/// program found, its files in `dir`: the answer and how long the program took. Blocking.
pub fn run(
    code: &str,
    variables: &dyn Variables,
    kept: &[(String, Arc<Table>)],
    dir: &Path,
) -> Result<(Table, Duration), String> {
    let engine = can_run()?;
    let call = dir.join(format!("sql-{}", std::process::id()));
    std::fs::create_dir_all(&call).map_err(|e| format!("{}: {e}", call.display()))?;
    let done = run_in(&engine, code, variables, kept, &call);
    let _ = std::fs::remove_dir_all(&call);
    done
}

fn run_in(
    engine: &Engine,
    code: &str,
    variables: &dyn Variables,
    kept: &[(String, Arc<Table>)],
    call: &Path,
) -> Result<(Table, Duration), String> {
    let named = words(code);
    let mut files = Vec::new();
    let mut put = |name: &str, table: &Table| -> Result<(), String> {
        let file = call.join(format!("{name}.parquet"));
        let bytes = kitchen_dataframe::parquet::to_parquet(table, Default::default()).map_err(|e| e.to_string())?;
        std::fs::write(&file, bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        files.push((name.to_string(), file));
        Ok(())
    };
    for (n, t) in kept.iter().filter(|(n, _)| named.contains(n)) {
        put(n, t)?;
    }
    for v in variables.list().into_iter().filter(|v| named.contains(&v.name)) {
        // In memory when the app holds it there; else from its column files
        match variables.table(&v.name) {
            Some(t) => put(&v.name, &t)?,
            None => {
                let mut columns = Vec::new();
                for (c, numeric) in &v.columns {
                    columns.push((c.clone(), read_column(&variables.column(&v.name, c)?, *numeric)?));
                }
                let t = Table::from_columns(columns.iter().map(|(c, d)| (c.as_str(), d.clone())).collect())
                    .map_err(|e| e.to_string())?;
                put(&v.name, &t)?;
            }
        }
    }
    let out = call.join("answer.parquet");
    let script = call.join("query.sql");
    std::fs::write(&script, engine.kind.script(&files, code, &out)).map_err(|e| e.to_string())?;
    let started = Instant::now();
    let ran = engine
        .kind
        .command(&engine.program, &script)
        .output()
        .map_err(|e| format!("{}: {e}", engine.program.display()))?;
    let took = started.elapsed();
    let said = format!("{}{}", String::from_utf8_lossy(&ran.stderr), String::from_utf8_lossy(&ran.stdout));
    if !ran.status.success() || !out.is_file() {
        let said = said.trim();
        return Err(if said.is_empty() {
            format!("{} exited with {}", engine.program.display(), ran.status)
        } else {
            said.to_string()
        });
    }
    let bytes = std::fs::read(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let table = kitchen_dataframe::parquet::from_parquet(bytes).map_err(|e| e.to_string())?;
    Ok((table, took))
}

/// Writes `table` to `file` as Arrow IPC (a result handed to the app).
pub fn write(table: &Table, file: &Path) -> Result<(), String> {
    let bytes = kitchen_dataframe::ipc::to_ipc(table).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(file.parent().unwrap_or(file)).map_err(|e| e.to_string())?;
    std::fs::write(file, bytes).map_err(|e| format!("{}: {e}", file.display()))
}

/// The words of `code` that could name a table.
fn words(code: &str) -> Vec<String> {
    code.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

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

#[cfg(test)]
mod tests {
    use super::*;

    /// The script each engine is given: its tables loaded from Parquet, the answer copied out.
    #[test]
    fn each_engine_loads_the_tables_and_copies_the_answer_out() {
        let tables = [("cells".to_string(), PathBuf::from("/d/cells.parquet"))];
        let duck = EngineKind::DuckDb.script(&tables, "SELECT * FROM cells;", Path::new("/d/a.parquet"));
        assert!(duck.contains("CREATE VIEW \"cells\" AS SELECT * FROM read_parquet('/d/cells.parquet');"), "{duck}");
        assert!(duck.ends_with("COPY (SELECT * FROM cells) TO '/d/a.parquet' (FORMAT PARQUET);\n"), "{duck}");
        let df = EngineKind::DataFusion.script(&tables, "SELECT 1", Path::new("/d/a.parquet"));
        assert!(df.contains("CREATE EXTERNAL TABLE \"cells\" STORED AS PARQUET LOCATION '/d/cells.parquet';"), "{df}");
        assert_eq!(EngineKind::of(Path::new("/usr/bin/datafusion-cli")), EngineKind::DataFusion);
        assert_eq!(EngineKind::of(Path::new("duckdb")), EngineKind::DuckDb);
    }

    /// With a program found, a query reads the tables it names and an earlier result (run where
    /// DuckDB or datafusion-cli is installed; else it says what to install).
    #[test]
    fn a_query_reads_the_tables_it_names_and_earlier_results() {
        let dir = std::env::temp_dir().join(format!("kitchen-sql-{}", std::process::id()));
        let t = Arc::new(
            Table::from_columns(vec![
                ("unit", ColumnData::F64(vec![1.0, 2.0, 1.0])),
                ("label", ColumnData::Text(vec!["a".into(), "b".into(), "a".into()])),
            ])
            .unwrap(),
        );
        let v = InMemory(vec![("spikes".into(), t)]);
        let q = "SELECT label, count(*) AS n FROM spikes GROUP BY label ORDER BY label";
        match can_run() {
            Err(why) => assert!(why.contains("install"), "{why}"),
            Ok(_) => {
                let (out, _) = run(q, &v, &[], &dir).unwrap();
                assert_eq!(out.names(), ["label", "n"]);
                assert_eq!(out.height(), 2);
                let (again, _) =
                    run("SELECT sum(n) AS all_rows FROM q1", &v, &[("q1".into(), Arc::new(out))], &dir).unwrap();
                // Numbers come back as f64 (this table's one number type): the count of 3 is 3.0
                let all: Vec<f64> = again.labels("all_rows").unwrap().iter().map(|l| l.parse().unwrap()).collect();
                assert_eq!(all, [3.0]);
                assert!(run("SELECT nope FROM spikes", &v, &[], &dir).is_err());
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Tables held in memory, as an app holding them would give them.
    struct InMemory(Vec<(String, Arc<Table>)>);

    impl Variables for InMemory {
        fn list(&self) -> Vec<crate::console::Variable> {
            self.0
                .iter()
                .map(|(n, t)| crate::console::Variable {
                    name: n.clone(),
                    title: n.clone(),
                    rows: t.height(),
                    version: "1".into(),
                    columns: Vec::new(),
                })
                .collect()
        }
        fn column(&self, _: &str, _: &str) -> Result<ColumnFile, String> {
            Err("in memory".into())
        }
        fn table(&self, variable: &str) -> Option<Arc<Table>> {
            self.0.iter().find(|(n, _)| n == variable).map(|(_, t)| t.clone())
        }
    }
}
