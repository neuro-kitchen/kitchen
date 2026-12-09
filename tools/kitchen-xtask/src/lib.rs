//! The build runner every neuro-kitchen repository's `xtask` uses, so `cargo vb`, `cargo vt` and
//! `cargo vc` behave the same in kitchen and in every app: the workspace's `[build]` table (its
//! profile, the crates left out, the features) is added to each `cargo build | test | clippy`, so
//! every run has one fingerprint and kache reuses its artifacts.
//!
//! A repository's xtask reads its own config file (`kitchen.toml`, `lucem.toml`…) with a
//! `[build]` table ([`Build`]) and hands `build`, `test` and `clippy` here ([`run`]). The aliases
//! every repository has, in `.cargo/config.toml`:
//!
//! ```toml
//! [alias]
//! xtask = "run --quiet --package xtask --"
//! vb = "xtask build"
//! vt = "xtask test"
//! vc = "xtask clippy"
//! vr = "xtask run"
//! ```
//!
//! `cargo vr [binary] [-- its arguments]` builds the workspace as `cargo vb` does and starts the
//! binary from that build ([`run_app`]): running the app reuses the build's artifacts instead of
//! making a second set (`cargo run -p <app>` resolves the dependencies' features for that one
//! crate, so every crate above a changed feature compiles again and is cached twice). A test run
//! adds the test-only dependencies' features, so a few crates can still differ from `cargo vt`.
//!
//! The aliases are committed; the kitchen checkout used while kitchen and an app change together
//! is not: it is the git-ignored `.cargo/kitchen-patch.toml` (a copy of the committed
//! `.cargo/kitchen-patch.toml.off`), which the committed config includes when it is there
//! (`include = [{ path = "kitchen-patch.toml", optional = true }]`), so plain cargo,
//! rust-analyzer and these runs all see the same crates ([`PATCH`] says so before a run).
//!
//! The profiles are the same everywhere too (`validate`, `dev`): see
//! `knowledge/kitchen/08-build-standard.md` in the neuro-kitchen folder.

use std::path::Path;
use std::process::Command;

use serde::Deserialize;

/// A workspace's `[build]` table.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Build {
    /// The profile (`validate`).
    #[serde(default)]
    pub profile: Option<String>,
    /// Crates left out of every run (a Python extension: built by maturin; browser builds).
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Crates left out of the tests only (a binary with no tests of its own).
    #[serde(default)]
    pub exclude_tests: Vec<String>,
    /// Features of every workspace run (`crate/feature`).
    #[serde(default)]
    pub features: Vec<String>,
    /// The binary `cargo vr` starts when none is named (the desktop app: `lucem-app`).
    #[serde(default)]
    pub run: Option<String>,
}

/// The local kitchen patch, relative to the workspace root (git-ignored; switched on by copying
/// `.cargo/kitchen-patch.toml.off`; the committed config includes it).
pub const PATCH: &str = ".cargo/kitchen-patch.toml";

/// The verbs [`run`] takes.
pub const VERBS: [&str; 3] = ["build", "test", "clippy"];

