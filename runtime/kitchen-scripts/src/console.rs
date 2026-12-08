//! The Console: code tried on the app's tables, which are there by name (`sepal`).
//!
//! - **Python**: one process kept alive (`kitchen_console.py`), so what a cell makes stays. A column
//!   is mapped from its file when first used: read-only, not copied.
//! - **Rust**: a cell is a program compiled with `rustc` (once per text). The tables it names are
//!   mapped from the same files; what it makes is not kept, but `send(&table, "name")` hands a table
//!   to the app, as in Python.
//!
//! The app gives the tables ([`Variables`]) and writes a column's file when a cell first asks for it.

use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use kitchen_engine::op::Language;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::hash;
use crate::worker::{RUST_TYPES, Tools, support_dir};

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
}

impl CellOutput {
    fn failed(error: impl Into<String>) -> Self {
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
    fn begin(&self) {
        self.held().stopped = false;
    }

    fn hold(&self, child: Child) {
        let mut held = self.held();
        held.kill();
        held.child = Some(child);
        if held.stopped {
            held.kill();
        }
    }

    /// Runs `command` to its end, held meanwhile; `None` when it was stopped.
    fn output(&self, command: &mut Command) -> Result<Option<Output>, String> {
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
    folder: PathBuf,
    /// Where cells are compiled and tables handed over.
    dir: PathBuf,
    python: Option<(ChildStdin, BufReader<ChildStdout>)>,
    python_child: Stop,
    rust_child: Stop,
}

#[derive(Deserialize)]
struct Answer {
    #[serde(default)]
    need: Option<Need>,
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    stdout: String,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    vars: Vec<Made>,
    #[serde(default)]
    sent: Vec<Sent>,
}

#[derive(Deserialize)]
struct Need {
    var: String,
    column: String,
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
        }
    }

    /// What stops a running Python cell, and a running Rust one.
    pub fn stops(&self) -> [Stop; 2] {
        [self.python_child.clone(), self.rust_child.clone()]
    }

    /// Runs a cell (blocking).
    pub fn run(&mut self, language: Language, code: &str, variables: &dyn Variables) -> CellOutput {
        if let Err(e) = std::fs::create_dir_all(&self.dir) {
            return CellOutput::failed(format!("{}: {e}", self.dir.display()));
        }
        self.python_child.begin();
        self.rust_child.begin();
        let out = match language {
            Language::Python => self.run_python(code, variables),
            Language::Rust => self.run_rust(code, variables),
        };
        out.unwrap_or_else(CellOutput::failed)
    }

    /// Forgets what Python holds.
    pub fn reset(&mut self) {
        self.python = None;
        self.python_child.stop();
    }

    fn start_python(&mut self) -> Result<(), String> {
        let python = Tools::for_project(&self.folder).python;
        let mut child = Command::new(&python)
            .arg("-u")
            .arg(support_dir()?.join("kitchen_console.py"))
            .arg(&self.dir)
            .current_dir(&self.folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("{}: {e} (set the Python program in Settings › Tools)", python.display()))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("no stdout")?);
        self.python_child.hold(child);
        self.python = Some((stdin, stdout));
        Ok(())
    }

    fn run_python(&mut self, code: &str, variables: &dyn Variables) -> Result<CellOutput, String> {
        if self.python.is_none() {
            self.start_python()?;
        }
        let vars: BTreeMap<String, Value> = variables
            .list()
            .into_iter()
            .map(|v| {
                let columns: serde_json::Map<String, Value> = v
                    .columns
                    .iter()
                    .map(|(c, number)| (c.clone(), json!(if *number { "number" } else { "text" })))
                    .collect();
                (v.name, json!({ "rows": v.rows, "version": v.version, "columns": columns }))
            })
            .collect();
        let mut line = json!({ "code": code, "vars": vars }).to_string();
        loop {
            let (stdin, stdout) = self.python.as_mut().ok_or("Python is not running")?;
            let mut reply = String::new();
            let sent = writeln!(stdin, "{line}").and_then(|_| stdin.flush());
            match sent.and_then(|_| stdout.read_line(&mut reply)) {
                Ok(n) if n > 0 => {}
                _ => {
                    self.reset();
                    return Err("Python stopped. What it held is gone; the next cell starts a new one.".into());
                }
            }
            let a: Answer =
                serde_json::from_str(reply.trim()).map_err(|e| format!("Python answered {reply:?}: {e}"))?;
            match a.need {
                Some(need) => {
                    line = match variables.column(&need.var, &need.column) {
                        Ok(f) => f.json(&need.column).to_string(),
                        Err(e) => json!({ "error": e }).to_string(),
                    };
                }
                None => {
                    return Ok(CellOutput {
                        ok: a.ok,
                        text: a.stdout,
                        error: a.error,
                        made: Some(a.vars),
                        sent: a.sent,
                    });
                }
            }
        }
    }

    fn run_rust(&mut self, code: &str, variables: &dyn Variables) -> Result<CellOutput, String> {
        let used: Vec<Variable> = variables.list().into_iter().filter(|v| names(code, &v.name)).collect();
        let (source, cell_line) = rust_source(code, &used);
        let tools = Tools::for_project(&self.folder);
        let key = &hash(source.as_bytes())[7..23];
        let cells = self.dir.join("cells");
        std::fs::create_dir_all(&cells).map_err(|e| format!("{}: {e}", cells.display()))?;
        let exe = cells.join(if cfg!(windows) { format!("{key}.exe") } else { key.to_string() });
        if !exe.is_file() {
            let main = cells.join(format!("{key}.rs"));
            std::fs::write(&main, &source).map_err(|e| e.to_string())?;
            // Renamed when whole: a compile that was stopped leaves no program
            let part = cells.join(format!("{key}.{}.part", std::process::id()));
            let mut rustc = Command::new(&tools.rustc);
            rustc.args(["--edition", "2024", "-O", "-o"]).arg(&part).arg(&main);
            let Some(out) = self.rust_child.output(&mut rustc)? else {
                return Ok(CellOutput::failed("Stopped"));
            };
            if !out.status.success() {
                let file = main.display().to_string();
                return Ok(CellOutput::failed(cell_errors(&String::from_utf8_lossy(&out.stderr), &file, cell_line)));
            }
            std::fs::rename(&part, &exe).map_err(|e| format!("{}: {e}", exe.display()))?;
        }
        // The columns, each in its own file
        let mut list = String::new();
        for v in &used {
            list.push_str(&format!("table\t{}\n", v.name));
            for (c, _) in &v.columns {
                list.push_str(&variables.column(&v.name, c)?.line(&v.name, c));
            }
        }
        let inputs = cells.join(format!("{key}.inputs"));
        std::fs::write(&inputs, list).map_err(|e| e.to_string())?;
        let mut program = Command::new(&exe);
        program.arg(&inputs).arg(&self.dir).current_dir(&self.folder);
        let Some(Output { status, stdout, stderr }) = self.rust_child.output(&mut program)? else {
            return Ok(CellOutput::failed("Stopped"));
        };
        let errors = String::from_utf8_lossy(&stderr).trim().to_string();
        let (mut text, sent) = sent_lines(&String::from_utf8_lossy(&stdout));
        if status.success() && !errors.is_empty() {
            text.push_str(&errors);
            text.push('\n');
        }
        let error = (!status.success()).then(|| if errors.is_empty() { status.to_string() } else { errors });
        Ok(CellOutput { ok: status.success(), text, error, made: None, sent })
    }
}

