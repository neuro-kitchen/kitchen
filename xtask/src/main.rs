//! `cargo xtask <command>`: kitchen's own tasks.
//!
//! | Command | Does |
//! |---|---|
//! | `build [args]` | build the workspace with `kitchen.toml`'s `[build]` profile and features |
//! | `test [args] [-- filters]` | run tests with the same `[build]` profile and features |
//! | `clippy [args]` | run clippy with the same `[build]` profile and features |
//! | `run [binary] [-- args]` | build as `build` does, then start the binary from that build |
//! | `check-layers` | every crate in its layer, dependencies pointing down only (kitchen.toml) |
//! | `check-lines` | every Rust file under `max_file_lines` (kitchen.toml) |

mod config;
mod layers;
mod lines;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = workspace_root();
    let result = match args.first().map(String::as_str) {
        Some("build") => cargo(&root, "build", &args[1..]),
        Some("test") => cargo(&root, "test", &args[1..]),
        Some("clippy") => cargo(&root, "clippy", &args[1..]),
        Some("run") => config::Kitchen::load(&root).and_then(|k| kitchen_xtask::run_app(&root, &k.build, &args[1..])),
        Some("check-layers") => layers::check(&root),
        Some("check-lines") => lines::check(&root),
        _ => Err("usage: cargo xtask <build | test | clippy | run | check-layers | check-lines>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("xtask: {message}");
            ExitCode::FAILURE
        }
    }
}

/// `cargo <verb>` with `kitchen.toml`'s `[build]` table: the runner every repository shares
/// (kitchen-xtask), so `build`, `test` and `clippy` hit the same kache artifacts.
fn cargo(root: &Path, verb: &str, extra: &[String]) -> TaskResult {
    kitchen_xtask::run(root, &config::Kitchen::load(root)?.build, verb, extra)
}

/// A task's failure, said in one message.
pub type TaskResult = Result<(), String>;

/// The workspace root: xtask's own manifest is one folder below it.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask sits in the workspace root").to_path_buf()
}
