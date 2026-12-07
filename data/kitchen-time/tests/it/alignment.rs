//! Moved unchanged from kitchen-views' sync.rs.

use kitchen_time::alignment::{SyncError, fit, rising_edges, threshold_edges};


/// Pulses at irregular intervals (a barcode: 0.5 to 1.4 s, pseudo-random), seconds.
fn barcode(n: usize) -> Vec<f64> {
    let (mut t, mut state) = (3.0, 12345u64);
    (0..n)
        .map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            t += 0.5 + ((state >> 33) % 1000) as f64 * 0.0009;
            t
        })
        .collect()
}

#[test]
fn aligns_drifting_clocks_with_lost_pulses() {
    let src = barcode(60);
    // The reference runs 25 ppm faster and started 12.3 s earlier; it missed pulse 17, and
    // the source missed its first four
    let mut reference: Vec<f64> = src.iter().map(|&s| 1.000_025 * s + 12.3).collect();
    reference.remove(17);
    let a = fit(&src[4..], &reference).unwrap();
    assert!((a.slope - 1.000_025).abs() < 1e-9, "{a:?}");
    assert!((a.offset - 12.3).abs() < 1e-6, "{a:?}");
    assert!(!a.ambiguous && a.pulses >= 54 && a.max < 1e-9);
    assert!((a.drift_ppm() - 25.0).abs() < 1e-3);
    assert!((a.to_source(a.to_reference(100.0)) - 100.0).abs() < 1e-9);
}

#[test]
fn regular_pulses_pair_from_the_first_and_say_so() {
    let src: Vec<f64> = (0..20).map(|i| i as f64).collect();
    let reference: Vec<f64> = src.iter().map(|s| s + 0.4).collect();
    let a = fit(&src, &reference).unwrap();
    assert!(a.ambiguous);
    assert!((a.offset - 0.4).abs() < 1e-9);
    assert!(matches!(fit(&[1.0], &reference), Err(SyncError::TooFewPulses { .. })));
}

#[test]
fn edges_rise_where_the_line_goes_high() {
    let line = [false, false, true, true, false, true];
    assert_eq!(rising_edges(&line, 10.0, 1.0), vec![1.2, 1.5]);
    assert_eq!(threshold_edges(&[0.0, 3.0, 0.0], 1.5, 2.0, 0.0), vec![0.5]);
}