/// What a Rust cell printed, without the lines `send` wrote; and the tables they name.
fn sent_lines(stdout: &str) -> (String, Vec<Sent>) {
    let (mut text, mut sent) = (String::new(), Vec::new());
    for line in stdout.split_inclusive('\n') {
        match line.trim_end().strip_prefix("\u{1e}kitchen-sent\t").and_then(|l| l.split_once('\t')) {
            Some((name, file)) => sent.push(Sent { name: name.to_string(), file: file.into() }),
            None => text.push_str(line),
        }
    }
    (text, sent)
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

/// Whether `code` names `name` as a word.
fn names(code: &str, name: &str) -> bool {
    code.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == name)
}

/// A cell as a program, and the line its text starts after.
fn rust_source(code: &str, used: &[Variable]) -> (String, usize) {
    let lets: String = used.iter().map(|v| format!("    let {0} = &load({0:?});\n", v.name)).collect();
    let head = format!(
        "#![allow(unused, unused_must_use)]\n{}\n{LOAD}\nfn main() {{\n    if let Err(e) = cell() {{\n        eprintln!(\"{{e}}\");\n        std::process::exit(1);\n    }}\n}}\n\nfn cell() -> Result<(), String> {{\n{lets}",
        RUST_TYPES.replace("#![allow(dead_code)]", ""),
    );
    let before = head.lines().count();
    (format!("{head}{code}\n    ;\n    Ok(())\n}}\n"), before)
}

/// Maps a table's columns from their files.
const LOAD: &str = r#"
fn load(name: &str) -> Table {
    let list = std::env::args().nth(1).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    match read_tables(&list) {
        Ok(mut t) => t.remove(name).unwrap_or_default(),
        Err(e) => panic!("{e}"),
    }
}

/// Hands `table` to the app under `name`, as Python's `send` (a CSV file in the Console's folder).
fn send(table: &Table, name: &str) -> Result<(), String> {
    let dir = std::env::args().nth(2).ok_or("no folder to send to")?;
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let path = std::path::Path::new(&dir).join(format!("sent-{nanos}.csv"));
    write_table(&path, table)?;
    println!("\u{1e}kitchen-sent\t{}\t{}", name.replace(['\t', '\n', '\r'], " "), path.display());
    Ok(())
}

impl std::fmt::Display for Table {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (n, _) in &self.columns {
            write!(f, "{n:>14}")?;
        }
        writeln!(f)?;
        for i in 0..self.rows().min(10) {
            for (_, c) in &self.columns {
                match c {
                    Column::Number(v) => write!(f, "{:>14}", v[i])?,
                    Column::Text(v) => write!(f, "{:>14}", &v[i])?,
                }
            }
            writeln!(f)?;
        }
        write!(f, "[{} rows x {} columns]", self.rows(), self.columns.len())
    }
}
"#;

/// The compiler's messages with the cell's own line numbers.
fn cell_errors(stderr: &str, file: &str, before: usize) -> String {
    let mut out = String::new();
    for line in stderr.lines() {
        let place =
            line.trim_start().strip_prefix("--> ").and_then(|p| p.strip_prefix(file)).and_then(|p| p.strip_prefix(':'));
        match place.and_then(|p| p.split(':').next()?.parse::<usize>().ok()) {
            Some(n) if n > before => out.push_str(&format!(" --> line {}\n", n - before)),
            _ => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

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
