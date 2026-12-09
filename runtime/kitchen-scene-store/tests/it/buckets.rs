//! Moved from dsp-kitchen `dspk::view::envelope::buckets`.

use kitchen_scene_store::lod::envelope::{min_max_decimate, min_max_decimate_into};

#[test]
fn test_min_max_preserves_peaks() {
    let mut data = vec![0.0f32; 1000];
    data[250] = -150.0; // Spike trough
    data[255] = 80.0; // Spike peak

    let decimated = min_max_decimate(&data, 10);
    assert_eq!(decimated.len(), 20); // 10 buckets * 2 (min and max)

    let min_overall = decimated.iter().copied().fold(f32::INFINITY, f32::min);
    let max_overall = decimated.iter().copied().fold(f32::NEG_INFINITY, f32::max);

    assert_eq!(min_overall, -150.0);
    assert_eq!(max_overall, 80.0);
}

#[test]
fn test_min_max_into_preserves_peaks_and_pairs() {
    let mut data = vec![0.0f32; 1000];
    data[250] = -150.0;
    data[255] = 80.0;

    let mut out = vec![[0.0f32; 2]; 10];
    min_max_decimate_into(&data, &mut out);
    assert_eq!(out[2], [-150.0, 80.0]);
    assert_eq!(out[0], [0.0, 0.0]);
}

#[test]
fn test_min_max_into_fewer_samples_than_buckets() {
    let data = [1.0f32, 2.0, 3.0];
    let mut out = vec![[0.0f32; 2]; 6];
    min_max_decimate_into(&data, &mut out);
    // Each bucket maps to exactly one sample, in order
    assert_eq!(out, vec![[1.0, 1.0], [1.0, 1.0], [2.0, 2.0], [2.0, 2.0], [3.0, 3.0], [3.0, 3.0]]);

    let mut empty = vec![[9.0f32; 2]; 3];
    min_max_decimate_into(&[], &mut empty);
    assert_eq!(empty, vec![[0.0, 0.0]; 3]);
}
