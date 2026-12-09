//! Rust scripts as ops: the file is compiled once per version into a small program
//! ([`RustBuild`]): the harness (`harness.rs`, `harness_main.rs`) reads the inputs (`.npy`) and
//! parameters, calls `run`, writes the result. (Moved unchanged from the crate's `worker.rs`,
//! plan 66.)

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::hash;
use crate::worker::Tools;

/// Compiles Rust scripts into programs, once per version, in a cache folder.
pub struct RustBuild {
    rustc: PathBuf,
    cache: PathBuf,
}

/// What a Rust script's `run` gets: the harness, compiled around the script.
pub const RUST_HARNESS: &str = concat!(include_str!("harness.rs"), include_str!("harness_main.rs"));

/// The harness's types alone (a Console cell brings its own `main`).
pub const RUST_TYPES: &str = include_str!("harness.rs");

impl RustBuild {
    /// Builds with `tools.rustc` into the user's cache folder.
    pub fn new(tools: &Tools) -> Self {
        let base = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
            .unwrap_or_else(std::env::temp_dir);
        Self { rustc: tools.rustc.clone(), cache: base.join("kitchen-pipeline/rust") }
    }

    /// The program for the script at `path` (compiled if this version is new); compiler errors
    /// as they are.
    pub fn build(&self, path: &Path) -> Result<PathBuf, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let key = &hash(format!("{RUST_HARNESS}{text}").as_bytes())[7..23];
        let exe = self.cache.join(if cfg!(windows) { format!("{key}.exe") } else { key.to_string() });
        if exe.is_file() {
            return Ok(exe);
        }
        std::fs::create_dir_all(&self.cache).map_err(|e| format!("{}: {e}", self.cache.display()))?;
        let main = self.cache.join(format!("{key}.rs"));
        let source = format!(
            "{RUST_HARNESS}\nmod user {{\n    #![allow(unused_imports)]\n    use crate::*;\n    include!({:?});\n}}\n",
            path.display().to_string()
        );
        std::fs::write(&main, source).map_err(|e| e.to_string())?;
        let out = Command::new(&self.rustc)
            .args(["--edition", "2024", "-O", "-o"])
            .arg(&exe)
            .arg(&main)
            .output()
            .map_err(|e| format!("{}: {e}", self.rustc.display()))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        Ok(exe)
    }
}

