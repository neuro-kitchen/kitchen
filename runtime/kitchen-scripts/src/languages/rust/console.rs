//! Rust cells in the Console: a cell is a program compiled with `rustc` (once per text); the
//! tables it names are mapped from their files; `send(&table, "name")` hands a table to the app.
//! (Moved unchanged from the crate's `console.rs`, plan 66.)

use std::process::{Command, Output};

use super::build::RUST_TYPES;
use crate::console::{CellOutput, Console, Sent, Variable, Variables};
use crate::hash;
use crate::worker::Tools;

impl Console {
    pub(crate) fn run_rust(&mut self, code: &str, variables: &dyn Variables) -> Result<CellOutput, String> {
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
        Ok(CellOutput { ok: status.success(), text, error, made: None, sent, answer: None })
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

