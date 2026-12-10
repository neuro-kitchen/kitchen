use std::sync::Arc;

use kitchen_scene_store::DenseSource;
use kitchen_scene_store::source::zarr::ZarrSignal;
use zarrs::array::{ArrayBuilder, data_type};
use zarrs::group::GroupBuilder;
use zarrs::storage::store::MemoryStore;

#[test]
fn a_zarr_array_reads_in_either_layout() {
    let (channels, samples) = (5usize, 300usize);
    let value = |c: usize, t: usize| (t as i16) * 3 - (c as i16) * 100;
    for time_first in [false, true] {
        let store = Arc::new(MemoryStore::new());
        let mut root = GroupBuilder::new().build(store.clone(), "/").unwrap();
        root.attributes_mut().insert("sample_rate_hz".into(), serde_json::json!(2000.0));
        root.store_metadata().unwrap();
        let (shape, chunks, names) = if time_first {
            (vec![samples as u64, channels as u64], vec![64, 2], ["samples", "channels"])
        } else {
            (vec![channels as u64, samples as u64], vec![2, 64], ["channels", "samples"])
        };
        let mut array = ArrayBuilder::new(shape, chunks, data_type::int16(), 0i16)
            .dimension_names(names.into())
            .build(store.clone(), "/traces")
            .unwrap();
        array.attributes_mut().insert("gain".into(), serde_json::json!(0.25));
        array.attributes_mut().insert("unit".into(), serde_json::json!("µV"));
        array.store_metadata().unwrap();
        let values: Vec<i16> = if time_first {
            (0..samples).flat_map(|t| (0..channels).map(move |c| value(c, t))).collect()
        } else {
            (0..channels).flat_map(|c| (0..samples).map(move |t| value(c, t))).collect()
        };
        let subset =
            if time_first { [0..samples as u64, 0..channels as u64] } else { [0..channels as u64, 0..samples as u64] };
        array.store_array_subset(&subset, values.as_slice()).unwrap();

        let z = ZarrSignal::from_store(store, "/traces").unwrap();
        assert_eq!((z.shape().channels, z.shape().samples, z.shape().rate), (channels, samples as u64, 2000.0));
        let mut out = vec![0.0f32; 2 * 50];
        z.read(&[4, 1], 100..150, &mut out).unwrap();
        assert_eq!(out[0], value(4, 100) as f32 * 0.25);
        assert_eq!(out[50 + 49], value(1, 149) as f32 * 0.25, "time_first {time_first}");
    }
}

/// An NWB series' data (hdmf-zarr): time first by `_ARRAY_DIMENSIONS`, the rate on `starting_time`,
/// `conversion` in volts shown in µV.
#[test]
fn an_nwb_series_reads_in_microvolts() {
    let (channels, samples) = (3usize, 100usize);
    let store = Arc::new(MemoryStore::new());
    GroupBuilder::new().build(store.clone(), "/").unwrap().store_metadata().unwrap();
    for g in ["/acquisition", "/acquisition/raw"] {
        GroupBuilder::new().build(store.clone(), g).unwrap().store_metadata().unwrap();
    }
    let mut start = ArrayBuilder::new(Vec::<u64>::new(), Vec::<u64>::new(), data_type::float64(), 0f64)
        .build(store.clone(), "/acquisition/raw/starting_time")
        .unwrap();
    start.attributes_mut().insert("rate".into(), serde_json::json!(30000.0));
    start.store_metadata().unwrap();
    let mut data = ArrayBuilder::new(vec![samples as u64, channels as u64], vec![50, 3], data_type::int16(), 0i16)
        .build(store.clone(), "/acquisition/raw/data")
        .unwrap();
    for (k, v) in [
        ("unit", serde_json::json!("volts")),
        ("conversion", serde_json::json!(2.5e-6)),
        ("offset", serde_json::json!(0.0)),
        ("_ARRAY_DIMENSIONS", serde_json::json!(["num_times", "num_DIM2"])),
    ] {
        data.attributes_mut().insert(k.into(), v);
    }
    data.store_metadata().unwrap();
    let values: Vec<i16> = (0..samples * channels).map(|k| k as i16 - 150).collect();
    data.store_array_subset(&[0..samples as u64, 0..channels as u64], values.as_slice()).unwrap();

    let z = ZarrSignal::from_store(store, "/acquisition/raw/data").unwrap();
    assert_eq!((z.shape().channels, z.shape().samples, z.shape().rate), (channels, samples as u64, 30000.0));
    assert_eq!(z.shape().unit.as_deref(), Some("µV"));
    let mut out = vec![0.0f32; 4];
    z.read(&[1], 10..14, &mut out).unwrap();
    let want: Vec<f32> = (10..14).map(|t| ((t * channels + 1) as f32 - 150.0) * 2.5).collect();
    for (o, w) in out.iter().zip(&want) {
        assert!((o - w).abs() < 1e-4, "{out:?} vs {want:?}");
    }
}

/// The real NWB fixture zoomed in past the pyramid: the same chunk read on every redraw is
/// decoded once (skipped where `datasets/videos` is not).
#[test]
fn a_zoomed_in_redraw_reads_decoded_chunks() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../datasets/videos/ZFM-02370_mini.imec0.ap.short.nwb.zarr");
    if !dir.is_dir() {
        eprintln!("skipped: no datasets/videos NWB Zarr");
        return;
    }
    let z = ZarrSignal::open(&dir, Some("/acquisition/raw/data")).unwrap();
    let channels: Vec<usize> = (0..385).collect();
    let mut out = vec![0f32; 385 * 3000];
    // 0.1 s at 20 s: inside one 1 s chunk
    let window = |k: u64| 600_000 + k * 30..603_000 + k * 30;
    let t = std::time::Instant::now();
    z.read(&channels, window(0), &mut out).unwrap();
    let cold = t.elapsed();
    let t = std::time::Instant::now();
    for k in 1..=60 {
        z.read(&channels, window(k), &mut out).unwrap();
    }
    let warm = t.elapsed() / 60;
    eprintln!("zoomed in, 385 channels × 0.1 s: first {cold:?}, each redraw after {warm:?}");
    assert!(warm * 5 < cold, "redraws read decoded chunks: {warm:?} vs {cold:?}");
}
