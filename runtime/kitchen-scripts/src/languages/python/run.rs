//! Running a Python script once as a program (the Code workspace's Run), and reading its errors
//! back onto its lines. (Moved unchanged from the crate's `run.rs`, plan 66.)

use std::path::Path;
use std::process::Command;

/// The command that runs `path`.
pub(crate) fn command(path: &Path) -> Command {
    let mut c = Command::new(if cfg!(windows) { "python" } else { "python3" });
    c.arg("-u").arg(path);
    c
}

/// Why it did not start.
pub(crate) fn not_started(e: &std::io::Error) -> String {
    format!("python3: {e}")
}

/// A traceback's last frame in the script (`File "…/count.py", line 7`) with its last line.
pub(crate) fn errors(file: &str, last: &str, stderr: &str, out: &mut Vec<(usize, String)>) {
    let last = last.to_string();
    let line = stderr
        .lines()
        .filter(|l| l.contains("File \"") && l.contains(&file))
        .filter_map(|l| {
            l.split(", line ").nth(1)?.split(|c: char| !c.is_ascii_digit()).next()?.parse::<usize>().ok()
        })
        .next_back();
    if let Some(n) = line {
        out.push((n, last));
    }

}
