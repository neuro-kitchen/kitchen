//! Python cells in the Console: one process kept alive (`kitchen_console.py`), so what a cell
//! makes stays; a column is mapped from its file when the cell first uses it. (Moved unchanged
//! from the crate's `console.rs`, plan 66.)

use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Command, Stdio};

use serde::Deserialize;
use serde_json::{Value, json};

use super::worker::support_dir;
use crate::console::{CellOutput, Console, Made, Sent, Variables};
use crate::worker::Tools;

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
    pub(crate) fn start_python(&mut self) -> Result<(), String> {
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

    pub(crate) fn run_python(&mut self, code: &str, variables: &dyn Variables) -> Result<CellOutput, String> {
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
                        answer: None,
                    });
                }
            }
        }
    }

}
