//! Moved from dsp-kitchen `dspk::view::pyramid` (unchanged but for kitchen's types).

use std::path::PathBuf;
use std::sync::Arc;

use kitchen_scene_store::lod::envelope::EMPTY;
use kitchen_scene_store::lod::pyramid::pyramid_path;
use kitchen_scene_store::lod::{Pyramid, PyramidIdentity};
use kitchen_scene_store::{DenseSource, MemorySignal};


fn recording(channels: usize, samples: usize) -> MemorySignal {
    let data: Vec<f32> = (0..channels * samples)
        .map(|i| {
            let (c, s) = (i / samples, i % samples);
            ((s * 7919 + c * 104_729) % 1001) as f32 - 500.0 + if (s + 37 * c) % 4099 == 0 { -9_000.0 } else { 0.0 }
        })
        .collect();
    MemorySignal::new(data, channels, 1000.0).unwrap()
}

/// Brute-force min/max over each column's bucket-aligned sample range.
fn expected(
    rec: &MemorySignal,
    p: &Pyramid,
    channels: &[usize],
    start: u64,
    end: u64,
    width: usize,
) -> Vec<[f32; 2]> {
    let mut out = vec![[0.0; 2]; channels.len() * width];
    for x in 0..width {
        let (c0, c1) = p.column_samples(start, end, width, x).unwrap();
        let mut buf = vec![0.0f32; channels.len() * (c1 - c0) as usize];
        rec.read(channels, c0..c1, &mut buf).unwrap();
        for (r, row) in buf.chunks_exact((c1 - c0) as usize).enumerate() {
            out[r * width + x] =
                row.iter().fold([f32::INFINITY, f32::NEG_INFINITY], |[a, b], &v| [a.min(v), b.max(v)]);
        }
    }
    out
}

/// Level-0 buckets of page `page` computed here as a browser helper does: from the samples
/// alone, `[+∞, −∞]` where no sample falls.
fn page_rows(rec: &MemorySignal, p: &Pyramid, page: u64) -> Vec<[f32; 2]> {
    let (start, count) = (page * p.page_samples(), p.page_buckets(page));
    let end = (start + p.page_samples()).min(p.samples());
    let channels: Vec<usize> = (0..rec.shape().channels).collect();
    let mut buf = vec![0.0f32; channels.len() * (end - start) as usize];
    rec.read(&channels, start..end, &mut buf).unwrap();
    let mut rows = vec![EMPTY; channels.len() * count];
    for (c, row) in buf.chunks_exact((end - start) as usize).enumerate() {
        for (i, &v) in row.iter().enumerate() {
            let b = &mut rows[c * count + i / p.base() as usize];
            *b = [b[0].min(v), b[1].max(v)];
        }
    }
    rows
}

#[test]
fn pages_from_buckets_equal_pages_filled_in_any_order() {
    let rec = recording(3, 100_003);
    let (filled, given) = (Pyramid::in_memory(&rec, 16).unwrap(), Pyramid::in_memory(&rec, 16).unwrap());
    filled.fill(&rec, 0, 100_003, 1 << 16, || false).unwrap();
    // Last page first, then the middle outwards: the order a focus gives
    let pages = given.pages();
    let mut order: Vec<u64> = (0..pages).collect();
    order.sort_by_key(|&q| (q as i64 - pages as i64 / 2).abs());
    order.insert(0, pages - 1);
    for q in order {
        let rows = page_rows(&rec, &given, q);
        given.build_page_from_buckets(q, &rows).unwrap();
    }
    assert!(given.is_complete());
    assert!(given.built_columns(7).iter().all(|&b| b));
    for &(start, end, width) in &[(0u64, 100_003u64, 64usize), (12_345, 54_321, 33), (99_000, 100_003, 4)] {
        let (mut a, mut b) = (vec![[0.0; 2]; 3 * width], vec![[0.0; 2]; 3 * width]);
        filled.envelope(&[0, 1, 2], start, end, width, &mut a).unwrap();
        given.envelope(&[0, 1, 2], start, end, width, &mut b).unwrap();
        assert_eq!(a, b, "{start}..{end} at {width}");
    }
    // A page given twice, or with the wrong length, changes nothing
    assert!(!given.build_page_from_buckets(0, &page_rows(&rec, &given, 0)).unwrap());
    assert!(Pyramid::in_memory(&rec, 16).unwrap().build_page_from_buckets(0, &[EMPTY; 3]).is_err());
}

