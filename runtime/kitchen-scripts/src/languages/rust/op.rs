//! A Rust script's op call: `meta.txt` (what the harness reads without a JSON parser), then the
//! compiled program run on the call's folder. (Moved unchanged from `ScriptOp::run`, plan 66.)

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use kitchen_engine::domain::ExchangeFile;
use kitchen_engine::types::ParamValue;

/// Runs the compiled script `exe` on the call in `dir`: its inputs `files`, its `params`; the
/// output it wrote (the first of `outputs`).
pub(crate) fn call(
    exe: &Path,
    dir: &Path,
    files: &BTreeMap<String, ExchangeFile>,
    params: &BTreeMap<String, ParamValue>,
    outputs: &[&str],
) -> Result<BTreeMap<String, ExchangeFile>, String> {
    // meta.txt: what the harness reads without a JSON parser
    let mut meta = String::new();
    for (name, f) in files {
        meta.push_str(&format!("input {name} {}\n", f.file));
    }
    for (name, v) in params {
        match v.as_f64() {
            Some(x) => meta.push_str(&format!("param {name} {x}\n")),
            None => meta.push_str(&format!(
                "text {name} {}\n",
                v.to_json().as_str().map(str::to_string).unwrap_or_else(|| v.to_json().to_string())
            )),
        }
    }
    let first = outputs.first().copied().unwrap_or("out");
    meta.push_str(&format!("output {first} {first}.out.npy\n"));
    std::fs::write(dir.join("meta.txt"), meta).map_err(|e| e.to_string())?;
    let out = Command::new(exe).arg(dir).output().map_err(|e| format!("{}: {e}", exe.display()))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(BTreeMap::from([(first.to_string(), ExchangeFile { file: format!("{first}.out.npy"), format: "npy".into() })]))
}
