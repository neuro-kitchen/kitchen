//! Python scripts as ops: one warm worker per Python program ([`PythonWorker`],
//! `kitchen_worker.py`), kept alive between pieces so heavy imports are paid once; a changed
//! script is reloaded. A worker that dies is started again on the next call. The Python files
//! the probe, the worker and the Console run are this folder's `files/` ([`support_dir`]).
//! (Moved unchanged from the crate's `worker.rs`, plan 66.)

use std::collections::BTreeMap;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::json;

use crate::hash;
use crate::interface::Options;
use crate::worker::Tools;
use kitchen_engine::domain::ExchangeFile;

/// The Python files the probe and the worker run, written once per process (and version of this
/// crate) into the temporary folder.
pub fn support_dir() -> Result<PathBuf, String> {
    static DIR: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    DIR.get_or_init(|| {
        let files: [(&str, &str); 6] = [
            ("kitchen_pipeline.py", include_str!("files/kitchen_pipeline.py")),
            ("kitchen_runtime.py", include_str!("files/kitchen_runtime.py")),
            ("kitchen_probe.py", include_str!("files/kitchen_probe.py")),
            ("kitchen_worker.py", include_str!("files/kitchen_worker.py")),
            ("kitchen_tables.py", include_str!("files/kitchen_tables.py")),
            ("kitchen_console.py", include_str!("files/kitchen_console.py")),
        ];
        let all: String = files.iter().map(|(_, t)| *t).collect();
        let dir = std::env::temp_dir().join(format!("kitchen-pipeline-{}", &hash(all.as_bytes())[7..19]));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for (name, text) in files {
            std::fs::write(dir.join(name), text).map_err(|e| format!("{name}: {e}"))?;
        }
        Ok(dir)
    })
    .clone()
}

/// `dir` before what `PYTHONPATH` already holds.
pub(crate) fn python_path(dir: &Path) -> std::ffi::OsString {
    let mut paths = vec![dir.to_path_buf()];
    if let Some(existing) = std::env::var_os("PYTHONPATH") {
        paths.extend(std::env::split_paths(&existing));
    }
    std::env::join_paths(paths).unwrap_or_else(|_| dir.as_os_str().to_os_string())
}

#[derive(Deserialize)]
struct Reply {
    ok: bool,
    #[serde(default)]
    outputs: BTreeMap<String, ExchangeFile>,
    #[serde(default)]
    error: Option<String>,
}

/// A warm Python worker.
pub struct PythonWorker {
    python: PathBuf,
    aliases: Vec<String>,
    process: Option<(Child, ChildStdin, BufReader<ChildStdout>)>,
}

impl PythonWorker {
    /// A worker running `tools.python`, giving scripts the app's decorator names. It starts on
    /// its first call.
    pub fn new(tools: &Tools, opts: &Options) -> Self {
        Self { python: tools.python.clone(), aliases: opts.aliases.clone(), process: None }
    }

    fn start(&mut self) -> Result<(), String> {
        let support = support_dir()?;
        let mut child = Command::new(&self.python)
            .arg("-u")
            .arg(support.join("kitchen_worker.py"))
            .arg(self.aliases.join(","))
            .env("PYTHONPATH", python_path(&support))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("{}: {e} (set the Python program in Settings › Tools)", self.python.display()))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("no stdout")?);
        self.process = Some((child, stdin, stdout));
        Ok(())
    }

    /// Runs `script` on the call in `dir`; the outputs it wrote. Starts (or restarts) the worker.
    pub fn call(&mut self, script: &Path, dir: &Path) -> Result<BTreeMap<String, ExchangeFile>, String> {
        let request = json!({"script": script, "dir": dir}).to_string();
        for attempt in 0..2 {
            if self.process.is_none() {
                self.start()?;
            }
            let (_, stdin, stdout) = self.process.as_mut().expect("started");
            let mut line = String::new();
            let sent = writeln!(stdin, "{request}").and_then(|_| stdin.flush());
            let read = sent.and_then(|_| stdout.read_line(&mut line));
            match read {
                Ok(n) if n > 0 => {
                    let reply: Reply =
                        serde_json::from_str(line.trim()).map_err(|e| format!("the worker answered {line:?}: {e}"))?;
                    return if reply.ok {
                        Ok(reply.outputs)
                    } else {
                        Err(reply.error.unwrap_or_else(|| "the script failed".into()))
                    };
                }
                // The worker died (the script crashed Python): start a fresh one, once
                _ => {
                    self.stop();
                    if attempt == 1 {
                        return Err("the Python worker stopped while running the script".into());
                    }
                }
            }
        }
        unreachable!()
    }

    /// Stops the worker (it starts again on the next call).
    pub fn stop(&mut self) {
        if let Some((mut child, ..)) = self.process.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for PythonWorker {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::call_dir;

    #[test]
    fn support_files_are_written_once() {
        let a = support_dir().unwrap();
        assert_eq!(a, support_dir().unwrap());
        for f in ["kitchen_pipeline.py", "kitchen_runtime.py", "kitchen_probe.py", "kitchen_worker.py"] {
            assert!(a.join(f).is_file(), "{f}");
        }
    }

    /// The real worker, when Python with NumPy is here (skipped otherwise).
    #[test]
    fn the_python_worker_runs_a_script_and_survives_a_crash() {
        let tools = Tools::detect();
        let has_numpy =
            Command::new(&tools.python).args(["-c", "import numpy"]).output().is_ok_and(|o| o.status.success());
        if !has_numpy {
            return;
        }
        let opts = Options::new("dspk", &["signal", "table"], "signal");
        let dir = std::env::temp_dir().join(format!("kitchen-worker-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("gain.py");
        std::fs::write(&script, "import dspk\nimport numpy as np\n\n@dspk.op\ndef gain(signal, g: float = 2.0):\n    return np.asarray(signal) * g\n").unwrap();
        let call = call_dir().unwrap();
        std::fs::write(call.join("request.json"), r#"{"function":"gain","inputs":{"signal":{"file":"signal.json","format":"json"}},"params":{"g":3.0},"piece":null,"outputs":["signal"]}"#).unwrap();
        std::fs::write(call.join("signal.json"), "[1, 2]").unwrap();
        let mut w = PythonWorker::new(&tools, &opts);
        let out = w.call(&script, &call).unwrap();
        assert_eq!(out["signal"].format, "npy");
        // A script that kills Python: the error, then a fresh worker for the next call
        let crash = dir.join("crash.py");
        std::fs::write(&crash, "import os\nimport dspk\n\n@dspk.op\ndef crash(signal):\n    os._exit(3)\n").unwrap();
        assert!(w.call(&crash, &call).is_err());
        assert!(w.call(&script, &call).is_ok(), "started again");
    }
}