#[test]
fn a_complete_pyramid_restores_from_its_bytes() {
    let rec = recording(2, 40_000);
    let p = Pyramid::in_memory(&rec, 16).unwrap();
    assert!(p.complete_bytes().is_none(), "not before it is complete");
    p.fill(&rec, 0, 40_000, 1 << 16, || false).unwrap();
    let bytes = p.complete_bytes().unwrap();
    let back = Pyramid::in_memory(&rec, 16).unwrap();
    assert!(!back.restore(&bytes[1..]), "a wrong length is refused");
    assert!(back.restore(&bytes));
    assert!(back.is_complete());
    let (mut a, mut b) = (vec![[0.0; 2]; 2 * 50], vec![[0.0; 2]; 2 * 50]);
    p.envelope(&[0, 1], 0, 40_000, 50, &mut a).unwrap();
    back.envelope(&[0, 1], 0, 40_000, 50, &mut b).unwrap();
    assert_eq!(a, b);
    // A pyramid that started building is not overwritten
    let started = Pyramid::in_memory(&rec, 16).unwrap();
    started.fill(&rec, 0, 100, 1 << 16, || false).unwrap();
    assert!(!started.restore(&bytes));
}

fn temp_dir(name: &str) -> PathBuf {
    std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("dk_pyramid_{name}_{}", std::process::id()))
}

fn identity(rec: &MemorySignal) -> PyramidIdentity {
    let info = rec.shape();
    PyramidIdentity {
        source_id: "main".into(),
        len: 0,
        mtime_ns: 0,
        channels: info.channels,
        samples: info.samples,
        sample_rate_hz: info.rate,
        signature: [0u8; 32],
    }
}

fn check_matches_brute_force(rec: &MemorySignal, p: &Pyramid) {
    let channels = [4, 0, 2];
    for (start, end, width) in
        [(0u64, 100_003u64, 97usize), (123, 99_000, 640), (5_000, 7_000, 100), (0, 100_003, 1)]
    {
        let mut out = vec![[0.0; 2]; channels.len() * width];
        assert!(p.envelope(&channels, start, end, width, &mut out).unwrap());
        assert_eq!(out, expected(rec, p, &channels, start, end, width), "{start}..{end} @ {width}");
        let spikes = (start..end).filter(|s| (*s as usize + 37 * 4).is_multiple_of(4099)).count();
        if spikes > 0 {
            assert!(out[..width].iter().any(|v| v[0] < -8_000.0), "every spike shows");
        }
    }
    let mut out = vec![[0.0; 2]; 3 * 100];
    assert!(!p.envelope(&channels, 0, 1_000, 100, &mut out).unwrap(), "finer than base: raw");
}

