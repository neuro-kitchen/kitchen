//! Running scripts, out of process. Each language's part is in its folder:
//!
//! - **Python** (`languages/python/worker.rs`): one warm worker per Python program
//!   ([`PythonWorker`]), kept alive between pieces; a worker that dies is started again.
//! - **Rust** (`languages/rust/`): the file compiled once per version ([`RustBuild`]), then run
//!   on the call's folder.
//! - **Exchange**: each call gets a folder in memory (`/dev/shm` on Linux) holding the inputs as
//!   files, a `request.json` (and `meta.txt` for Rust), and the outputs the script writes; the
//!   app's [`kitchen_engine::domain::Exchange`] turns its data into those files and back.
//!
//! [`ScriptOp`] puts it together: a confirmed script as an [`kitchen_engine::Operation`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::Script;
pub use crate::languages::python::worker::{PythonWorker, support_dir};
pub use crate::languages::rust::build::{RUST_HARNESS, RUST_TYPES, RustBuild};
use kitchen_engine::domain::Domain;
use kitchen_engine::op::{Call, Language, OpSpec, Operation};

/// The programs scripts need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tools {
    /// Python (the project's environment, else `python3`).
    pub python: PathBuf,
    /// `rustc`, for Rust scripts.
    pub rustc: PathBuf,
}

impl Tools {
    /// `$KITCHEN_PYTHON` or `python3` (`python` on Windows), `$KITCHEN_RUSTC` or `rustc`. Apps set
    /// their own from Settings › Tools.
    pub fn detect() -> Self {
        let python = std::env::var_os("KITCHEN_PYTHON")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(if cfg!(windows) { "python" } else { "python3" }));
        let rustc = std::env::var_os("KITCHEN_RUSTC").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("rustc"));
        Self { python, rustc }
    }

    /// The project's Python environment ([`kitchen_services::python_env`]: attached, its `.venv`,
    /// the active one, Settings'), else [`Tools::detect`]'s. With uv on
    /// (Settings › Python tools) and a `pyproject.toml` in `dir`, the environment is synced first
    /// (`uv sync`, as `uv run` does), so scripts run with the packages the project names.
    pub fn for_project(dir: &Path) -> Self {
        let mut t = Self::detect();
        // Once per project and process; a failed sync leaves the environment as it was (its error
        // shows when a script needs a package)
        static SYNCED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
        if dir.join("pyproject.toml").is_file()
            && kitchen_services::python_tools::find(kitchen_services::python_tools::PyTool::Uv).is_some()
        {
            let mut synced = SYNCED.lock().unwrap_or_else(|e| e.into_inner());
            if !synced.iter().any(|d| d == dir) {
                synced.push(dir.to_path_buf());
                let _ = kitchen_services::env::sync_python(dir, "scripts", &[]);
            }
        }
        if let Some(env) = kitchen_services::python_env::for_project(Some(dir)) {
            t.python = env.python;
        }
        t
    }
}

/// Where calls get their folders: memory when the system offers it (`/dev/shm`), else the
/// temporary folder.
pub fn scratch_root() -> PathBuf {
    let shm = Path::new("/dev/shm");
    let base = if cfg!(target_os = "linux") && shm.is_dir() { shm.to_path_buf() } else { std::env::temp_dir() };
    base.join(format!("kitchen-scripts-{}", std::process::id()))
}

/// A fresh, empty folder for one call.
pub(crate) fn call_dir() -> Result<PathBuf, String> {
    static N: AtomicU64 = AtomicU64::new(0);
    let dir = scratch_root().join(format!("call-{}", N.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(dir)
}

/// A confirmed script as an operation of the engine.
pub struct ScriptOp {
    spec: OpSpec,
    path: PathBuf,
    language: Language,
    function: String,
    takes_piece: bool,
    python: Option<Arc<Mutex<PythonWorker>>>,
    rust: Option<PathBuf>,
}

impl ScriptOp {
    /// `script` as an operation, run by `python` (Python scripts) or compiled with `rust`.
    /// The caller has checked that its status allows it ([`crate::Approvals::can_run`]).
    pub fn new(
        script: &Script,
        python: Option<Arc<Mutex<PythonWorker>>>,
        rust: Option<&RustBuild>,
    ) -> Result<Self, String> {
        let spec = script.spec().ok_or_else(|| format!("{}: {}", script.path.display(), script.problems.join("; ")))?;
        let interface = script.interface.as_ref().expect("a spec has an interface");
        let rust = match (script.language, rust) {
            (Language::Rust, Some(b)) => Some(b.build(&script.path)?),
            (Language::Rust, None) => return Err("Rust scripts need a RustBuild".into()),
            _ => None,
        };
        if script.language == Language::Python && python.is_none() {
            return Err("Python scripts need a worker".into());
        }
        Ok(Self {
            spec,
            path: script.path.clone(),
            language: script.language,
            function: interface.function.clone(),
            takes_piece: interface.takes_piece,
            python,
            rust,
        })
    }
}

impl<D: Domain> Operation<D> for ScriptOp {
    fn spec(&self) -> &OpSpec {
        &self.spec
    }

    fn run(&self, call: Call<'_, D>) -> Result<BTreeMap<String, D::Data>, String> {
        let exchange = call.domain.exchange().ok_or("this app does not run scripts on its data")?;
        let dir = call_dir()?;
        let mut files = BTreeMap::new();
        for p in &self.spec.inputs {
            if let Some(data) = call.inputs.get(&p.name) {
                let f = exchange.put(data, &p.ty, &dir, &p.name).map_err(|e| e.to_string())?;
                files.insert(p.name.clone(), f);
            }
        }
        let params: BTreeMap<&String, Value> = call.params.iter().map(|(k, v)| (k, v.to_json())).collect();
        let outputs: Vec<&str> = self.spec.outputs.iter().map(|p| p.name.as_str()).collect();
        let request = json!({
            "function": self.function,
            "inputs": files,
            "params": params,
            "piece": call.piece,
            "takes_piece": self.takes_piece,
            "outputs": outputs,
        });
        std::fs::write(dir.join("request.json"), request.to_string()).map_err(|e| e.to_string())?;
        let written = match self.language {
            Language::Python => {
                let worker = self.python.as_ref().expect("checked in new");
                let mut worker = worker.lock().map_err(|_| "the worker is unusable after a crash")?;
                worker.call(&self.path, &dir)?
            }
            Language::Rust => {
                let exe = self.rust.as_ref().expect("built in new");
                crate::languages::rust::op::call(exe, &dir, &files, call.params, &outputs)?
            }
        };
        let like = self.spec.inputs.first().and_then(|p| call.inputs.get(&p.name));
        let mut result = BTreeMap::new();
        for p in &self.spec.outputs {
            let f = written.get(&p.name).ok_or_else(|| format!("the script gave no {}", p.name))?;
            result.insert(p.name.clone(), exchange.take(f, &p.ty, &dir, like).map_err(|e| e.to_string())?);
        }
        let _ = std::fs::remove_dir_all(&dir);
        Ok(result)
    }
}

