//! `cargo xtask check-lines`: enforces the per-file line cap across Rust sources without
//! compiling the workspace. Pre-existing oversized files listed in `kitchen.toml` under
//! `[rules] line_exceptions` are allowed until split, and stale exceptions fail the check.

use std::collections::BTreeSet;
use std::path::Path;

use crate::TaskResult;
use crate::config::Kitchen;

const DEFAULT_MAX_LINES: usize = 1000;

pub fn check(root: &Path) -> TaskResult {
    let config = Kitchen::load(root)?;
    let max_lines = config.rules.max_file_lines.unwrap_or(DEFAULT_MAX_LINES);
    let allowed: BTreeSet<&str> = config.rules.line_exceptions.iter().map(String::as_str).collect();
    let mut used = BTreeSet::new();
    let mut problems = Vec::new();
    let mut checked = 0usize;

    for dir in ["data", "runtime", "interface", "xtask"] {
        let base = root.join(dir);
        if base.is_dir() {
            walk(&base, root, max_lines, &allowed, &mut used, &mut problems, &mut checked)?;
        }
    }

    for path in &config.rules.line_exceptions {
        if !used.contains(path.as_str()) {
            problems.push(format!("kitchen.toml: line exception `{path}` is now under {max_lines} lines: remove it"));
        }
    }

    if problems.is_empty() {
        eprintln!("xtask: {checked} Rust files checked (max {max_lines} lines, {} known exception(s))", used.len());
        Ok(())
    } else {
        for p in &problems {
            eprintln!("  {p}");
        }
        Err(format!("{} file-size rule(s) broken (max {max_lines} lines)", problems.len()))
    }
}

fn walk(
    dir: &Path,
    root: &Path,
    max_lines: usize,
    allowed: &BTreeSet<&str>,
    used: &mut BTreeSet<String>,
    problems: &mut Vec<String>,
    checked: &mut usize,
) -> TaskResult {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target" || n == ".git") {
                continue;
            }
            walk(&path, root, max_lines, allowed, used, problems, checked)?;
        } else if path.extension().is_some_and(|e| e == "rs") {
            *checked += 1;
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let count = text.lines().count();
            if count >= max_lines {
                let rel = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                if allowed.contains(rel.as_str()) {
                    used.insert(rel);
                } else {
                    problems.push(format!("`{rel}` has {count} lines (limit {max_lines}): split into modules"));
                }
            }
        }
    }
    Ok(())
}
