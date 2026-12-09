//! The Python check: `kitchen_probe.py` installs the app's decorator names, imports the script
//! and describes its operation from the function itself (`inspect`); syntax and import errors
//! come back with their line. (Moved unchanged from the crate's `probe.rs`, plan 66.)

use std::path::Path;
use std::process::Command;

use super::worker::{python_path, support_dir};
use crate::Script;
use crate::interface::Options;
use crate::probe::{Answer, ProbeResult, compare};
use crate::worker::Tools;

/// Checks the Python `script`, writing what it found into `out`.
pub(crate) fn probe(script: &Script, tools: &Tools, opts: &Options, out: &mut ProbeResult) {
    let support = match support_dir() {
        Ok(d) => d,
        Err(e) => {
            out.error = Some(e);
            return;
        }
    };
    let answer = Command::new(&tools.python)
        .arg(support.join("kitchen_probe.py"))
        .arg(&script.path)
        .arg(opts.aliases.join(","))
        .env("PYTHONPATH", python_path(&support))
        .current_dir(script.path.parent().unwrap_or(Path::new(".")))
        .output();
    let answer = match answer {
        Ok(o) => o,
        Err(e) => {
            out.error =
                Some(format!("{}: {e} (set the Python program in Settings › Tools)", tools.python.display()));
            return;
        }
    };
    let line = String::from_utf8_lossy(&answer.stdout).lines().last().unwrap_or("").to_string();
    match serde_json::from_str::<Answer>(&line) {
        Ok(a) if a.ok => {
            out.ok = true;
            if let (Some(raw), Some(text)) = (a.raw, &script.interface) {
                out.mismatches = compare(text, &raw, opts);
            }
        }
        Ok(a) => {
            out.error = a.error;
            out.line = a.line;
        }
        Err(_) => {
            out.error =
                Some(format!("the check did not answer: {}", String::from_utf8_lossy(&answer.stderr).trim()))
        }
    }
}