/// The `[build]` table of the TOML file at `path` (none: the defaults).
pub fn load(path: &Path) -> Result<Build, String> {
    #[derive(Deserialize)]
    struct File {
        #[serde(default)]
        build: Build,
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    toml::from_str::<File>(&text).map(|f| f.build).map_err(|e| format!("{}: {e}", path.display()))
}

/// The arguments of `cargo <verb>` for `build` and `extra` (what was typed after the verb).
///
/// A workspace run gets `--workspace`, the crates left out and the features. When `extra` names
/// packages (`-p`, `--package`, `--package=`), it is a run of those crates: no `--workspace`, no
/// exclusions, no workspace features (they may name crates outside the run). The profile is
/// always added unless `extra` names one, so a narrowed run still reuses the same artifacts.
pub fn args(build: &Build, verb: &str, extra: &[String]) -> Vec<String> {
    let names_packages = extra.iter().any(|a| a == "-p" || a == "--package" || a.starts_with("--package="));
    let names_profile = extra.iter().any(|a| a == "--profile" || a.starts_with("--profile=") || a == "--release");
    let mut args = vec![verb.to_string()];
    if !names_packages {
        args.push("--workspace".to_string());
        let tests = if verb == "test" { build.exclude_tests.as_slice() } else { &[] };
        for e in build.exclude.iter().chain(tests) {
            args.extend(["--exclude".to_string(), e.clone()]);
        }
        if !build.features.is_empty() {
            args.extend(["--features".to_string(), build.features.join(",")]);
        }
    }
    if let (Some(p), false) = (&build.profile, names_profile) {
        args.extend(["--profile".to_string(), p.clone()]);
    }
    args.extend(extra.iter().cloned());
    args
}

/// Runs `cargo <verb>` in `root` with [`args`]: `verb` is one of [`VERBS`].
pub fn run(root: &Path, build: &Build, verb: &str, extra: &[String]) -> Result<(), String> {
    if !VERBS.contains(&verb) {
        return Err(format!("xtask: {verb} is not one of {}", VERBS.join(", ")));
    }
    let args = args(build, verb, extra);
    if root.join(PATCH).is_file() {
        eprintln!("xtask: kitchen from the local checkout ({PATCH})");
    }
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    eprintln!("xtask: cargo {}", args.join(" "));
    let status = Command::new(cargo).args(&args).current_dir(root).status().map_err(|e| format!("cargo: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("cargo {verb} failed")) }
}

/// The binary and its arguments in what was typed after `run`: `[binary] [-- arguments]`.
fn binary_and_arguments<'a>(build: &Build, extra: &'a [String]) -> Result<(String, &'a [String]), String> {
    let (named, rest) = match extra.split_first() {
        Some((first, rest)) if !first.starts_with('-') => (Some(first.clone()), rest),
        _ => (None, extra),
    };
    let arguments = match rest.split_first() {
        Some((dashes, after)) if dashes == "--" => after,
        Some((other, _)) => return Err(format!("xtask run: {other}: put the binary's arguments after --")),
        None => rest,
    };
    let binary = named
        .or_else(|| build.run.clone())
        .ok_or("xtask run: name the binary (cargo vr <binary>), or set `run` in the [build] table")?;
    Ok((binary, arguments))
}

/// The folder a build with `build`'s profile writes its binaries to (cargo's own names: `dev` →
/// `debug`).
fn profile_folder(build: &Build) -> String {
    match build.profile.as_deref() {
        None | Some("dev") | Some("test") => "debug".to_string(),
        Some("bench") => "release".to_string(),
        Some(other) => other.to_string(),
    }
}

/// The workspace's target folder, as cargo says (`CARGO_TARGET_DIR`, `build.target-dir`).
fn target_folder(root: &Path) -> Result<std::path::PathBuf, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(root)
        .output()
        .map_err(|e| format!("cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err(format!("cargo metadata: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    let meta: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo metadata: {e}"))?;
    meta["target_directory"].as_str().map(Into::into).ok_or_else(|| "cargo metadata: no target_directory".into())
}

/// `cargo vr [binary] [-- arguments]`: builds the workspace as [`run`] `build` does (one profile,
/// one feature set), then starts `binary` (else the `[build]` table's `run`) from that build.
pub fn run_app(root: &Path, build: &Build, extra: &[String]) -> Result<(), String> {
    let (binary, arguments) = binary_and_arguments(build, extra)?;
    run(root, build, "build", &[])?;
    let path =
        target_folder(root)?.join(profile_folder(build)).join(format!("{binary}{}", std::env::consts::EXE_SUFFIX));
    if !path.is_file() {
        return Err(format!("xtask run: {} was not built (is {binary} a binary of this workspace?)", path.display()));
    }
    eprintln!("xtask: {} {}", path.display(), arguments.join(" "));
    let status =
        Command::new(&path).args(arguments).current_dir(root).status().map_err(|e| format!("{binary}: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("{binary} exited with {status}")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|a| a.to_string()).collect()
    }

    fn build() -> Build {
        Build {
            profile: Some("validate".into()),
            exclude: s(&["app-py"]),
            exclude_tests: s(&["app"]),
            features: s(&["cli/device"]),
            run: Some("app".into()),
        }
    }

    #[test]
    fn a_run_names_its_binary_or_takes_the_tables_and_passes_what_follows_the_dashes() {
        let b = build();
        assert_eq!(binary_and_arguments(&b, &[]).unwrap(), ("app".to_string(), &[][..]));
        let typed = s(&["other", "--", "--open", "a.tif"]);
        assert_eq!(binary_and_arguments(&b, &typed).unwrap(), ("other".to_string(), &typed[2..]));
        let typed = s(&["--", "--open"]);
        assert_eq!(binary_and_arguments(&b, &typed).unwrap(), ("app".to_string(), &typed[1..]));
        assert!(binary_and_arguments(&b, &s(&["app", "--open"])).is_err(), "arguments go after --");
        assert!(binary_and_arguments(&Build::default(), &[]).is_err(), "no binary named or set");
        assert_eq!(profile_folder(&b), "validate");
        assert_eq!(profile_folder(&Build::default()), "debug");
    }

    #[test]
    fn a_workspace_run_gets_the_exclusions_features_and_profile() {
        assert_eq!(
            args(&build(), "test", &s(&["--no-run"])),
            s(&[
                "test",
                "--workspace",
                "--exclude",
                "app-py",
                "--exclude",
                "app",
                "--features",
                "cli/device",
                "--profile",
                "validate",
                "--no-run"
            ])
        );
        // The tests' exclusions are the tests' only
        assert_eq!(
            args(&build(), "build", &[]),
            s(&["build", "--workspace", "--exclude", "app-py", "--features", "cli/device", "--profile", "validate"])
        );
    }

    #[test]
    fn a_run_of_named_crates_keeps_the_profile_only() {
        for named in [s(&["-p", "core"]), s(&["--package", "core"]), s(&["--package=core"])] {
            let mut want = s(&["test", "--profile", "validate"]);
            want.extend(named.clone());
            assert_eq!(args(&build(), "test", &named), want);
        }
        assert_eq!(args(&build(), "build", &s(&["-p", "core", "--release"])), s(&["build", "-p", "core", "--release"]));
    }

    #[test]
    fn the_build_table_reads_from_any_repositorys_file() {
        let dir = std::env::temp_dir().join(format!("kitchen-xtask-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("app.toml");
        std::fs::write(
            &file,
            "[project]\nlicense = \"MIT\"\n\n[build]\nprofile = \"validate\"\nexclude = [\"app-py\"]\n",
        )
        .unwrap();
        let b = load(&file).unwrap();
        assert_eq!((b.profile.as_deref(), b.exclude.as_slice()), (Some("validate"), &s(&["app-py"])[..]));
        std::fs::write(&file, "[project]\nlicense = \"MIT\"\n").unwrap();
        assert_eq!(load(&file).unwrap(), Build::default());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
