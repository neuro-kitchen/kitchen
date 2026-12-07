//! `cargo xtask <command>`: kitchen's own tasks.
//!
//! | Command | Does |
//! |---|---|
//! | `build [args]` | build the workspace with `kitchen.toml`'s `[build]` profile and features |
//! | `test [args] [-- filters]` | run tests with the same `[build]` profile and features |
//! | `clippy [args]` | run clippy with the same `[build]` profile and features |
//! | `check-layers` | every crate in its layer, dependencies pointing down only (kitchen.toml) |
//! | `check-lines` | every Rust file under `max_file_lines` (kitchen.toml) |

mod config;
mod layers;
mod lines;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = workspace_root();
    let result = match args.first().map(String::as_str) {
        Some("build") => cargo(&root, "build", &args[1..]),
        Some("test") => cargo(&root, "test", &args[1..]),
        Some("clippy") => cargo(&root, "clippy", &args[1..]),
        Some("check-layers") => layers::check(&root),
        Some("check-lines") => lines::check(&root),
        _ => Err("usage: cargo xtask <build | test | clippy | check-layers | check-lines>".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("xtask: {message}");
            ExitCode::FAILURE
        }
    }
}

/// Runs `cargo <verb> --workspace` with `kitchen.toml`'s `[build]` profile, exclusions, and
/// features so `build`, `test`, and `clippy` hit the same `kache` artifacts.
fn cargo(root: &Path, verb: &str, extra: &[String]) -> TaskResult {
    let build = config::Kitchen::load(root)?.build;
    let has_package = extra.iter().any(|a| a == "-p" || a == "--package");
    let mut args = vec![verb.to_string()];
    if !has_package {
        args.push("--workspace".to_string());
        let excluded = build.exclude.iter().chain(if verb == "test" { build.exclude_tests.iter() } else { [].iter() });
        for e in excluded {
            args.extend(["--exclude".to_string(), e.clone()]);
        }
    }
    if let Some(p) = &build.profile {
        args.extend(["--profile".to_string(), p.clone()]);
    }
    if !build.features.is_empty() {
        args.extend(["--features".to_string(), build.features.join(",")]);
    }
    args.extend(extra.iter().cloned());
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    eprintln!("xtask: cargo {}", args.join(" "));
    let status = Command::new(cargo).args(&args).current_dir(root).status().map_err(|e| format!("cargo: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("cargo {verb} failed")) }
}

/// A task's failure, said in one message.
pub type TaskResult = Result<(), String>;

/// The workspace root: xtask's own manifest is one folder below it.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask sits in the workspace root").to_path_buf()
}
