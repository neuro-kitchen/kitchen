//! Moved unchanged from kitchen-views' video/times.rs.

use kitchen_time::frames::{FrameTimes, Gap};


#[test]
fn frames_are_found_by_time_and_gaps_are_seen() {
    // 100 fps with frames 5 and 6 dropped
    let times: Vec<f64> = (0..20).filter(|i| *i != 5 && *i != 6).map(|i| i as f64 * 0.01).collect();
    let t = FrameTimes::from_times(times);
    assert_eq!(t.len(), 18);
    assert_eq!(t.frame_at(-1.0), Some(0));
    assert_eq!(t.frame_at(0.045), Some(4));
    assert_eq!(t.frame_at(0.065), Some(4), "frames 5 and 6 are missing: frame 4 is still shown");
    assert_eq!(t.frame_at(0.07), Some(5));
    assert_eq!(t.frame_at(99.0), Some(17));
    assert!((t.rate().unwrap() - 100.0).abs() < 1e-6);
    assert_eq!(t.gaps(), vec![Gap { after: 5, missing: 2, seconds: t.time(5).unwrap() - t.time(4).unwrap() }]);
    assert_eq!(FrameTimes::constant(3, 50.0, 1.0).span(), Some((1.0, 1.04)));
}