#[test]
fn memory_and_file_pyramids_match_brute_force() {
    let rec = recording(5, 100_003);
    let mem = Pyramid::in_memory(&rec, 16).unwrap();
    assert!(mem.fill(&rec, 0, 100_003, 1 << 20, || false).unwrap());
    assert!(mem.is_complete());
    check_matches_brute_force(&rec, &mem);

    let dir = temp_dir("match");
    let file = Pyramid::create_file(&pyramid_path(&dir.join("rec.bin"), "main"), &identity(&rec), 16).unwrap();
    assert!(file.fill(&rec, 0, 100_003, 1 << 20, || false).unwrap());
    check_matches_brute_force(&rec, &file);
    drop(file);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn filling_in_any_order_gives_the_same_pyramid() {
    let rec = recording(5, 100_003);
    let p = Pyramid::in_memory(&rec, 16).unwrap();
    for (s, e) in [(60_000, 70_000), (0, 3_000), (99_000, 100_003), (2_000, 100_003)] {
        assert!(p.fill(&rec, s, e, 4_000, || false).unwrap());
    }
    assert!(p.is_complete());
    check_matches_brute_force(&rec, &p);
}

#[test]
fn concurrent_fills_build_each_page_once_and_agree() {
    let rec = Arc::new(recording(5, 100_003));
    let p = Arc::new(Pyramid::in_memory(rec.as_ref(), 16).unwrap());
    let threads: Vec<_> = (0..4)
        .map(|t| {
            let (rec, p) = (rec.clone(), p.clone());
            std::thread::spawn(move || {
                let start = t * 20_000;
                p.fill(rec.as_ref(), start, 100_003, 3_000, || false).unwrap();
                p.fill(rec.as_ref(), 0, start, 3_000, || false).unwrap();
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    assert!(p.is_complete());
    check_matches_brute_force(&rec, &p);
}

#[test]
fn unbuilt_columns_are_nan_and_stopping_keeps_built_pages() {
    let rec = recording(2, 50_000);
    let p = Pyramid::in_memory(&rec, 8).unwrap();
    assert!(!p.fill(&rec, 0, 50_000, 1 << 20, || true).unwrap(), "stopped before the first read");
    assert!(!p.covers(0, 1));
    assert!(p.fill(&rec, 0, 20_000, 1 << 20, || false).unwrap());
    assert!(p.covers(0, 20_000) && !p.covers(0, 50_000));
    let mut out = vec![[0.0; 2]; 2 * 50];
    assert!(p.envelope(&[0, 1], 0, 50_000, 50, &mut out).unwrap());
    let built = out[..50].iter().take_while(|v| v[0].is_finite()).count();
    assert!(built > 0 && built < 50 && out[built..50].iter().all(|v| v[0].is_nan()));
}

#[test]
fn files_resume_partial_builds_and_invalidate_on_change() {
    let rec = recording(2, 50_000);
    let dir = temp_dir("reopen");
    let path = pyramid_path(&dir.join("rec.bin"), "main");
    let id = identity(&rec);

    // Partial build: persists ready pages and resumes on reopen without starting over
    let p = Pyramid::create_file(&path, &id, 8).unwrap();
    assert!(p.fill(&rec, 0, 20_000, 1 << 20, || false).unwrap());
    let done_before = p.done_samples();
    assert!(done_before >= 20_000 && done_before < 50_000);
    drop(p);

    let resumed = Pyramid::open_file(&path, &id, 8).unwrap().expect("partial files resume");
    assert!(!resumed.is_complete());
    assert_eq!(resumed.done_samples(), done_before);
    assert!(resumed.covers(0, 20_000));
    // Finish the rest
    assert!(resumed.fill(&rec, 0, 50_000, 1 << 20, || false).unwrap());
    assert!(resumed.is_complete());
    drop(resumed);

    let reopened = Pyramid::open_file(&path, &id, 8).unwrap().expect("complete files reopen");
    assert!(reopened.is_complete() && reopened.covers(0, 50_000));
    let mut out = vec![[0.0; 2]; 50];
    assert!(reopened.envelope(&[1], 0, 50_000, 50, &mut out).unwrap());
    assert!(out.iter().all(|v| v[0].is_finite()));
    drop(reopened);
    assert!(Pyramid::open_file(&path, &PyramidIdentity { mtime_ns: 1, ..id.clone() }, 8).unwrap().is_none());
    assert!(Pyramid::open_file(&path, &id.clone().with_signature([7u8; 32]), 8).unwrap().is_none());
    assert!(Pyramid::open_file(&path, &id, 16).unwrap().is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn clamped_envelope_falls_back_to_level_0_for_fine_windows() {
    let rec = recording(2, 4_000);
    let p = Pyramid::in_memory(&rec, 64).unwrap();
    assert!(p.fill(&rec, 0, 4_000, 1 << 16, || false).unwrap());
    let mut out = vec![[0.0; 2]; 2 * 100];
    // 1000 samples / 100 cols = 10 samples/col (< base 64): normal envelope returns false, clamped reads level 0.
    assert!(!p.envelope(&[0, 1], 0, 1_000, 100, &mut out).unwrap());
    p.envelope_clamped(&[0, 1], 0, 1_000, 100, &mut out).unwrap();
    assert!(out.iter().all(|v| v[0].is_finite() && v[1].is_finite() && v[0] <= v[1]));
}
