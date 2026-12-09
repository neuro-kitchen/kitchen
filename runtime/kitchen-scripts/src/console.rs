//! The Console: code tried on the app's tables, which are there by name (`sepal`).
//!
//! - **Python** (`languages/python/console.rs`): one process kept alive (`kitchen_console.py`),
//!   so what a cell makes stays. A column is mapped from its file when first used.
//! - **Rust** (`languages/rust/console.rs`): a cell is a program compiled with `rustc` (once per
//!   text); `send(&table, "name")` hands a table to the app, as in Python.
//! - **SQL** (`languages/sql`): a query over the tables where they are.
//!
//! The app gives the tables ([`Variables`]) and writes a column's file when a cell first asks for it.

use std::io::{BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use kitchen_engine::op::Language;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::worker::Tools;

/// A table the code can name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variable {
    /// Its name in code (`sepal`).
    pub name: String,
    /// Its name for people (`sepal.csv`).
    pub title: String,
    /// Its rows.
    pub rows: usize,
    /// Which data it is: another one is read anew.
    pub version: String,
    /// Its columns, and whether each holds numbers (else text).
    pub columns: Vec<(String, bool)>,
}

impl Variable {
    /// `title` as a name code can use: `my-data.csv` is `my_data`.
    pub fn name_for(title: &str) -> String {
        let stem = title.rsplit_once('.').map(|(s, _)| s).filter(|s| !s.is_empty()).unwrap_or(title);
        let mut name: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        // A keyword of either language is not a name
        const KEYWORDS: &str = " False None True and as assert async await break class const continue crate def del dyn elif else enum except extern false finally fn for from global if impl import in is lambda let loop match mod move mut nonlocal not or pass pub raise ref return self Self static struct super trait true try type unsafe use where while with yield abstract become box do final macro override priv typeof unsized virtual gen send print ";
        if name.is_empty() || name.chars().all(|c| c == '_') {
            name = "table".into();
        }
        if name.starts_with(|c: char| c.is_ascii_digit()) || KEYWORDS.contains(&format!(" {name} ")) {
            name.insert_str(0, "t_");
        }
        name
    }
}

/// Where a column is, in an Arrow file: little-endian `f64` numbers (NaN: missing), or UTF-8 text
/// with `i64` offsets (rows + 1 of them). Each place is a start and a length, in bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ColumnFile {
    /// The file.
    pub file: PathBuf,
    /// The numbers, or the text.
    pub values: (u64, u64),
    /// Where each text starts; none for numbers.
    pub offsets: Option<(u64, u64)>,
}

impl ColumnFile {
    /// As the Rust harness reads it: column `name` of `table`, one line.
    pub fn line(&self, table: &str, name: &str) -> String {
        let (kind, (o0, o1)) = match self.offsets {
            None => ("number", (0, 0)),
            Some(o) => ("text", o),
        };
        let (v0, v1) = self.values;
        format!(
            "column\t{table}\t{kind}\t{v0}\t{v1}\t{o0}\t{o1}\t{}\t{}\n",
            self.file.display(),
            name.replace(['\t', '\n', '\r'], " ")
        )
    }

    /// As the Python worker reads it.
    pub fn json(&self, name: &str) -> Value {
        let kind = if self.offsets.is_some() { "text" } else { "number" };
        json!({ "name": name, "kind": kind, "file": self.file, "values": self.values, "offsets": self.offsets })
    }
}

/// The app's tables.
pub trait Variables: Send {
    /// Every table, as it is now.
    fn list(&self) -> Vec<Variable>;
    /// The file of a column, written now if it is not there yet (blocking).
    fn column(&self, variable: &str, column: &str) -> Result<ColumnFile, String>;
    /// The table in memory, when the app holds it there: SQL queries it as it is, without its
    /// column files. None (the default): the column files are read.
    fn table(&self, _variable: &str) -> Option<std::sync::Arc<kitchen_dataframe::Table>> {
        None
    }
}

