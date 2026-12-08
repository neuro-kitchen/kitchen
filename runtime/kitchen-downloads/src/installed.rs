//! What is installed of a released program ([`crate::programs`]): its versions, each checked
//! against the manifest kept beside it at install, and removed on request. The Programs page
//! of every app reads it.

use std::path::PathBuf;

use crate::programs::{ReleaseManifest, ReleasedProgram, data_dir, host_target, install_dir, program_file_name};

/// An installed version of a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// The version.
    pub version: String,
    /// The program file.
    pub path: PathBuf,
    /// Its size in bytes.
    pub bytes: u64,
    /// The SHA-256 its release names for this platform (none: installed before manifests were
    /// kept, or built from source).
    pub sha256: Option<String>,
}

/// The manifest kept beside `version`'s install.
fn kept_manifest(program: &ReleasedProgram, version: &str) -> Option<ReleaseManifest> {
    let text = std::fs::read_to_string(install_dir(program, version).join(program.manifest_file)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Every installed version of `program`, newest first (by version text).
pub fn installed_versions(program: &ReleasedProgram) -> Vec<Installed> {
    let root = data_dir(program).join(program.folder);
    let mut out: Vec<Installed> = std::fs::read_dir(&root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let version = e.file_name().to_string_lossy().into_owned();
            let path = e.path().join(program_file_name(program));
            let bytes = std::fs::metadata(&path).ok().filter(|m| m.is_file())?.len();
            let sha256 = kept_manifest(program, &version)
                .and_then(|m| Some(m.assets.get(host_target()?)?.sha256.clone()));
            Some(Installed { version, path, bytes, sha256 })
        })
        .collect();
    out.sort_by(|a, b| b.version.cmp(&a.version));
    out
}

/// Whether `version`'s program file still matches its release (SHA-256 and size, from the kept
/// manifest). Reads the whole file: run it off the UI thread.
pub fn verify(program: &ReleasedProgram, version: &str) -> Result<bool, String> {
    let path = install_dir(program, version).join(program_file_name(program));
    if !path.is_file() {
        return Err(format!("{} {version} is not installed", program.name));
    }
    let manifest = kept_manifest(program, version)
        .ok_or_else(|| format!("{} {version} has no kept manifest (installed by an older version)", program.name))?;
    let target = host_target().ok_or("no release builds for this platform")?;
    let asset = manifest.assets.get(target).ok_or_else(|| format!("its manifest has no {target} build"))?;
    Ok(crate::is_valid(&path, &asset.sha256, asset.size))
}

/// Removes `version`'s program file and kept manifest (its folder too once empty).
pub fn remove(program: &ReleasedProgram, version: &str) -> Result<(), String> {
    let dir = install_dir(program, version);
    for f in [program_file_name(program), program.manifest_file.to_string()] {
        let p = dir.join(f);
        if p.exists() {
            std::fs::remove_file(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        }
    }
    let _ = std::fs::remove_dir(&dir);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::programs::ReleaseAsset;

    const P: ReleasedProgram = ReleasedProgram {
        name: "kitchen-downloads-installed-test",
        bin_env: "KITCHEN_DOWNLOADS_INSTALLED_TEST_BIN",
        manifest_file: "kitchen-downloads-installed-test-manifest.json",
        release_url_env: "KITCHEN_DOWNLOADS_INSTALLED_TEST_URL",
        release_base_url: "https://example.invalid",
        app: "kitchen-downloads-installed-test",
        data_dir_env: "KITCHEN_DOWNLOADS_INSTALLED_TEST_DATA",
        folder: "programs",
    };

    #[test]
    fn installed_versions_are_listed_verified_and_removed() {
        let root = std::env::temp_dir().join(format!("kd-installed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        // SAFETY: this test alone reads the variable.
        unsafe { std::env::set_var(P.data_dir_env, &root) };
        let Some(target) = host_target() else { return };
        for (v, body) in [("0.0.1", &b"old"[..]), ("0.0.2", &b"new program"[..])] {
            let dir = install_dir(&P, v);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(program_file_name(&P)), body).unwrap();
        }
        // 0.0.2 keeps a manifest that matches; 0.0.1 none
        let body = b"new program";
        let sha = crate::sha256_file(&install_dir(&P, "0.0.2").join(program_file_name(&P))).unwrap();
        let mut m = ReleaseManifest { version: "0.0.2".into(), ..Default::default() };
        m.assets.insert(target.into(), ReleaseAsset { file: "x".into(), sha256: sha.clone(), size: body.len() as u64 });
        std::fs::write(install_dir(&P, "0.0.2").join(P.manifest_file), serde_json::to_string(&m).unwrap()).unwrap();
        let all = installed_versions(&P);
        assert_eq!(all.iter().map(|i| i.version.as_str()).collect::<Vec<_>>(), ["0.0.2", "0.0.1"]);
        assert_eq!((all[0].bytes, all[0].sha256.as_deref()), (11, Some(sha.as_str())));
        assert_eq!(verify(&P, "0.0.2"), Ok(true));
        assert!(verify(&P, "0.0.1").is_err());
        std::fs::write(install_dir(&P, "0.0.2").join(program_file_name(&P)), b"tampered!!!").unwrap();
        assert_eq!(verify(&P, "0.0.2"), Ok(false));
        remove(&P, "0.0.1").unwrap();
        assert_eq!(installed_versions(&P).len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }
}
