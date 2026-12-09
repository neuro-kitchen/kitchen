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