/// Something the code made and kept.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Made {
    /// Its name.
    pub name: String,
    /// Its type (`DataFrame`).
    #[serde(rename = "type")]
    pub ty: String,
    /// Its size, or a short value.
    pub shape: String,
}

/// A table the code handed to the app (`send(table, "name")`): a file of the Console's (Arrow or
/// CSV). The app moves it to keep it: the Console removes the ones left for a week.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Sent {
    /// Its name.
    pub name: String,
    /// The file.
    pub file: PathBuf,
}

/// What a cell did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CellOutput {
    /// Whether it ran to its end.
    pub ok: bool,
    /// What it printed, and its last value.
    pub text: String,
    /// Its error.
    pub error: Option<String>,
    /// What Python holds now (none after a Rust cell: Python's is unchanged).
    pub made: Option<Vec<Made>>,
    /// Tables handed to the app.
    pub sent: Vec<Sent>,
    /// A query's answer (an SQL cell), for its preview.
    pub answer: Option<Answer>,
}

/// A query's answer, as the cell that made it holds it. Two are equal when they are the same.
#[derive(Clone, Debug)]
pub struct Answer {
    /// Its name in later cells (`q1`).
    pub name: String,
    pub table: Arc<kitchen_dataframe::Table>,
}

impl PartialEq for Answer {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && Arc::ptr_eq(&self.table, &other.table)
    }
}

impl CellOutput {
    pub(crate) fn failed(error: impl Into<String>) -> Self {
        Self { error: Some(error.into()), ..Self::default() }
    }
}

/// Stops the cell that runs (another thread may hold the [`Console`]).
#[derive(Clone, Default)]
pub struct Stop(Arc<Mutex<Held>>);

#[derive(Default)]
struct Held {
    child: Option<Child>,
    /// Stopped since the cell began: what it starts next is killed too.
    stopped: bool,
}

impl Held {
    fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Stop {
    /// Kills the running process. Python starts again with the next cell, empty.
    pub fn stop(&self) {
        let mut held = self.held();
        held.stopped = true;
        held.kill();
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A cell begins.
    pub(crate) fn begin(&self) {
        self.held().stopped = false;
    }

    pub(crate) fn hold(&self, child: Child) {
        let mut held = self.held();
        held.kill();
        held.child = Some(child);
        if held.stopped {
            held.kill();
        }
    }

    /// Runs `command` to its end, held meanwhile; `None` when it was stopped.
    pub(crate) fn output(&self, command: &mut Command) -> Result<Option<Output>, String> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{}: {e}", command.get_program().to_string_lossy()))?;
        let (mut out, mut err) = (child.stdout.take().ok_or("no stdout")?, child.stderr.take().ok_or("no stderr")?);
        self.hold(child);
        // Both read as they come, so neither fills up
        let errors = std::thread::spawn(move || {
            let mut v = Vec::new();
            let _ = err.read_to_end(&mut v);
            v
        });
        let mut stdout = Vec::new();
        let _ = out.read_to_end(&mut stdout);
        let stderr = errors.join().unwrap_or_default();
        let child = self.held().child.take();
        let Some(mut child) = child else { return Ok(None) };
        let status = child.wait().map_err(|e| e.to_string())?;
        Ok(Some(Output { status, stdout, stderr }))
    }
}

/// A Console over a project's folder.
pub struct Console {
    pub(crate) folder: PathBuf,
    /// Where cells are compiled and tables handed over.
    pub(crate) dir: PathBuf,
    pub(crate) python: Option<(ChildStdin, BufReader<ChildStdout>)>,
    pub(crate) python_child: Stop,
    pub(crate) rust_child: Stop,
    /// SQL answers, by name (`q1`…): later SQL cells name them.
    pub(crate) answers: Vec<(String, Arc<kitchen_dataframe::Table>)>,
    /// The languages whose program answered once (not checked again until Restart).
    checked: std::collections::BTreeSet<String>,
}

impl Console {
    /// A Console for the project in `folder` (its Python is the project's), its files in `dir`:
    /// those left there for a week are removed.
    pub fn new(folder: &Path, dir: &Path) -> Self {
        remove_old(dir, KEPT_FOR);
        Self {
            folder: folder.into(),
            dir: dir.into(),
            python: None,
            python_child: Stop::default(),
            rust_child: Stop::default(),
            answers: Vec::new(),
            checked: Default::default(),
        }
    }

