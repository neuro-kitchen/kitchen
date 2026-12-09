//! Programs released as files of a GitHub release, separate from the crates that run them (for
//! their licence: a GPL-3.0 sorter, a model under its upstream's licence, is run, never linked).
//! Which programs exist is the app's ([`ReleasedProgram`]: dsp-kitchen's sorter programs, lucem's
//! model programs); this module installs, verifies and finds them, the same for every app.
//!
//! [`install`] downloads this platform's build into `<data dir>/<folder>/<version>/` and verifies
//! it against the release's manifest (file, SHA-256 and size per platform) before it is committed
//! ([`crate::fetch`]); [`locate`] finds one named by its environment variable, built next to the
//! caller, or installed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// A program released with each version of an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleasedProgram {
    /// Its file name (plus [`std::env::consts::EXE_SUFFIX`]): `dspk-sort-kilosort`.
    pub name: &'static str,
    /// The environment variable naming an executable to use instead (`DSPK_SORT_KILOSORT_BIN`).
    pub bin_env: &'static str,
    /// The manifest file of a release (`dspk-sort-kilosort-manifest.json`).
    pub manifest_file: &'static str,
    /// The environment variable replacing the release URL (a mirror, or `file://`).
    pub release_url_env: &'static str,
    /// Where releases are downloaded from: `<base>/v<version>/<file>`.
    pub release_base_url: &'static str,
    /// The app's data folder name (`dspk`, `lucem`).
    pub app: &'static str,
    /// The environment variable replacing that folder (`DSPK_DATA_DIR`).
    pub data_dir_env: &'static str,
    /// The folder installs go to inside it (`sorters`, `plugins`).
    pub folder: &'static str,
}

/// One platform's build in a release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseAsset {
    /// File name in the release.
    pub file: String,
    /// Its SHA-256 (lowercase hex).
    pub sha256: String,
    /// Its size in bytes.
    pub size: u64,
}

/// A release's manifest: the builds of one version, keyed by target triple.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ReleaseManifest {
    /// The version the release is of.
    pub version: String,
    /// Each platform's build, by target triple.
    pub assets: BTreeMap<String, ReleaseAsset>,
}

/// The target triple of the builds this platform runs, if releases include one.
pub fn host_target() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("x86_64-unknown-linux-gnu"),
        ("windows", "x86_64") => Some("x86_64-pc-windows-msvc"),
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        _ => None,
    }
}

