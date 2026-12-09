//! kitchen-scene-store's tests: one binary.

mod buckets;
mod builder;
mod fold;
mod layout;
mod paths;
mod pyramid;
mod raw;
mod store;
mod zarr;

/// A fresh folder under Cargo's test scratch (never the system's temporary folder).
pub fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("scene_store_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