    /// What stops a running Python cell, and a running Rust one.
    pub fn stops(&self) -> [Stop; 2] {
        [self.python_child.clone(), self.rust_child.clone()]
    }

    /// Runs a Python or Rust cell (blocking); [`Console::run_cell`] runs any language.
    pub fn run(&mut self, language: Language, code: &str, variables: &dyn Variables) -> CellOutput {
        let id = match language {
            Language::Python => "python",
            Language::Rust => "rust",
        };
        self.run_cell(id, code, variables)
    }

    /// Runs a cell of the language with plugin id `id` (`python`, `rust`, `sql`), blocking. Its
    /// program is checked first ([`Console::can_run`]): without it nothing is tried, and the cell
    /// says what is missing.
    pub fn run_cell(&mut self, id: &str, code: &str, variables: &dyn Variables) -> CellOutput {
        if let Err(e) = std::fs::create_dir_all(&self.dir) {
            return CellOutput::failed(format!("{}: {e}", self.dir.display()));
        }
        if !self.checked.contains(id) {
            if let Err(missing) = self.can_run(id) {
                return CellOutput::failed(missing);
            }
            self.checked.insert(id.to_string());
        }
        self.python_child.begin();
        self.rust_child.begin();
        let out = match id {
            "python" => self.run_python(code, variables),
            "rust" => self.run_rust(code, variables),
            "sql" => self.run_sql(code, variables),
            other => Err(format!("no language {other:?} runs cells here")),
        };
        out.unwrap_or_else(CellOutput::failed)
    }

    /// Whether cells of language `id` can run here (its program is found); else what is missing
    /// and how to get it. Blocking: it may start the program once (`--version`).
    pub fn can_run(&self, id: &str) -> Result<(), String> {
        let tools = Tools::for_project(&self.folder);
        let runs = |program: &Path| {
            Command::new(program).arg("--version").output().is_ok_and(|o| o.status.success())
        };
        match id {
            "python" if runs(&tools.python) => Ok(()),
            "python" => Err(format!(
                "Python cells need Python: {} does not run (set the Python program in Settings › Tools)",
                tools.python.display()
            )),
            "rust" if runs(&tools.rustc) => Ok(()),
            "rust" => Err(format!("Rust cells need rustc: {} does not run (https://rustup.rs)", tools.rustc.display())),
            "sql" => crate::languages::sql::can_run().map(|_| ()),
            other => Err(format!("no language {other:?} runs cells here")),
        }
    }

    /// Whether the project's Python has a data-frame library (pandas or polars): a table's rows
    /// as `df` need one; its columns (`t["name"]`) do not. Checked once (until Restart); `Err`
    /// says how to add one.
    pub fn has_frames(&mut self) -> Result<(), String> {
        const KEY: &str = "python:frames";
        if self.checked.contains(KEY) {
            return Ok(());
        }
        let python = Tools::for_project(&self.folder).python;
        let has = |module: &str| {
            Command::new(&python).args(["-c", &format!("import {module}")]).output().is_ok_and(|o| o.status.success())
        };
        if has("pandas") || has("polars") {
            self.checked.insert(KEY.to_string());
            return Ok(());
        }
        Err(format!(
            "The rows as `df` need pandas or polars in this Python ({}): `uv add polars` in the project, \
             or `{} -m pip install polars`. Columns work without: t[\"area\"].",
            python.display(),
            python.display()
        ))
    }

