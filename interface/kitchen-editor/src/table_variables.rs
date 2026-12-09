//! The Console's tables from an app's kitchen-dataframe tables: each table there by name
//! (`cells`, `units`), its columns written as Arrow files in the project's `.<app>/variables/`
//! when code first uses them (read-only, mapped by the code, never the data's own file). garnish
//! keeps its own (large files mapped where they are); lucem and dsp-kitchen use this one.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gpui_kit::App;
use kitchen_dataframe::Table;
use kitchen_scripts::{ColumnFile, Sent, Variable, Variables};

use crate::console::ConsoleHost;

/// One column written at a time (two cells asking for the same one write it once).
static WRITING: Mutex<()> = Mutex::new(());

struct Entry {
    variable: Variable,
    table: Arc<Table>,
    folder: PathBuf,
}

/// Tables the Console can name.
pub struct TableVariables {
    tables: Vec<Entry>,
}

impl TableVariables {
    /// `tables` as (title, table, version: another version is written anew) under `dir`
    /// (`ProjectLayout::variables_dir`). Names come from the titles, made unique.
    pub fn new(dir: &Path, tables: Vec<(String, Arc<Table>, String)>) -> Self {
        let mut out: Vec<Entry> = Vec::new();
        for (title, table, version) in tables {
            let base = Variable::name_for(&title);
            let taken = |n: &str| out.iter().any(|e| e.variable.name == n);
            let name = if taken(&base) {
                (2..).map(|i| format!("{base}_{i}")).find(|n| !taken(n)).unwrap_or(base)
            } else {
                base
            };
            let columns = table
                .names()
                .into_iter()
                .map(|c| {
                    let n = table.is_numeric(&c);
                    (c, n)
                })
                .collect();
            let folder = dir.join(format!("{name}-{}", short_hash(&version)));
            let variable = Variable { name, title, rows: table.height(), version, columns };
            out.push(Entry { variable, table, folder });
        }
        Self { tables: out }
    }
}

/// A short, stable name for `text` (a folder per version of a table).
fn short_hash(text: &str) -> String {
    // FNV-1a: stable across runs (std's hasher is not)
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

impl Variables for TableVariables {
    fn list(&self) -> Vec<Variable> {
        self.tables.iter().map(|t| t.variable.clone()).collect()
    }

    fn column(&self, variable: &str, column: &str) -> Result<ColumnFile, String> {
        let t =
            self.tables.iter().find(|t| t.variable.name == variable).ok_or_else(|| format!("no table {variable}"))?;
        let at = t
            .variable
            .columns
            .iter()
            .position(|c| c.0 == column)
            .ok_or_else(|| format!("{variable} has no column {column}"))?;
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        std::fs::create_dir_all(&t.folder).map_err(|e| format!("{}: {e}", t.folder.display()))?;
        let f = t.table.column_file(column, &t.folder.join(format!("{at}.arrow"))).map_err(|e| e.to_string())?;
        Ok(ColumnFile { file: f.file, values: f.values, offsets: f.offsets })
    }

    fn table(&self, variable: &str) -> Option<Arc<Table>> {
        self.tables.iter().find(|t| t.variable.name == variable).map(|t| t.table.clone())
    }
}

/// A [`ConsoleHost`] from three functions: the tables now, a click on one, tables handed over.
pub struct TablesHost {
    /// The variables folder now (the open project's `.<app>/variables/`).
    pub dir: Rc<dyn Fn(&App) -> PathBuf>,
    /// The app's tables now: (title, table, version).
    pub tables: Rc<dyn Fn(&App) -> Vec<(String, Arc<Table>, String)>>,
    /// A person clicked table `name` (by its title): show it.
    pub open: Rc<dyn Fn(&str, &mut App)>,
    /// Code handed tables over (`send(table, "name")`): the app keeps them.
    pub sent: Rc<dyn Fn(Vec<Sent>, &mut App)>,
}

impl ConsoleHost for TablesHost {
    fn variables(&self, cx: &App) -> Box<dyn Variables> {
        Box::new(TableVariables::new(&(self.dir)(cx), (self.tables)(cx)))
    }

    fn open(&self, name: &str, cx: &mut App) {
        // The name in code back to the title the app knows
        let title = (self.tables)(cx)
            .into_iter()
            .map(|(t, ..)| t)
            .find(|t| Variable::name_for(t) == name)
            .unwrap_or_else(|| name.to_string());
        (self.open)(&title, cx);
    }

    fn sent(&self, tables: Vec<Sent>, cx: &mut App) {
        (self.sent)(tables, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_named_and_their_columns_written_on_first_use() {
        let dir = std::env::temp_dir().join(format!("kitchen-table-variables-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        use kitchen_dataframe::ColumnData;
        let t = Arc::new(
            Table::from_columns(vec![
                ("area", ColumnData::OptF64(vec![Some(1.0), None, Some(3.0)])),
                ("class", ColumnData::Text(vec!["a".into(), "b".into(), "c".into()])),
            ])
            .unwrap(),
        );
        let v = TableVariables::new(
            &dir,
            vec![("cells.csv".into(), t.clone(), "1".into()), ("cells".into(), t, "1".into())],
        );
        let names: Vec<String> = v.list().into_iter().map(|x| x.name).collect();
        assert_eq!(names, ["cells", "cells_2"]);
        assert_eq!(v.list()[0].columns, [("area".to_string(), true), ("class".to_string(), false)]);
        let f = v.column("cells", "area").unwrap();
        assert!(f.file.is_file() && f.offsets.is_none());
        assert!(v.column("cells", "class").unwrap().offsets.is_some());
        assert!(v.column("cells", "nope").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
