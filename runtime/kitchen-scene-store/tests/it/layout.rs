//! Moved from dsp-kitchen `dspk::view::pyramid::layout`.

use kitchen_scene_store::lod::pyramid::layout::Layout;

#[test]
fn pages_hold_whole_buckets_of_every_level_up_to_the_page_level() {
    let l = Layout::new(3, 100_003, 1000.0, 16, 0);
    assert_eq!(l.page_samples, 1024, "≥ 1 s rounded up to 16·2^k");
    assert_eq!(l.levels[l.page_level].bucket, l.page_samples);
    assert_eq!(l.pages, 98);
    assert_eq!(l.levels.last().unwrap().buckets, 1);
    assert_eq!(l.buckets_of(0, &l.page_range(97)), 6208..6251, "the last page is short");
    assert_eq!(l.view_level(100_003, 97), Some(6), "1024-sample buckets: 1 ≤ per column < 2");
    assert_eq!(l.view_level(1_000, 100), None, "finer than base");
}

#[test]
fn a_recording_shorter_than_a_page_is_one_page() {
    let l = Layout::new(1, 100, 30_000.0, 64, 0);
    assert_eq!((l.pages, l.page_level, l.levels.len()), (1, 1, 2));
}
