//! Moved from dsp-kitchen `dspk::view::pyramid::storage`.

use std::fs;

use kitchen_scene_store::lod::pyramid::{drv_pyramid_path, pyramid_path, recording_uuid};

#[test]
fn pyramid_paths_use_rec_cache_raw_and_drv_folders() {
    let dir =
        std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("dk_storage_paths_{}", std::process::id()));
    let rec = dir.join("a.ap.bin");
    let raw = pyramid_path(&rec, "ElectricalSeries/x");
    let uuid = recording_uuid(&rec).unwrap();
    assert_eq!(raw, dir.join("cache/a.ap.bin.cache/raw").join(format!("{uuid}_ElectricalSeries_x.minmax")));
    assert_eq!(pyramid_path(&rec, "ElectricalSeries/x"), raw, "recording uuid is stable across opens");
    let drv = drv_pyramid_path(&rec, "ElectricalSeries/x", "abc-123");
    assert_eq!(drv, dir.join("cache/a.ap.bin.cache/drv/abc-123_drv_ElectricalSeries_x.minmax"));
    let _ = fs::remove_dir_all(&dir);
}
