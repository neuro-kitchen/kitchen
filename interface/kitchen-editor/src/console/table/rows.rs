//! The rows shown, as the variables a table step runs on: `df` (Python, Rust) and `t` (SQL), the
//! same table. They are made from the app's rows the first time a cell asks, off the UI thread,
//! and written as columns anew for each run.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use kitchen_scripts::{ColumnFile, Variable, Variables};

use super::Rows;
use crate::table_variables::TableVariables;

/// The names the rows go by.
pub(super) const NAMES: [&str; 2] = ["df", "t"];

pub(super) struct ShownRows {
    rows: Mutex<Option<Rows>>,
    made: OnceLock<Result<TableVariables, String>>,
    /// Where its columns are written.
    dir: PathBuf,
}

impl ShownRows {
    pub(super) fn new(rows: Rows, dir: PathBuf) -> Self {
        Self { rows: Mutex::new(Some(rows)), made: OnceLock::new(), dir }
    }

    fn get(&self) -> Result<&TableVariables, String> {
        self.made
            .get_or_init(|| {
                let rows = self.rows.lock().unwrap_or_else(|e| e.into_inner()).take().ok_or("the rows were taken")?;
                let table = Arc::new(rows()?);
                // The rows as columns anew each run (a column written once is not written again)
                let _ = std::fs::remove_dir_all(&self.dir);
                let version = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
                    .to_string();
                let tables = NAMES.iter().map(|n| (n.to_string(), table.clone(), version.clone())).collect();
                Ok(TableVariables::new(&self.dir, tables))
            })
            .as_ref()
            .map_err(Clone::clone)
    }
}

impl Variables for ShownRows {
    fn list(&self) -> Vec<Variable> {
        self.get().map(|v| v.list()).unwrap_or_default()
    }

    fn column(&self, variable: &str, column: &str) -> Result<ColumnFile, String> {
        self.get()?.column(variable, column)
    }

    fn table(&self, variable: &str) -> Option<Arc<kitchen_dataframe::Table>> {
        self.get().ok()?.table(variable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kitchen_dataframe::{ColumnData, Table};

    /// The rows are made once, when first asked, and go by `df` and `t`; rows that fail say why.
    #[test]
    fn the_rows_are_made_once_and_go_by_df_and_t() {
        let dir = std::env::temp_dir().join(format!("kitchen-shown-rows-{}", std::process::id()));
        let rows: Rows =
            Box::new(|| Table::from_columns(vec![("x", ColumnData::F64(vec![1.0, 2.0]))]).map_err(|e| e.to_string()));
        let v = ShownRows::new(rows, dir.clone());
        let names: Vec<String> = v.list().into_iter().map(|v| v.name).collect();
        assert_eq!(names, ["df", "t"]);
        assert_eq!(v.table("t").unwrap().height(), 2);
        let failed = ShownRows::new(Box::new(|| Err("no table".into())), dir.clone());
        assert!(failed.list().is_empty());
        assert_eq!(failed.column("df", "x").unwrap_err(), "no table");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
