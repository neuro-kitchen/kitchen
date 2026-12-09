//! Moved from dsp-kitchen `dspk::view::envelope::fold`.

use kitchen_scene_store::MemoryOrder;
use kitchen_scene_store::lod::envelope::fold::*;

/// Columns merge in any order and grouping, and EMPTY changes nothing: what lets tiles,
/// pyramid levels and a summary's buckets be reduced apart and folded together.
#[test]
fn merging_columns_is_associative_and_commutative_with_empty_as_identity() {
    let mut s = 0x9e3779b97f4a7c15u64;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        ((s >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 1000.0
    };
    for _ in 0..10_000 {
        let mut pair = || {
            let (p, q) = (next(), next());
            [p.min(q), p.max(q)]
        };
        let (a, b, c) = (pair(), pair(), pair());
        assert_eq!(merge(merge(a, b), c), merge(a, merge(b, c)));
        assert_eq!(merge(a, b), merge(b, a));
        assert_eq!(merge(EMPTY, a), a);
        assert_eq!(merge(a, EMPTY), a);
    }
}

#[test]
fn test_mean_range() {
    // 2 rows × 3 columns; the last column is uncovered
    let nan = [f32::NAN, f32::NAN];
    let env = [[0.0, 2.0], [1.0, 2.0], nan, [0.0, 4.0], nan, nan];
    let m = mean_range(&env, 2, 3);
    assert_eq!(m[0], 3.0);
    assert_eq!(m[1], 1.0);
    assert!(m[2].is_nan());
}

fn brute(row: &[f32]) -> [f32; 2] {
    row.iter().fold(EMPTY, |[a, b], &v| [a.min(v), b.max(v)])
}

#[test]
fn test_fold_matches_brute_force_and_skips_nan() {
    let v: Vec<f32> = (0..1001).map(|i| ((i * 7919) % 2003) as f32 - 1000.0).collect();
    for len in [0, 1, 7, 8, 9, 100, 1001] {
        assert_eq!(fold(&v[..len], EMPTY), brute(&v[..len]), "len {len}");
    }
    assert_eq!(fold(&[3.0, f32::NAN, -2.0], EMPTY), [-2.0, 3.0]);
}

#[test]
fn test_columns_map_samples_both_ways() {
    let even = Columns::Even { start: 100, len: 1000, width: 7 };
    for s in 100..1100u64 {
        let x = even.column_of(s);
        assert!(even.start(x) <= s && s < even.start(x + 1), "sample {s} in column {x}");
    }
    let buckets = Columns::Buckets { origin: 64, size: 10, count: 5 };
    assert_eq!(
        (buckets.column_of(64), buckets.column_of(73), buckets.column_of(74), buckets.column_of(500)),
        (0, 0, 1, 4)
    );
}

/// Both layouts, any block split, give the brute-force min/max of every column.
#[test]
fn test_fold_block_matches_brute_force_in_both_orders() {
    let (channels, samples) = (5usize, 3001usize);
    let value = |c: usize, t: usize| ((t * 7919 + c * 104_729) % 2003) as f32 - 1000.0;
    let cm: Vec<f32> = (0..channels).flat_map(|c| (0..samples).map(move |t| value(c, t))).collect();
    let tm: Vec<f32> = (0..samples).flat_map(|t| (0..channels).map(move |c| value(c, t))).collect();
    for columns in [
        Columns::Even { start: 1000, len: samples as u64, width: 97 },
        Columns::Buckets { origin: 1000, size: 64, count: samples.div_ceil(64) },
    ] {
        let count = columns.count();
        let mut want = vec![EMPTY; channels * count];
        for c in 0..channels {
            for x in 0..count {
                let (a, b) = (
                    (columns.start(x) - 1000) as usize,
                    ((if x + 1 < count { columns.start(x + 1) } else { 1000 + samples as u64 }) - 1000) as usize,
                );
                want[c * count + x] = brute(&cm[c * samples + a..c * samples + b.min(samples)]);
            }
        }
        for (data, order) in [(&cm, MemoryOrder::ChannelMajor), (&tm, MemoryOrder::TimeMajor)] {
            let block = Block { data, order, channels, samples, first: 1000 };
            let mut acc = vec![EMPTY; channels * count];
            for range in [0..1234, 1234..1300, 1300..samples] {
                fold_block(&block, range, columns, &mut acc);
            }
            assert_eq!(acc, want, "{order:?} {columns:?}");
        }
    }
}