    /// Forgets what Python holds.
    pub fn reset(&mut self) {
        self.python = None;
        self.checked.clear();
        self.python_child.stop();
    }

}

impl Drop for Console {
    fn drop(&mut self) {
        self.python_child.stop();
        self.rust_child.stop();
    }
}

/// How long the Console's files stay: compiled cells, and tables no app took.
const KEPT_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Removes the Console's own files in `dir` written longer ago than `age`; nothing else there.
fn remove_old(dir: &Path, age: Duration) {
    // A browser page has no files of its own, and no std clock (`SystemTime::now` panics there)
    if cfg!(target_family = "wasm") {
        return;
    }
    let Some(before) = SystemTime::now().checked_sub(age) else { return };
    let remove = |dir: &Path, own: fn(&str) -> bool| {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let old = e.metadata().is_ok_and(|m| m.is_file() && m.modified().is_ok_and(|t| t < before));
            if old && own(&e.file_name().to_string_lossy()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    };
    // A cell's files are named by its hash
    remove(&dir.join("cells"), |n| {
        n.split('.').next().is_some_and(|k| k.len() == 16 && k.bytes().all(|b| b.is_ascii_hexdigit()))
    });
    remove(dir, |n| n.starts_with("sent-"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tools;

    struct Sepal(PathBuf);

    impl Variables for Sepal {
        fn list(&self) -> Vec<Variable> {
            vec![Variable {
                name: "sepal".into(),
                title: "sepal.csv".into(),
                rows: 2,
                version: "1".into(),
                columns: vec![("x".into(), true), ("n".into(), false)],
            }]
        }
        fn column(&self, _: &str, column: &str) -> Result<ColumnFile, String> {
            let write = |name: &str, bytes: Vec<u8>| {
                let p = self.0.join(name);
                std::fs::write(&p, bytes).unwrap();
                p
            };
            Ok(match column {
                "x" => ColumnFile {
                    file: write("x", [1.5f64, 2.5].iter().flat_map(|v| v.to_le_bytes()).collect()),
                    values: (0, 16),
                    offsets: None,
                },
                // The offsets, then the text
                _ => {
                    let mut bytes: Vec<u8> = [0i64, 1, 3].iter().flat_map(|v| v.to_le_bytes()).collect();
                    bytes.extend(b"abc");
                    ColumnFile { file: write("n", bytes), values: (24, 3), offsets: Some((0, 24)) }
                }
            })
        }
    }

    #[test]
    fn titles_become_names() {
        for (title, name) in [
            ("sepal.csv", "sepal"),
            ("my-data.csv", "my_data"),
            ("2024.csv", "t_2024"),
            ("class.csv", "t_class"),
            ("é.csv", "table"),
        ] {
            assert_eq!(Variable::name_for(title), name);
        }
    }

    /// Python when it is here (skipped otherwise): a table by name, what a cell makes kept, errors.
    #[test]
    fn python_cells_see_the_tables_and_keep_what_they_make() {
        let dir = std::env::temp_dir().join(format!("kitchen-console-py-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        if !Command::new(Tools::detect().python).arg("--version").output().is_ok_and(|o| o.status.success()) {
            return;
        }
        let mut c = Console::new(&dir, &dir.join("c"));
        let vars = Sepal(dir.clone());
        let out = c.run(Language::Python, "total = sum(sepal['x'])\ntotal", &vars);
        assert_eq!((out.ok, out.text.trim()), (true, "4.0"), "{out:?}");
        assert_eq!(out.made.unwrap()[0].name, "total");
        assert_eq!(c.run(Language::Python, "print(sepal['n'], total)", &vars).text.trim(), "['a', 'bc'] 4.0");
        assert!(c.run(Language::Python, "sepal['x'] = 1", &vars).error.unwrap().contains("read-only"));
        assert!(c.run(Language::Python, "sepal['x'][0] = 1", &vars).error.is_some());
        let sent = c.run(Language::Python, "send(sepal, 'again')", &vars).sent;
        assert!(std::fs::read_to_string(&sent[0].file).unwrap().contains("bc"));
        drop(c);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A cell's `input()`, and a program it starts, read nothing; the Console goes on.
    #[test]
    fn a_python_cell_cannot_take_the_apps_lines() {
        let dir = std::env::temp_dir().join(format!("kitchen-console-in-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        if !Command::new(Tools::detect().python).arg("--version").output().is_ok_and(|o| o.status.success()) {
            return;
        }
        let mut c = Console::new(&dir, &dir.join("c"));
        let vars = Sepal(dir.clone());
        assert!(c.run(Language::Python, "input('name? ')", &vars).error.unwrap().contains("EOFError"));
        let child = "import subprocess, sys\n\
            subprocess.run([sys.executable, '-c', 'import sys; print(len(sys.stdin.read()))'], capture_output=True, text=True).stdout";
        assert!(c.run(Language::Python, child, &vars).text.contains("'0"));
        assert_eq!(c.run(Language::Python, "sum(sepal['x'])", &vars).text.trim(), "4.0");
        drop(c);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_the_consoles_old_files_are_removed() {
        let dir = std::env::temp_dir().join(format!("kitchen-console-old-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("cells")).unwrap();
        for f in ["sent-1.csv", "mine.csv", "cells/0123456789abcdef", "cells/0123456789abcdef.rs", "cells/notes.txt"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        remove_old(&dir, KEPT_FOR);
        assert!(dir.join("sent-1.csv").is_file() && dir.join("cells/0123456789abcdef").is_file(), "new ones stay");
        std::thread::sleep(Duration::from_millis(50));
        remove_old(&dir, Duration::from_millis(10));
        assert!(!dir.join("sent-1.csv").exists() && !dir.join("cells/0123456789abcdef").exists());
        assert!(!dir.join("cells/0123456789abcdef.rs").exists());
        assert!(dir.join("mine.csv").is_file() && dir.join("cells/notes.txt").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Stop ends whatever the cell runs, and what it would start next (a compiler, then its program).
    #[cfg(unix)]
    #[test]
    fn stop_ends_the_step_that_runs_and_the_next() {
        let stop = Stop::default();
        stop.begin();
        let (s, t) = (stop.clone(), std::time::Instant::now());
        let h = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            s.stop();
        });
        assert!(stop.output(Command::new("sleep").arg("20")).unwrap().is_none());
        h.join().unwrap();
        assert!(stop.output(Command::new("sleep").arg("20")).unwrap().is_none(), "the next step");
        assert!(t.elapsed() < Duration::from_secs(10));
        stop.begin();
        assert!(stop.output(&mut Command::new("true")).unwrap().unwrap().status.success(), "the next cell");
    }

    /// Rust when `rustc` is here (skipped otherwise): a table by name, and errors on the cell's lines.
    #[test]
    fn rust_cells_see_the_tables() {
        let dir = std::env::temp_dir().join(format!("kitchen-console-rs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        if !Command::new(Tools::detect().rustc).arg("--version").output().is_ok_and(|o| o.status.success()) {
            return;
        }
        let mut c = Console::new(&dir, &dir.join("c"));
        let vars = Sepal(dir.clone());
        let out = c.run(
            Language::Rust,
            "let s: f64 = sepal.number(\"x\")?.iter().sum();\nprintln!(\"{s} {}\", sepal.text(\"n\")?[1])",
            &vars,
        );
        assert_eq!((out.ok, out.text.trim()), (true, "4 bc"), "{out:?}");
        let out = c.run(
            Language::Rust,
            "let n = sepal.text(\"n\")?;\nprintln!(\"{} {}\", n[0] == \"a\", n.clone()[1].len())",
            &vars,
        );
        assert_eq!((out.ok, out.text.trim()), (true, "true 2"), "{out:?}");
        let out = c.run(Language::Rust, "println!(\"a\");\nsend(sepal, \"back\")?;", &vars);
        assert_eq!((out.text.trim(), out.sent.len()), ("a", 1), "{out:?}");
        assert!(std::fs::read_to_string(&out.sent[0].file).unwrap().contains("bc"));
        let bad = c.run(Language::Rust, "let a = 1;\nlet b: i32 = \"x\";", &vars);
        assert!(bad.error.unwrap().contains("line 2"));
        drop(c);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
