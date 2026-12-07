use kitchen_time::{AlignedIndex, Alignment, FrameTimes, TimeIndex, TimeRange};

#[test]
fn a_rate_index_finds_items_by_time() {
    // 30 kHz from 2 s, 300 samples (10 ms)
    let ix = TimeIndex::rate(30_000.0, 2.0, 300).unwrap();
    assert_eq!(ix.time_of(0), Some(2.0));
    assert_eq!(ix.time_of(300), None);
    assert_eq!(ix.index_at(0.0), Some(0), "before the start: the first");
    assert_eq!(ix.index_at(2.0 + 7.0 / 30_000.0), Some(7), "exactly on a sample: that sample");
    assert_eq!(ix.index_at(2.0 + 7.5 / 30_000.0), Some(7));
    assert_eq!(ix.index_at(99.0), Some(299), "after the end: the last");
    let r = ix.range(TimeRange::new(2.0 + 10.0 / 30_000.0, 2.0 + 20.0 / 30_000.0));
    assert_eq!(r, 10..21, "closed range: both ends kept");
    assert_eq!(ix.range(TimeRange::new(50.0, 60.0)), 300..300);
    assert_eq!(ix.range(TimeRange::all()), 0..300);
    assert!(TimeIndex::rate(0.0, 0.0, 1).is_none());
}

#[test]
fn a_timestamp_index_agrees_with_a_rate_index() {
    let rate = TimeIndex::rate(100.0, 1.0, 50).unwrap();
    let stamps = TimeIndex::timestamps((0..50).map(|i| 1.0 + i as f64 / 100.0).collect());
    for t in [0.5, 1.0, 1.005, 1.23, 1.49, 9.0] {
        assert_eq!(rate.index_at(t), stamps.index_at(t), "t = {t}");
    }
    let r = TimeRange::new(1.1, 1.3);
    assert_eq!(rate.range(r), stamps.range(r));
    assert!((stamps.nominal_rate().unwrap() - 100.0).abs() < 1e-6);
    assert_eq!(rate.span(), stamps.span());
}

#[test]
fn frame_times_become_an_index() {
    let ix: TimeIndex = FrameTimes::constant(3, 10.0, 0.0).into();
    assert_eq!(ix.len(), 3);
    assert_eq!(ix.index_at(0.25), Some(2));
}

#[test]
fn an_aligned_index_reads_in_reference_time() {
    // The source's clock runs 1 s behind the reference
    let a = AlignedIndex::new(TimeIndex::rate(10.0, 0.0, 100).unwrap(), Alignment::offset(1.0));
    assert_eq!(a.time_of(0), Some(1.0));
    assert_eq!(a.index_at(1.55), Some(5));
    assert_eq!(a.range(TimeRange::new(2.0, 2.2)), 10..13);
    assert_eq!(a.span(), Some(TimeRange::new(1.0, 10.9)));
    assert_eq!(a.range(TimeRange { start: f64::NEG_INFINITY, end: 1.25 }), 0..3);
}

#[test]
fn an_index_is_saved_as_json() {
    let ix = TimeIndex::rate(30_000.0, 0.0, 10).unwrap();
    let json = serde_json::to_string(&ix).unwrap();
    assert_eq!(json, r#"{"kind":"rate","rate":30000.0,"start":0.0,"len":10}"#);
    assert_eq!(serde_json::from_str::<TimeIndex>(&json).unwrap(), ix);
}