/// `program`'s file name on this platform.
pub fn program_file_name(program: &ReleasedProgram) -> String {
    format!("{}{}", program.name, std::env::consts::EXE_SUFFIX)
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The app's data folder: its variable ([`ReleasedProgram::data_dir_env`]), else the user data
/// folder's `<app>` (`$XDG_DATA_HOME` or `~/.local/share` on Linux, `~/Library/Application
/// Support` on macOS, `%LOCALAPPDATA%` on Windows).
pub fn data_dir(program: &ReleasedProgram) -> PathBuf {
    if let Some(dir) = env_path(program.data_dir_env) {
        return dir;
    }
    let base = if cfg!(target_os = "windows") {
        env_path("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        env_path("HOME").map(|h| h.join("Library").join("Application Support"))
    } else {
        env_path("XDG_DATA_HOME").or_else(|| env_path("HOME").map(|h| h.join(".local").join("share")))
    };
    base.unwrap_or_else(|| PathBuf::from(".local/share")).join(program.app)
}

/// Where [`install`] puts `program`'s `version`.
pub fn install_dir(program: &ReleasedProgram, version: &str) -> PathBuf {
    data_dir(program).join(program.folder).join(version)
}

/// The installed `program` of `version`, if present.
pub fn installed(program: &ReleasedProgram, version: &str) -> Option<PathBuf> {
    let path = install_dir(program, version).join(program_file_name(program));
    path.is_file().then_some(path)
}

/// The `program` to run for `version`: its environment variable ([`ReleasedProgram::bin_env`]),
/// else one next to `beside` (the calling executable: a source build puts them in the same
/// folder), else the installed one.
pub fn locate(program: &ReleasedProgram, version: &str, beside: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = env_path(program.bin_env) {
        return Some(path);
    }
    if let Some(dir) = beside.and_then(Path::parent) {
        let path = dir.join(program_file_name(program));
        if path.is_file() {
            return Some(path);
        }
    }
    installed(program, version)
}

/// The release folder URL of `version` (under the program's release URL variable when set).
pub fn release_url(program: &ReleasedProgram, version: &str) -> String {
    let base = std::env::var(program.release_url_env)
        .ok()
        .filter(|b| !b.trim().is_empty())
        .unwrap_or_else(|| program.release_base_url.to_string());
    format!("{}/v{version}", base.trim().trim_end_matches('/'))
}

/// Downloads and parses `program`'s manifest of `version`'s release.
#[cfg(not(target_family = "wasm"))]
pub fn fetch_manifest(program: &ReleasedProgram, version: &str) -> Result<ReleaseManifest, String> {
    let url = format!("{}/{}", release_url(program, version), program.manifest_file);
    let text = match url.strip_prefix("file://") {
        Some(path) => std::fs::read_to_string(path).map_err(|e| format!("no manifest at {url}: {e}"))?,
        None => crate::http()
            .get(&url)
            .call()
            .map_err(|e| format!("no manifest at {url} (is v{version} released with {}?): {e}", program.name))?
            .into_body()
            .read_to_string()
            .map_err(|e| format!("{url}: {e}"))?,
    };
    let manifest: ReleaseManifest =
        serde_json::from_str(&text).map_err(|e| format!("{url} is not a release manifest: {e}"))?;
    if manifest.version != version {
        return Err(format!("{url} describes version {}, not {version}", manifest.version));
    }
    Ok(manifest)
}

/// Installs `program`'s `version` for this platform: fetches the release manifest, downloads this
/// platform's build (progress as `(done, total)` bytes), verifies its SHA-256 and size, and makes
/// it executable. Returns the installed path.
#[cfg(not(target_family = "wasm"))]
pub fn install(
    program: &ReleasedProgram,
    version: &str,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf, String> {
    let Some(target) = host_target() else {
        return Err(format!(
            "no {} build is released for {} {}; build it from source",
            program.name,
            std::env::consts::OS,
            std::env::consts::ARCH
        ));
    };
    let manifest = fetch_manifest(program, version)?;
    let Some(asset) = manifest.assets.get(target) else {
        return Err(format!("release v{version} has no {} build for {target}", program.name));
    };
    let dest = install_dir(program, version).join(program_file_name(program));
    let url = format!("{}/{}", release_url(program, version), asset.file);
    crate::fetch(&url, &dest, &asset.sha256, asset.size, progress, None)?;
    // The manifest is kept beside it, so [`verify`] checks it later without a network
    let kept = install_dir(program, version).join(program.manifest_file);
    let text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    std::fs::write(&kept, text).map_err(|e| format!("{}: {e}", kept.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{}: cannot make it executable: {e}", dest.display()))?;
    }
    Ok(dest)
}

pub use crate::installed::{Installed, installed_versions, remove, verify};

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_PROGRAM: ReleasedProgram = ReleasedProgram {
        name: "kitchen-downloads-test-program",
        bin_env: "KITCHEN_DOWNLOADS_TEST_PROGRAM_BIN",
        manifest_file: "kitchen-downloads-test-manifest.json",
        release_url_env: "KITCHEN_DOWNLOADS_TEST_RELEASE_URL",
        release_base_url: "https://example.invalid/releases/download",
        app: "kitchen-downloads-test",
        data_dir_env: "KITCHEN_DOWNLOADS_TEST_DATA_DIR",
        folder: "programs",
    };

    #[test]
    fn manifest_round_trips() {
        let mut manifest = ReleaseManifest { version: "0.0.4".into(), ..Default::default() };
        manifest.assets.insert(
            "x86_64-unknown-linux-gnu".into(),
            ReleaseAsset { file: "program-x86_64-unknown-linux-gnu".into(), sha256: "ab".repeat(32), size: 42 },
        );
        let text = serde_json::to_string(&manifest).unwrap();
        assert_eq!(serde_json::from_str::<ReleaseManifest>(&text).unwrap(), manifest);
    }

    #[test]
    fn release_urls_and_install_folders() {
        assert_eq!(release_url(&TEST_PROGRAM, "1.2.3"), "https://example.invalid/releases/download/v1.2.3");
        assert!(install_dir(&TEST_PROGRAM, "1.2.3").ends_with("kitchen-downloads-test/programs/1.2.3"));
    }

    #[test]
    fn locate_prefers_the_program_beside_the_caller() {
        let dir = std::env::temp_dir().join(format!("kitchen-downloads-locate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join(program_file_name(&TEST_PROGRAM));
        std::fs::write(&program, b"").unwrap();
        let caller = dir.join("app");
        assert_eq!(locate(&TEST_PROGRAM, "0.0.0-test", Some(&caller)), Some(program.clone()));
        std::fs::remove_file(&program).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }
}
