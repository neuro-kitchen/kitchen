//! ruff and ty on a Python script when it is saved (Settings › Python tools): ruff formats the
//! text (`ruff format -`) and lists lint problems (`ruff check --output-format json -`); ty lists
//! type problems (`ty check --output-format concise`) unless its language server is on (the
//! editor then has them as you type). Each problem is a line and a message, as the header's own
//! problems are, so the editor marks them the same way. A tool that is off or not found does
//! nothing; one that fails says so in a problem on line 1. Desktop only (a browser runs no
//! programs).

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use kitchen_services::python_tools::{self, PyTool};

/// `text` formatted by ruff as the file at `path` (its project's settings apply); `None` when
/// formatting is off, ruff is not used, or it could not format (a syntax error: the lint says
/// where).
pub fn format(path: &Path, text: &str) -> Option<String> {
    if !python_tools::current().format_on_save {
        return None;
    }
    let ruff = python_tools::find(PyTool::Ruff)?;
    let mut cmd = Command::new(ruff);
    cmd.arg("format").arg("--stdin-filename").arg(path).arg("-");
    if let Some(dir) = path.parent() {
        cmd.current_dir(dir);
    }
    let out = piped(cmd, text).ok()?;
    out.0.then_some(out.1)
}

/// The lint and type problems of `text`, the file at `path` (already saved): ruff's, then ty's
/// (when its language server is off).
pub fn problems(path: &Path, text: &str) -> Vec<(usize, String)> {
    let tools = python_tools::current();
    let mut out = Vec::new();
    if !tools.ruff_server
        && let Some(ruff) = python_tools::find(PyTool::Ruff)
    {
        let mut cmd = Command::new(ruff);
        cmd.args(["check", "--output-format", "json", "--stdin-filename"]).arg(path).arg("-");
        if let Some(dir) = path.parent() {
            cmd.current_dir(dir);
        }
        match piped(cmd, text) {
            Ok((_, stdout)) => out.extend(ruff_problems(&stdout)),
            Err(e) => out.push((1, format!("ruff: {e}"))),
        }
    }
    if !tools.ty_server
        && let Some(ty) = python_tools::find(PyTool::Ty)
    {
        let mut cmd = Command::new(ty);
        cmd.args(["check", "--output-format", "concise"]).arg(path);
        if let Some(dir) = path.parent() {
            cmd.current_dir(dir);
        }
        match cmd.output() {
            Ok(o) => out.extend(ty_problems(&String::from_utf8_lossy(&o.stdout), path)),
            Err(e) => out.push((1, format!("ty: {e}"))),
        }
    }
    out.sort_by_key(|(line, _)| *line);
    out
}

/// Runs `cmd` with `input` on its stdin: (whether it succeeded, its stdout).
fn piped(mut cmd: Command, input: &str) -> Result<(bool, String), String> {
    let mut child =
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    child.stdin.take().ok_or("no stdin")?.write_all(input.as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    Ok((out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned()))
}

/// ruff's JSON report as problems: `[{"code", "message", "location": {"row"}}]`.
pub fn ruff_problems(json: &str) -> Vec<(usize, String)> {
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|i| {
            let line = i["location"]["row"].as_u64()? as usize;
            let code = i["code"].as_str().unwrap_or("syntax");
            Some((line, format!("ruff {code}: {}", i["message"].as_str().unwrap_or(""))))
        })
        .collect()
}

/// ty's concise report as problems: lines `path:line:col: severity[rule] message`, those of `path`.
pub fn ty_problems(text: &str, path: &Path) -> Vec<(usize, String)> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let (file, rest) = l.split_once(':')?;
            if !file.ends_with(&name) {
                return None;
            }
            let (line, rest) = rest.split_once(':')?;
            let (_col, message) = rest.split_once(':')?;
            Some((line.trim().parse().ok()?, format!("ty {}", message.trim())))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruff_and_ty_reports_become_line_problems() {
        let ruff = r#"[{"code":"F401","message":"`os` imported but unused","location":{"row":3,"column":8}},
                      {"code":null,"message":"Expected an expression","location":{"row":9,"column":1}}]"#;
        assert_eq!(
            ruff_problems(ruff),
            vec![(3, "ruff F401: `os` imported but unused".into()), (9, "ruff syntax: Expected an expression".into())]
        );
        let ty = "scripts/clip.py:12:5: error[unresolved-reference] Name `x` used when not defined\n\
                  other.py:1:1: error[x] elsewhere\nFound 2 diagnostics";
        assert_eq!(
            ty_problems(ty, Path::new("/home/me/scripts/clip.py")),
            vec![(12, "ty error[unresolved-reference] Name `x` used when not defined".into())]
        );
    }
}
