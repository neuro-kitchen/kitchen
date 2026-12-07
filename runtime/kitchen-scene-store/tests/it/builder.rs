//! Moved from dsp-kitchen `dspk::view::pyramid::builder`.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kitchen_scene_store::lod::pyramid::builder::{Progress, order};
use kitchen_scene_store::lod::{Pyramid, PyramidBuilder};
use kitchen_scene_store::{DenseSource, MemorySignal};


#[test]
fn test_order_starts_at_the_focus_and_goes_outward() {
    let starts: Vec<u64> = order(100, 10, 45).iter().map(|r| r.start).collect();
    assert_eq!(starts, vec![40, 50, 30, 60, 20, 70, 10, 80, 0, 90]);
    assert_eq!(order(25, 10, 0).last().unwrap(), &(20..25), "the last chunk is short");
    assert_eq!(order(100, 10, 1000).first().unwrap().start, 90, "focus past the end: the end");
}

#[test]
fn test_fills_everything_once_and_reports_progress() {
    // 4 channels, 9 s at 1 kHz
    let data: Vec<f32> = (0..4 * 9000).map(|i| ((i * 31) % 97) as f32).collect();
    let source: Arc<dyn DenseSource> =
        Arc::new(MemorySignal::new(data, 4, 1000.0).unwrap());
    let pyramid = Arc::new(Pyramid::in_memory(source.as_ref(), 16).unwrap());
    let reports = Arc::new(Mutex::new(Vec::new()));
    let r = reports.clone();
    let s = PyramidBuilder::default();
    s.run(
        source.clone(),
        pyramid.clone(),
        5000,
        Arc::new(AtomicBool::new(false)),
        Arc::new(move |p| r.lock().unwrap().push(p)),
    );
    for _ in 0..500 {
        if reports.lock().unwrap().last().is_some_and(|p: &Progress| p.done == p.total) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let reports = reports.lock().unwrap();
    assert!(pyramid.covers(0, 9000));
    assert_eq!(reports.first().unwrap().filled, 4000..6000, "the focus first");
    assert_eq!(reports.last().unwrap().done, 9000);
    assert_eq!(reports.len(), 5, "each chunk once");
}
