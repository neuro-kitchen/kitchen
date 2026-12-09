//! Running a Rust script once as a program (`rust-script`), and reading its errors back onto
//! its lines. (Moved unchanged from the crate's `run.rs`, plan 66.)

use std::path::Path;
use std::process::Command;

/// The command that runs `path`.
pub(crate) fn command(path: &Path) -> Command {
    let mut c = Command::new("rust-script");
    c.arg(path);
    c
}

/// Why it did not start.
pub(crate) fn not_started(e: &std::io::Error) -> String {
    format!("Rust scripts run with rust-script ({e}): cargo install rust-script")
}

/// The compiler's messages on the script's lines (`--> count.rs:7:5`).
pub(crate) fn errors(file: &str, stderr: &str, out: &mut Vec<(usize, String)>) {
    let mut message = String::new();
    for l in stderr.lines() {
        if l.starts_with("error") {
            message = l.trim().to_string();
        } else if let Some(at) = l.trim().strip_prefix("--> ")
            && at.contains(&file)
            && let Some(n) = at.split(':').nth(1).and_then(|n| n.parse::<usize>().ok())
        {
            out.push((n, message.clone()));
        }
    }

}
